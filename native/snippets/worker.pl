# Loaded in the same interpreter as RecsSDK.pm, without the recs CLI.
package main;
use JSON::PP;
use Scalar::Util qw(reftype);
use B ();
use utf8;
no strict;
no warnings;
# Compile domain callbacks outside the lexical scope of the protocol and
# compiler variables. The user's captures can have any of those names.
sub compile_domain_source { eval $_[0] }

# Executor evaluates a deferred snippet in a new namespace. Compile each
# body once in its own package and localize its package variables on each
# call. Only explicit captures and arguments carry state between calls.
my %domain_callbacks;
sub domain_callback {
    my ($source, $registry) = @_;
    return $domain_callbacks{$source} if exists $domain_callbacks{$source};
    my $pkg = 'RecsDeferred' . scalar(keys %domain_callbacks);
    for my $name (split / /, $registry) {
        *{"${pkg}::$name"} = \&{"RecsPlan::$name"};
        *{"${pkg}::_$name"} = \&{"RecsPlan::$name"} unless $name =~ /^_/;
    }
    my $fn = compile_domain_source("package $pkg; $source");
    die $@ if $@;
    my @vars = grep { /\A[A-Za-z_]\w*\z/ && $_ ne '_' && !defined &{"${pkg}::$_"} }
                    keys %{"${pkg}::"};
    if (@vars) {
        my $locals = join ',', map { ('$'.$_, '@'.$_, '%'.$_) } @vars;
        my $guard = compile_domain_source("package $pkg; sub { local ($locals); my \$run=shift; \$run->(\@_) }");
        die $@ if $@;
        return $domain_callbacks{$source} = sub { $guard->($fn, @_) };
    }
    return $domain_callbacks{$source} = $fn;
}
# Keep the inserted expression on one line. An inline snippet inside
# a setup comment must stay inside that comment. Compile on first use.
sub domain_valuation {
    my ($refs, $bindings, $body, $registry) = @_;
    my $invoke;
    return sub {
        my $row = shift;
        $invoke ||= domain_callback('sub { my $r = shift; ' . $bindings . '
            local $a = $_[0] if @_ == 1 || @_ == 2;
            local $b = $_[1] if @_ == 2;
            local ($f, $f1, $f2) = @_[0,0,1] if @_ > 2;
            @_ = (); ' . $body . "\n}", $registry);
        $invoke->($row, @$refs, @_)
    };
}

# An aggregate can return a record or a container of records. Preserve
# class information separately from ordinary user field names.
use Hash::Util::FieldHash qw(fieldhash);
# A field hash forgets an identity as soon as the referent is freed.
# Perl owns odd IDs. Rust may send a retained even ID for a lookup table.
fieldhash my %identity;
fieldhash my %published;
# A snippet can modify its previous row, then replace the last
# reference to it in the same expression. Keep that final state
# until this reply. Outside a buffered callback the weak registry
# is sufficient and no records should survive on its account.
our $retiring;
sub App::RecordStream::Record::DESTROY {
    push @$retiring, $_[0] if $retiring && exists $published{$_[0]};
}
our ($buffered,%revisions);
my $message_number;
my ($next_id,%retained,%batch,$batch_id,%annotations);
# Keep lookup by wire ID weak. A user variable or a context window can
# hold a row past its original epoch, but the registry must not do so.
my (%live,$sweep,%watched);
sub remember_ref {
    my ($tag,$v)=@_;
    $live{$tag}=$v;
    Scalar::Util::weaken($live{$tag});
    if (++$sweep > 256 && $sweep*2 > keys %live) {
        delete @live{grep { !defined $live{$_} } keys %live};
        $sweep=0;
    }
}
sub record_paths {
    my ($v,$path,$paths,$active,$aliases) = @_;
    return unless ref $v;
    my $kind = ref $v;
    return unless $kind eq 'ARRAY' || $kind eq 'HASH' || $kind eq 'App::RecordStream::Record';
    my $id = Scalar::Util::refaddr($v);
    return if $active->{$id};
    local $active->{$id} = 1;
    if ($aliases) {
        my $tag=$identity{$v} //= 2 * ++$next_id + 1;
        # Native readers need to distinguish a nested tied FETCH from
        # a lookup that creates a null in an ordinary hash.
        if ($kind eq 'HASH' && ref(tied %$v) eq 'RecsAnnotationHash') {
            $identity{$v}=$tag |= 1<<51;
        }
        # A tag used as a hash key can become a dualvar. Keep the
        # protocol metadata out of the linked scalar value codec.
        push @$aliases,[0+$tag,map {"$_"} @$path];
        remember_ref($tag,$v) if $tag % 2 && !defined $live{$tag};
        $revisions{$tag}=1 if $tag & (1<<48);
        if ($buffered) {
            # Only a value emitted in a previous reply can require a
            # correction to a buffered record. Repeated paths in one
            # response are already serialized from the same live value.
            $revisions{$tag}=1 if exists $published{$v} && $published{$v} != $message_number;
            $published{$v}=$message_number;
        }
        $retained{$tag}=$v if $path->[0] eq 'changes' && @$path>1;
    }
    if ($kind eq 'ARRAY') {
        for my $i (0..$#$v) {
            record_paths($v->[$i], [@$path,$i], $paths,$active,$aliases) if ref $v->[$i];
        }
    } else {
        push @$paths, [map {"$_"} @$path] if $kind eq 'App::RecordStream::Record';
        for my $key (keys %$v) {
            record_paths($v->{$key}, [@$path,$key], $paths,$active,$aliases) if ref $v->{$key};
        }
    }
}
binmode STDIN, ':raw';
binmode STDOUT, ':raw';
$|=1;
# A user-installed XS codec reduces the cost of the private wire format.
# PP remains sufficient on a bare Perl installation.
# RecordStream's bundled PP and JSON::XS stringify Perl comparison
# results. Keep explicit JSON::PP::Boolean objects as JSON booleans.
{
    package RecsObjectJSON;
    our @ISA = ('JSON::PP');
    if ($] < 5.040 && !$ENV{PERL_JSON_PP_USE_B} && defined(&builtin::created_as_number)) {
        # On Perl 5.38 PP's 0 + $v eq $v test can compare an integer
        # spelling to an exponent and quote a genuine floating scalar.
        # Use the scalar's original type, never the text of a user string.
        *value_to_json = sub {
            my ($self,$v)=@_;
            if (defined($v) && !ref($v) && builtin::created_as_number($v) &&
                abs($v) >= 9007199254740992 && "$v" =~ /^-?\d+(?:\.\d+)?e[+-]\d+$/i) {
                return $v;
            }
            # Inspecting $v can cache its string spelling. Pass the
            # untouched argument on to PP, including for Inf and NaN.
            return $self->SUPER::value_to_json($_[1]);
        };
    }
    sub object_to_json {
        my ($self,$v)=@_;
        # Cpanel::JSON::XS prefers TO_JSON, then a string-compatible
        # overload. Only a returned string scalar qualifies. In particular
        # Math::BigInt can return either a string or an integer here.
        if (Scalar::Util::blessed($v) && ref($v) ne 'JSON::PP::Boolean' &&
            ($ENV{RECS_JSON_BACKEND}||'') !~ /^(?:PP|JSONXS)$/ &&
            !UNIVERSAL::can($v,'TO_JSON')) {
            require overload;
            # For a blessed scalar XS uses Perl string context, including
            # fallback overloading, even if the method returns an integer.
            if (Scalar::Util::reftype($v) =~ /^(?:SCALAR|REF)$/ && overload::Overloaded($v)) {
                return $self->SUPER::value_to_json("$v");
            }
            # Perl can use a numeric or boolean conversion when a class
            # has no explicit string conversion. Keep the returned scalar's
            # flags until we know whether it is eligible for JSON text.
            my $method=overload::Method($v,'""') || overload::Method($v,'0+')
                || overload::Method($v,'bool');
            if ($method) {
                require B;
                my $str=$method->($v,undef,'');
                return 'null' unless B::svref_2object(\$str)->FLAGS & B::SVf_POK();
                return $self->SUPER::value_to_json("$str");
            }
            # No fallback and no conversion is a Perl error. With fallback
            # the default address string is not a JSON representation.
            my $ignored="$v" if overload::Overloaded($v);
        }
        return $self->SUPER::object_to_json($v);
    }
}
{
    package RecsWirePP;
    our @ISA = ('RecsObjectJSON');
    sub value_to_json {
        my ($self, $v)=@_;
        if (defined(&builtin::is_bool) && builtin::is_bool($v)) {
            return '""' unless $v;
            return $ENV{RECS_JSON_BACKEND} eq 'XS37' ? '1' : '"1"';
        }
        if ($ENV{RECS_JSON_BACKEND} eq 'XS37' && defined($v) && !ref($v)) {
            # Cpanel::JSON::XS prints a float without a fraction as 4.0.
            my $flags=B::svref_2object(\$v)->FLAGS;
            if (($flags & B::SVf_NOK()) && !($flags & (B::SVf_POK() | B::SVf_IOK()))) {
                my $token=$self->SUPER::value_to_json($_[1]);
                return $token =~ /^-?[0-9]+$/ ? "$token.0" : $token;
            }
        }
        return $self->SUPER::value_to_json($v);
    }
}
my $codec = do { ($ENV{RECS_JSON_BACKEND}||'') =~ /^(PP|JSONXS|XS37)$/ }
    ? RecsWirePP->new
    : eval { require Cpanel::JSON::XS; Cpanel::JSON::XS->new } || RecsObjectJSON->new;
$codec->utf8->allow_blessed->convert_blessed;
# Keep the protocol off fd 1. A localized Perl scalar handle cannot
# capture system(), a piped child, or syswrite(), and a child that prints
# JSON could otherwise be mistaken for the reply to a different record.
open my $rpc,'>&',\*STDOUT or die $!;
$rpc->autoflush(1);
open STDOUT,'+>',undef or die "Cannot capture snippet output: $!";
open my $capture,'+<&',\*STDOUT or die $!;
binmode $capture,':raw';
STDOUT->autoflush(1);
sub take_output {
    my $size=sysseek($capture,0,1);
    return '' unless $size > 0;
    sysseek($capture,0,0) or die $!;
    my $bytes='';
    while (length($bytes) < $size) {
        my $read=sysread($capture,$bytes,$size-length($bytes),length($bytes));
        die "Cannot read snippet output: $!" unless $read;
    }
    sysseek($capture,0,0) or die $!;
    truncate($capture,0) or die $!;
    utf8::decode($bytes);
    return $bytes;
}
sub send_result {
    local ($,, $\);
    # JSON has no byte-string type. Flag captured octets for the host
    # before the wire codec maps them to Latin-1 code points.
    for my $key (qw(printed end_output)) {
        my $text=$_[0]{$key};
        $_[0]{$key.'_octets'}=1 if defined($text) && !utf8::is_utf8($text) && $text=~/[\x80-\xff]/;
    }
    my $json=$codec->encode($_[0]);
    # JSON::PP emits Inf for overflow. Use a valid exponent in transit.
    $json =~ s/"(?:[^"\\]|\\.)*"(*SKIP)(*F)|(?<![a-zA-Z])Inf/1e999/g if index($json,'Inf')>=0;
    print $rpc $json,"\n";
}
my $rpc_input;
if (defined(my $fd=delete $ENV{RECS_REQUEST_FD})) {
    open $rpc_input,'<&=',$fd or die $!;
} else {
    open $rpc_input,'<&',\*STDIN or die $!;
    require File::Spec;
    open STDIN,'<',File::Spec->devnull or die $!;
}
sub read_request {
    local $.;
    local $/="\n";
    return scalar <$rpc_input>;
}
my $octets;
sub record_method {
    my ($method,$row,$spec,$other)=@_;
    my $request={record_method=>$method,row=>$row,spec=>$spec,other=>$other};
    send_result($octets ? transport_text({},0,$request) : $request);
    my $reply=$codec->decode(read_request());
    die $reply->{error} if defined $reply->{error};
    return $octets ? transport_text({},1,$reply->{result}) : $reply->{result};
}
my $init=$codec->decode(read_request());
@ARGV=@{$init->{files}||[]};
# A chained Perl result may be used as another stage's operand. The
# standard encoders stringify NVs at display precision. Preserve their
# binary64 value without turning numeric strings or wide IVs into NVs.
{
    package RecsStageJSON;
    # User objects, compiled regexes and code references cannot be
    # round-tripped through JSON. A private handle keeps the original
    # live in this interpreter, even across a native sort or aggregate.
    our ($carry,$linked,%nested,%encoding);
    sub keep_nested {
        my ($row)=@_;
        return unless ref($row) eq 'HASH' || ref($row) eq 'App::RecordStream::Record';
        for my $field (values %$row) {
            $nested{Scalar::Util::refaddr($field)}=1 if ref($field) eq 'ARRAY' || ref($field) eq 'HASH';
        }
    }
    my ($serial,$epoch,%held,%ids);
    sub new_epoch {
        return if defined($epoch) && $epoch == $_[0];
        $epoch=$_[0];
        %held=(); %ids=();
    }
    sub restore {
        die "Unknown Perl reference in chain" unless exists $held{$_[0]};
        return $held{$_[0]};
    }
    sub object_to_json {
        my ($self,$v)=@_;
        # A private chain can carry a self-reference through a stage
        # that never serializes it (e.g. collate -a ct). Keep only the
        # back edge as a handle. The public JSON writer still rejects a
        # cycle that survives the last operation.
        return $self->SUPER::object_to_json($v) unless $carry && ref($v);
        my $addr=Scalar::Util::refaddr($v);
        if ($encoding{$addr} || $nested{$addr} ||
             ref($v) !~ /^(?:HASH|ARRAY|App::RecordStream::Record|JSON::PP::Boolean)$/) {
            my $id=$ids{$addr} //= ++$serial;
            $held{$id}=$v;
            return qq{"$id"\t};
        }
        local $encoding{$addr}=1;
        return $self->SUPER::object_to_json($v);
    }
    our @ISA = ('RecsObjectJSON');
    sub value_to_json {
        my ($self,$v)=@_;
        if (defined(&builtin::is_bool) && builtin::is_bool($v) && !$self->isa('RecsWirePP')) {
            return $v ? "true\t" : "false\t";
        }
        if (defined($v) && !ref($v)) {
            if ($linked && Scalar::Util::isdual($v)) {
                my $id=++$serial;
                $held{$id}=$v;
                return qq{"$id"\t};
            }
            my $flags=B::svref_2object(\$v)->FLAGS;
            # A comparison may add an exact integer to an NV. Keep both
            # forms in the private frame for downstream keys and JSON.
            if (($flags & B::SVf_NOK()) && ($flags & B::SVf_IOK()) &&
                !($flags & B::SVf_POK()) && abs($v) >= 1e15) {
                return sprintf($v < 0 ? '%d' : '%u',$v)."\t";
            }
            if (($flags & B::SVf_NOK()) && !($flags & (B::SVf_POK() | B::SVf_IOK()))) {
                my $token=sprintf('%.17g',$v);
                # After an explicit read as text XS uses the cached spelling
                # of nonfinite numbers instead of its usual JSON null.
                return $self->SUPER::value_to_json("$v")
                    if ($flags & B::SVp_POK()) && $token =~ /^-?(?:Inf|NaN)$/;
                # An integral NV still has a floating representation. The
                # receiving stage distinguishes it from an integer token.
                $token.='.0' if $token =~ /^-?[0-9]+$/;
                # A computed NV is not a token of the input. The receiving
                # end neither recovers decimal digits from it nor keeps
                # its spelling.
                $token.="\t" unless $token =~ /^-?(?:Inf|NaN)$/i;
                return $token;
            }
        }
        return $self->SUPER::value_to_json($v);
    }
}
# Fold results and intermediate cookies are numeric operands too.
if (($init->{stage} || $init->{mode} eq 'aggregate') && !$init->{sdk}) {
    require B;
    @RecsStageJSON::ISA=('RecsWirePP') if $codec->isa('RecsWirePP');
    $codec=RecsStageJSON->new->utf8->allow_blessed->convert_blessed;
}
# Only the worker may consume the wire protocol. User code sees the same
# record input as the outer command, including already-buffered lines.
tie *STDIN,'RecsInput';
tie *ARGV,'RecsInput','argv';
my $mode=$init->{mode};
my $owner=$$;
my $initial_stdout=join ':',(stat $capture)[0,1];
my $check_stdout=grep {defined($_) && /\b(?:open|STDOUT|select|eval|require)\b/} @{$init}{qw(pre code post)};
END {
    # User END blocks are registered later and therefore run first.
    # A forked subprocess shares the capture file with its parent.
    if (defined($owner) && $$==$owner && !$init->{stage}) {
        local ($!,$?);
        my $text=take_output();
        send_result({end_output=>$text}) if length $text;
    }
}
# syswrite requires a raw handle. Ordinary Perl print should encode
# character strings as UTF-8 even for code points below 256.
binmode STDOUT, (grep {defined($_) && /\bsyswrite\b/} @{$init}{qw(pre code post)}) ? ':raw' : ':utf8';
init_operations($init->{operations}) if $init->{operations};
my $sdk=$init->{sdk};
my (@inputs,@outputs,$suppress,$paths);
sub push_input {
    die "Undefined subroutine push_input called\n" unless $sdk || $mode eq "xform";
    return push @inputs,@_;
}
sub push_output {
    die "Undefined subroutine push_output called\n" unless $sdk || $mode eq "xform" || $mode eq "script";
    $suppress=1;
    return push @outputs,@_;
}
sub push_record {push_output(@_)}
# annotate caches writes, including assignments that leave the first value
# unchanged. Comparing the before/after documents loses the target index of
# an array write and would copy unrelated fields into the next record.
{
    package RecsAnnotationHash;
    our @ISA=('Tie::ExtraHash');
    sub TIEHASH { my $class=shift; bless [@_],$class }
    sub STORE {
        my ($self,$key,$value)=@_;
        $self->[0]{$key}=$value;
        $self->[1]{$self->[2].$key}=$value;
    }
}
{
    package RecsAnnotationArray;
    our @ISA=('Tie::Array');
    sub TIEARRAY { my $class=shift; bless [@_],$class }
    sub FETCHSIZE {scalar @{$_[0][0]}}
    sub STORESIZE {$#{$_[0][0]}=$_[1]-1}
    sub FETCH {$_[0][0][$_[1]]}
    sub CLEAR {@{$_[0][0]}=()}
    sub POP {pop @{$_[0][0]}}
    sub SHIFT {shift @{$_[0][0]}}
    sub EXISTS {exists $_[0][0][$_[1]]}
    sub DELETE {delete $_[0][0][$_[1]]}
    sub UNSHIFT {die "UNSHIFT unsupported in annotate"}
    sub SPLICE {die "SPLICE unsupported in annotate"}
    sub STORE {
        my ($self,$index,$value)=@_;
        $self->[0][$index]=$value;
        $self->[1]{$self->[2].'#'.$index}=$value;
    }
    sub PUSH {
        my $self=shift;
        $self->STORE($self->FETCHSIZE,$_) for @_;
        return;
    }
}
sub record_writes {
    my ($node,$changes,$prefix)=@_;
    if(ref($node) eq 'HASH') {
        require Tie::Hash;
        my %fields=map {$_=>record_writes($node->{$_},$changes,"$prefix$_/")} keys %$node;
        tie my %h,'RecsAnnotationHash',\%fields,$changes,$prefix;
        return \%h;
    }
    if(ref($node) eq 'ARRAY') {
        require Tie::Array;
        my @values=map {record_writes($node->[$_],$changes,"$prefix#$_/")} 0..$#$node;
        tie my @a,'RecsAnnotationArray',\@values,$changes,$prefix;
        return \@a;
    }
    return $node;
}
my %bound;
# A field the record does not have. Reading it gives undef and leaves the
# record as it is. Assigning to it, or using it as an array or a hash,
# creates it. Perl 4.0.25 created the field, and any missing parent, as
# soon as {{field}} was read.
{
    package RecsAbsent;
    # The record, the names that lead to the field, and the field once
    # an assignment has made it.
    sub TIESCALAR { bless [@_[1,2]],$_[0] }
    sub FETCH { $_[0][2] ? ${$_[0][2]} : undef }
    sub STORE {
        my ($self,$value)=@_;
        if (!$self->[2]) {
            my $slot=\$self->[0];
            $slot=ref($_) ? \($$slot->[$_->[0]]) : \($$slot->{$_}) for @{$self->[1]};
            $self->[2]=$slot;
        }
        ${$self->[2]}=$value;
    }
}
# A field keeps the type it has. A number that a snippet printed or
# matched as text is still a number, and a numeric string that it compared
# as a number is still a string: only an assignment changes the type.
# Perl's JSON modules go by what a scalar was used as, so settle every
# scalar that was used as both before a reply is written. Since Perl 5.36
# a number that was read as text is still a number to them, and the one
# scalar that changes is a string of digits that was read as a number.
# That is found without looking at the scalar's flags, which costs more
# than the rest of the reply. Before 5.36 the type is the one the scalar
# arrived with while its value is the one it arrived with. A value the
# snippet stored and then read both ways is a string there, as Perl
# itself wrote it.
my $created=defined(&builtin::created_as_number) && defined(&builtin::is_bool);
my (%numeric,%textual);
sub arrived {
    my ($value,$seen)=(@_,{});
    my $type=reftype($value) // return;
    return if $seen->{Scalar::Util::refaddr($value)}++;
    for ($type eq 'HASH' ? values %$value : $type eq 'ARRAY' ? @$value : ()) {
        if (ref) {
            arrived($_,$seen);
        } elsif (defined) {
            my $flags=B::svref_2object(\$_)->FLAGS;
            my $address=Scalar::Util::refaddr(\$_);
            if (!($flags & B::SVp_POK())) {
                $numeric{$address}=$_;
                delete $textual{$address};
            } elsif (!($flags & (B::SVp_IOK() | B::SVp_NOK()))) {
                $textual{$address}=$_;
                delete $numeric{$address};
            }
        }
    }
}
# Copy what is known of the scalars of a value that is still held.
sub known {
    my ($value,$number,$text,$seen)=@_;
    my $type=reftype($value) // return;
    return if $seen->{Scalar::Util::refaddr($value)}++;
    for ($type eq 'HASH' ? values %$value : $type eq 'ARRAY' ? @$value : ()) {
        if (ref) {
            known($_,$number,$text,$seen);
        } else {
            my $address=Scalar::Util::refaddr(\$_);
            $number->{$address}=$numeric{$address} if exists $numeric{$address};
            $text->{$address}=$textual{$address} if exists $textual{$address};
        }
    }
}
# Whether the encoder of the replies writes a number that was read as
# text as a number still. JSON::PP does when it goes by its own test and
# not by the scalar's flags, and so does Cpanel::JSON::XS 4.40.
my $numbers_stay;
sub settle {
    no warnings;
    my ($value,$seen)=@_;
    $numbers_stay //= do {
        my $number=7;
        my $text="$number";
        (eval { $codec->encode([$number]) } // '') eq '[7]' ? 1 : 0;
    };
    my $class=ref($value) or return;
    return unless $class eq 'HASH' || $class eq 'ARRAY' || $class eq 'App::RecordStream::Record';
    my $type=reftype($value);
    return unless $type eq 'HASH' || $type eq 'ARRAY';
    return if $seen && $seen->{Scalar::Util::refaddr($value)};
    return if $type eq 'HASH' ? tied(%$value) : tied(@$value);
    for ($type eq 'HASH' ? values %$value : @$value) {
        if (ref) {
            # Most records hold no other container, and need no list of
            # the ones already visited.
            $seen //= {};
            $seen->{Scalar::Util::refaddr($value)}=1;
            settle($_,$seen);
            next;
        }
        next unless defined;
        my $number;
        if ($created) {
            next if builtin::is_bool($_);
            if ($number=builtin::created_as_number($_)) {
                next if $numbers_stay;
            } elsif (!utf8::is_utf8($_)) {
                # Perl takes & for the numeric one only where an operand
                # has been a number.
                $_="$_" if length((my $none='') & $_);
                next;
            }
        }
        my $flags=B::svref_2object(\$_)->FLAGS;
        next unless $flags & B::SVp_POK() && $flags & (B::SVp_IOK() | B::SVp_NOK());
        if (!$created) {
            # An assignment keeps the scalar and its address. The type
            # it arrived with holds only while the value is the same.
            # A changed value has the type Perl itself would write.
            my $address=Scalar::Util::refaddr(\$_);
            my $was=$numeric{$address};
            $number=defined($was) && "$was" eq "$_";
            if (!$number && $flags & B::SVp_IOK() && $flags & B::SVp_NOK()) {
                # The result of a comparison has all three types, and is
                # left to Perl. So has a quoted number after a division,
                # which is still the string that arrived.
                my $text=$textual{$address};
                next unless defined($text) && $text eq "$_";
            }
        }
        # An integer that was also read as a float is still the integer.
        $_=!$number ? "$_" : $flags & B::SVf_IOK() ? $_+0 : unpack('F',pack('F',$_));
    }
}
# The value at a path in a record, copied so that reading it leaves
# the scalar in the record its type, or nothing where the path ends
# early.
sub leaf_at {
    my ($node,$path)=@_;
    for my $k (@$path) {
        $node=UNIVERSAL::isa($node,'HASH') ? $node->{$k}
            : UNIVERSAL::isa($node,'ARRAY') && $k =~ /^\d+$/ ? $node->[$k]
            : return;
    }
    return $node;
}
# Which of the numbers that arrived a record no longer holds, by their
# place in the list. The same double is the same number.
sub changed_in {
    my ($record,$paths,$exact)=@_;
    no warnings;
    my @changed;
    my $hash=UNIVERSAL::isa($record,'HASH');
    for my $i (0..$#$paths) {
        my $was=$exact->[$i];
        # Most are fields of the record itself.
        my $path=$paths->[$i];
        my $now=$hash && @$path == 1 ? $record->{$path->[0]} : leaf_at($record,$path);
        # A string the snippet stored is a change also where it reads as
        # the same number.
        # Before Perl 5.36 its flags say so, and they are read first:
        # the comparison makes a number of the string too.
        push @changed,$i unless defined($was) && defined($now) && !ref($now)
            && ($created ? builtin::created_as_number($now)
                : B::svref_2object(\$now)->FLAGS & (B::SVp_IOK() | B::SVp_NOK()))
            && $now == $was;
    }
    return \@changed;
}
# The places the host named last. They stay until it names others.
my $exact_paths;
sub slot {
    # Cached keys still dereference every parent on the current record.
    # A scalar is not the name of a Perl package variable.
    use strict 'refs';
    my ($node,$index,$exact,$capture)=@_;
    my $ref=\$node;
    my $path=ref($index) ? $index : $paths->[$index];
    if (!defined $node) {
        die "Cannot look for $path->[0] in scalar: undef\n";
    }
    my $prefix='';
    # The names this lookup resolves to, and whether every one is there.
    my (@names,$absent);
    for my $part (@$path) {
        my $value=$absent ? undef : $$ref;
        if(ref($part)) {
            $prefix.="/#$part->[0]";
            push @names,$part;
            if ($absent) {
            } elsif (defined $value && (reftype($value)||'') ne 'ARRAY') {
                # Not an array: fail as the dereference always has.
                $ref=\($$ref->[$part->[0]]);
            } elsif (defined $value && $part->[0] < @$value) {
                $ref=\($value->[$part->[0]]);
            } else {
                $absent=1;
            }
        } else {
            my $key=$part;
            if (!$sdk && !$exact) {
                $prefix.='/'.length($part).":$part";
                if (!exists $bound{$prefix}) {
                    if (defined $value && (reftype($value)||'') eq 'ARRAY') {
                        die "Cannot select non-numeric index: $part\n";
                    }
                    if (defined $value && (reftype($value)||'') ne 'HASH') {
                        die "Cannot look for $part in scalar\n";
                    }
                    # A field with this exact name is the match, null or not.
                    if (defined $value && !exists $value->{$part}) {
                        my @names=reverse sort keys %$value;
                        my ($first)=grep { /^\Q$part\E/i } @names;
                        ($first)=grep { /$part/i } @names unless defined $first;
                        $key=$first if defined $first;
                    }
                    $bound{$prefix}=$key;
                }
                $key=$bound{$prefix};
            }
            $part=$key if $capture;
            push @names,$key;
            if ($absent) {
            } elsif (!defined $value) {
                $absent=1;
            } elsif (ref($value) eq 'HASH' || (reftype($value)||'') eq 'HASH') {
                if (exists $value->{$key}) {
                    $ref=\($value->{$key});
                } else {
                    $absent=1;
                }
            } else {
                # Not a hash: fail as the dereference always has.
                $ref=\($$ref->{$key});
            }
        }
    }
    return $ref unless $absent;
    tie my $missing,'RecsAbsent',$node,\@names;
    return \$missing;
}
# Default Perl code expands {{...}} into this call before compilation.
# Evaluate qq{} in the user's lexical scope, then split the resulting
# string. This also leaves the original expansion visible in single quotes.
# join has looked up both sides of the join before the operation executes.
# The operation has $i and $d but no $r. Only a lookup already compiled by
# that point can autovivify its local undefined row.
my ($chain_keys, %new_keys);
my %compiled_path = map { (s/^\@//r) => 1 } @{$init->{join_keys} || []};
sub App::RecordStream::KeySpec::find_key {
    my ($row,$spec)=@_;
    $spec =~ s/^\@//;
    my $exact=$chain_keys && exists $chain_keys->{$spec};
    my $capture=$chain_keys && !$exact && $init->{static_keys}{$spec} && !$compiled_path{$spec};
    $spec=$chain_keys->{$spec} if $exact;
    my @parts=split m{(?<!\\)/}, $spec;
    for (@parts) {
        s{\\/}{/}g;
        $_=[0+$1] if /^#(\d+)$/;
    }
    # A qq interpolation (for example an empty array) can leave no
    # components. KeySpec then searches with an undefined prefix, which
    # matches every key. Its generated lookup retains the first choice.
    if (!@parts && defined $row) {
        if (!exists $compiled_path{$spec}) {
            warn "Use of uninitialized value in key spec\n";
            die "Cannot look for an empty key in scalar\n" unless (reftype($row)||'') eq 'HASH';
            my ($last)=reverse sort keys %$row;
            $compiled_path{$spec}=[$last // ''];
        }
        return \$row->{$compiled_path{$spec}[0]};
    }
    # Once a spec has compiled, a later access in a hook follows the
    # cached path even when there is no current input record.
    $row={} if !defined($row) && $compiled_path{$spec};
    # Compiling the first lookup for a path runs eval in KeySpec. Its
    # successful result clears the exception variable in the caller.
    $@='' unless $compiled_path{$spec} || $exact || ref $@;
    my $value=slot($row,\@parts,$exact,$capture);
    if ($capture) {
        $new_keys{$spec}=join '/',map {ref($_) ? '#'.$_->[0] : s{/}{\\/}gr} @parts;
    }
    $compiled_path{$spec}=1;
    return $value;
}
# Perl file handles, qx and octet-oriented modules operate on bytes.
# Keep their native layers. In particular, an implicit :utf8 layer would
# expand binary output, prohibit sysread and corrupt packed data. Convert
# at the record boundary so qualified calls, methods and imports agree.
my %installed;
# Match variables are dynamically scoped in Perl. Keep setup matches
# out of the scope in which a user reads $&, $` or $' after a failed match.
my ($external, $json_utf8, $round_trip);
sub configure_encoding {
    my $program=join "\n",map {$_//''} @{$init}{qw(imports pre code post)};
    $octets=!$sdk && $program=~/(?:\b(?:Digest|MIME|Compress|Crypt|IO|IPC|File|HTTP)::|\b(?:syswrite|sysread|utf8::decode|pack|unpack|open|qx|vec|binmode|uri_escape|uri_unescape|crypt)\b|`)/;
    # JSON::PP can decide dynamically whether an operand needs bytes.
    # Leave its text and encode operands alone, even if the snippet also
    # calls decode_json or chooses a decoder method at run time.
    $json_utf8=!$sdk && $program=~/\bJSON::PP\b/;
    $octets=1 if !$sdk && !$json_utf8 && $program=~/(?:->\s*utf8\b|\bdecode_json\b)/;
    # Percent encoding formats one octet per escape. Plain ord() on a
    # character retains its normal Unicode semantics.
    $octets=1 if !$sdk && $program=~/\bsprintf\b[^;]*%%0?2[xX][^;]*\bord\b/;
    # Encode::decode expects bytes and returns character strings.
    # encode(), uri_escape_utf8() and handles with explicit encoding
    # layers expect character strings on input.
    $octets=1 if !$sdk && $program=~/\bEncode(?:::|\b)/ && $program=~/\bdecode(?:_utf8)?\b/;
    $octets=0 if $program=~/:(?:utf8|encoding)\b/;
    $round_trip=$octets && $program=~/\bencode(?:_utf8)?\b/ && $program=~/\bdecode(?:_utf8)?\b/;
    $external=!$sdk && ($octets || $json_utf8 || $program=~/(?:\b(?:glob|readdir|readlink|ENV|getcwd|ARGV|open|require|use)\b|<[^>]*\*[^>]*>)/);
}
configure_encoding();
# A JSON::PP snippet can decode UTF-8 input and encode another field
# in the same expression. Convert only the operand of the byte decoder.
# Passing the entire record as octets would double encode encode_json().
if ($json_utf8 && !$octets) {
    for my $method (qw(decode decode_prefix incr_parse)) {
        my $original=JSON::PP->can($method) or next;
        *{"JSON::PP::$method"}=sub {
            # incr_parse() with no input drains a buffered document.
            # Preserve caller context and the original argument count.
            if (@_ > 1 && utf8::is_utf8($_[1]) && $_[0]->get_utf8) {
                my ($self,$bytes,@rest)=@_;
                utf8::encode($bytes);
                return $original->($self,$bytes,@rest);
            }
            goto &$original;
        };
    }
}
binmode STDOUT,':raw' if $octets;
# Diagnostics and user prints must use the same encoding as stdout.
# Explicit binmode calls in user code still take precedence.
binmode STDERR,':utf8' unless $octets || $sdk;
# Convert keys and values together. Do not rewrite a caller's hash in
# place. It may still be referenced from a closure on the next record,
# and changing keys in place can overwrite another key mid-conversion.
# A round trip through Encode or utf8::decode can return the very same
# octets with the UTF-8 flag set. Keep their input spelling for this
# record only. Arbitrary character strings must not be decoded again.
my %input_octets;
sub transport_text {
    my ($seen,$encode,$value)=@_;
    if (!ref($value)) {
        return undef unless defined($value);
        if ($encode) {
            if (utf8::is_utf8($value)) {
                my $text = $value;
                utf8::encode($value);
                $input_octets{$value} = $text if $octets && length($text) != length($value);
            }
        } elsif (utf8::is_utf8($value)) {
            return $input_octets{$value} if $octets && exists $input_octets{$value};
            # A byte string that was split or joined between encode and
            # decode can no longer be looked up as one original field.
            # The Perl CLI writes the low bytes when all characters fit.
            # Follow it only when those bytes themselves form valid UTF-8.
            if ($round_trip && $value =~ /[\xc2-\xf4]/) {
                my $bytes=$value;
                return $bytes if utf8::downgrade($bytes,1) && utf8::decode($bytes);
            }
        } else {
            # Matching on the original can turn an integer into a string
            # for JSON::PP. Test a separate scalar for UTF-8 lead bytes.
            my $copy=$value;
            return $copy if $copy=~/[\xc2-\xf4]/ && utf8::decode($copy);
        }
        return $value;
    }
    my $kind=reftype($value)||'';
    return $value unless $kind eq 'HASH' || $kind eq 'ARRAY';
    # Preserve custom TO_JSON and overloaded objects. A recs record's
    # TO_JSON returns a shallow hash, which we can copy directly.
    return $value if Scalar::Util::blessed($value) && ref($value) ne 'App::RecordStream::Record';
    my $id=Scalar::Util::refaddr($value);
    return $seen->{$id} if exists $seen->{$id};
    my $copy=$seen->{$id}= $kind eq 'HASH' ? {} : [];
    if ($kind eq 'HASH') {
        for my $key (keys %$value) {
            my $name=$key =~ /[^\x00-\x7f]/ ? transport_text($seen,$encode,$key) : $key;
            $copy->{$name}=transport_text($seen,$encode,$value->{$key});
        }
    } else {
        push @$copy, transport_text($seen,$encode,$_) for @$value;
    }
    return $copy;
}
if ($octets) {
    $init->{static_keys}=transport_text({},1,$init->{static_keys}) if $init->{static_keys};
    %compiled_path=%{transport_text({},1,\%compiled_path)};
    @ARGV=map {transport_text({},1,$_)} @ARGV;
}
my $check_directory=grep {defined && /\bchdir\b/} @{$init}{qw(pre code post)};
require Cwd if $check_directory;
my $method_number;
sub compile_snippet {
    my ($code,$suffix,$scope)=@_;
    # Expose only the arguments passed by the original Executor. Its
    # final statement before a plain expression is a post-increment,
    # whose return value is observable for an empty statement.
    my $args='';
    my $bindings='my ($r,$filename,$B,$A,$line)=@_;';
    # Executor keeps $line in the snippet package. Pre and post hooks see
    # the same variable, initially undef. Each multiplex group gets its
    # own package and a user assignment survives the next invocation.
    if (!$sdk && $mode =~ /^(?:grep|eval|assert|annotate|generate)$/) {
        $bindings='my ($r,$filename,$B,$A)=@_;';
        $args='$#_=0; $line++;';
    } elsif (!$sdk && $mode eq 'xform') {
        $bindings='my ($r,$filename,$B,$A)=@_;';
        $args=$suffix ? '$#_=3; $line++;' : '@_=(); undef $filename;';
    }
    # A domain expression has no database record. A lexical $d here
    # would hide an explicitly captured variable of the same name.
    $bindings='my ($r)=@_;' if $mode eq 'aggregate';
    my $src='sub { '.$bindings.($mode eq 'aggregate' ? '' : ' my $d=$r; ').
            ($mode eq "join" ? 'my $i=$_[5]; bless $i, "App::RecordStream::Record" if ref($i) eq "HASH"; $r=undef;' : "").
            ($mode eq "aggregate" ? 'local ($a,$b)=@_[6,7];' : "").
            $init->{imports}."\n".$args."\n".$code."\n;".$suffix."\n}";
    # Named subroutines declared in a snippet can close over the
    # enclosing method's lexicals. Perl treats an anonymous outer sub
    # differently. Use a named method, as Executor does, in that case.
    if (!$sdk && $code =~ /\bsub\s+\w+/) {
        my $name='recs_snippet_'.++$method_number;
        $src =~ s/^sub /sub $name /;
        $src .= '; \\&'.$name;
    }
    if(($scope && $mode ne 'aggregate' && $mode ne 'join') || (!$sdk && $mode =~ /^(?:grep|eval|assert|annotate|generate|xform)$/)){
        my $pkg="__MY__SafeCompartment_".($scope||0);
        unless ($installed{$pkg}++) {
            for my $method (qw(push_input push_output push_record)){
                next if !$sdk && $method eq "push_record";
                *{"${pkg}::$method"}=\&{"main::$method"};
            }
        }
        $src="package $pkg; $src";
    }
    if ($octets) {
        # Command-line literals arrive as UTF-8 on the Perl CLI too.
        # Give "é" and a field containing é the same octets when they
        # meet at a byte API or are interpolated into a binary handle.
        $src="no utf8; $src";
        utf8::encode($src);
    }
    my $fn=$mode eq 'aggregate' ? compile_domain_source($src) : eval $src;
    if ($@) {
        my $error=$@;
        # A fold phase or a filtered valuation is not necessarily called.
        # In the Perl domain language a syntax error surfaces at first use.
        return sub { die $error } if $mode eq 'aggregate';
        send_result({error=>"Compilation error: $error"});
        exit 0;
    }
    # Executor installs these two xform callbacks after compilation.
    # push_record, by contrast, is an ordinary user-definable name.
    if (!$sdk && $mode eq 'xform') {
        my $pkg="__MY__SafeCompartment_".($scope||0);
        for my $method (qw(push_input push_output)){
            *{"${pkg}::$method"}=\&{"main::$method"};
        }
    }
    return $fn;
}
my $suffix=$mode eq 'join'?'$d':($mode eq 'xform'||$mode eq 'annotate'||($sdk && $mode eq 'eval'))?'$r':'';
my %fn=map {$_=>compile_snippet($init->{$_},$_ eq 'code'?$suffix:'')} qw(pre code post);
my (%windows,%lookahead);
my %scopes=(0=>\%fn);
# A chain selects the stage before running the hook. Keep interpreter
# globals alive across stages, with each package's own $line and imports.
my %programs=(0=>[$init,$mode,$suffix,$octets,$json_utf8,$round_trip,$external]);
my $active_program=0;
send_result({});
my $line_base=0;
my @queue;
my ($arrivals,$compact)=(0,64);
while(1){
    unless(@queue) {
        my $msg=read_request();
        last unless defined $msg;
        my $input=$codec->decode($msg);
        if (!$created) {
            if (!%windows) {
                %numeric=(); %textual=();
            } elsif (++$arrivals >= $compact) {
                # A record in a window of -A or -B arrived with an
                # earlier message, and the snippet may have read it
                # since. What was noted when it arrived is kept while it
                # is in a window, and the rest is dropped now and then.
                my (%number,%text,%seen);
                my $held=0;
                for my $window (values %windows) {
                    for (@{$window->{after}},@{$window->{before}}) {
                        known($_,\%number,\%text,\%seen);
                        $held++;
                    }
                }
                %numeric=%number; %textual=%text;
                $arrivals=0;
                $compact=64+2*$held;
            }
            arrived($input);
        }
        @queue=ref($input) eq 'ARRAY' ? @$input : ($input);
    }
    my $q=shift @queue;
    if (exists $q->{begin_file}) {
        splice @ARGV,0,$q->{begin_file};
        send_result({});
        next;
    }
    # A tagged boolean represents a scalar comparison and a tagged null
    # represents NaN. Untagged JSON values keep their ordinary meaning.
    for my $path (@{delete($q->{comparison_paths}) || []}) {
        my $slot=\$q;
        for my $k (@$path) {
            $slot=ref($$slot) eq 'ARRAY' ? \($$slot->[$k]) : \($$slot->{$k});
        }
        if (defined($$slot) && !ref($$slot) && abs($$slot) >= 1e15) {
            # A tagged integer has already participated in floating
            # arithmetic. Restore its NV cache without replacing the IV.
            my $comparison=$$slot < 0.5;
        } else {
            $$slot=defined($$slot) ? !!$$slot : 0+'NaN';
        }
    }
    if($mode eq 'script' && exists $q->{script}){
        my ($printed,$error)=('','');
        {
            local @ARGV=@{$q->{argv}};
            my $result=do $q->{script};
            if(!defined $result){$error=$@||($!?"Couldn't read file $q->{script}: $!\n":"")}
        }
        $printed=take_output();
        send_result({printed=>$printed,error=>$error});
        next;
    }
    if (exists $q->{next_stdin}) {
        my $line = <STDIN>;
        utf8::decode($line) if defined $line && !utf8::is_utf8($line);
        send_result({line=>$line});
        next;
    }
    if(exists $q->{write_records}) {
        for my $line (@{$q->{write_records}}) {print $line}
        send_result({printed=>take_output()});
        next;
    }
    if (exists $q->{annotation}) {
        # A downstream operation can add writes to the tied annotation.
        my $changes=$annotations{$q->{annotation}};
        my (@records,@aliases);
        record_paths($changes,['changes'],\@records,{},\@aliases);
        local $RecsStageJSON::carry=1;
        send_result({changes=>$changes,change_order=>[keys %$changes],record_paths=>\@records,
                     shared_paths=>[grep {@$_>2} @aliases]});
        next;
    }
    if (exists $q->{snapshot}) {
        # At end of input synchronize every surviving reference. At
        # window emission only the requested earlier rows can be stale.
        my @live=ref $q->{snapshot} eq 'ARRAY'
            ? map { $live{$_} } grep { defined $live{$_} } @{$q->{snapshot}}
            : map { Hash::Util::FieldHash::id_2obj($_) } keys %published;
        my (@records,@aliases);
        for my $i (0..$#live) {
            record_paths($live[$i],['history',$i],\@records,{},\@aliases);
        }
        local $RecsStageJSON::carry=1;
        send_result({history=>\@live,revisions=>[map {$_->[0]} @aliases],
                     record_paths=>\@records,shared_paths=>\@aliases});
        next;
    }
    if(my $id=$q->{release}){
        delete $watched{$id};
        delete $windows{$id};
        delete $lookahead{$id};
        delete $scopes{$id};
        delete $programs{$id};
        delete $main::{"__MY__SafeCompartment_${id}::"};
        delete $installed{"__MY__SafeCompartment_${id}"};
        send_result({});
        next;
    }
    my $scope=$q->{scope}||0;
    if (my $program=$q->{register_stage}) {
        $init=$program;
        $mode=$init->{mode};
        $suffix=$mode eq 'join'?'$d':$mode eq 'xform'||$mode eq 'annotate' ? '$r' : '';
        $compiled_path{$_}=1 for map { s/^\@//r } @{$init->{join_keys} || []};
        configure_encoding();
        $init->{static_keys}=transport_text({},1,$init->{static_keys}) if $octets && $init->{static_keys};
        $programs{$scope}=[$init,$mode,$suffix,$octets,$json_utf8,$round_trip,$external];
        $active_program=$scope;
        $scopes{$scope}={map {$_=>compile_snippet($init->{$_},$_ eq 'code'?$suffix:'',$scope)} qw(pre code post)};
        send_result({});
        next;
    }
    if ($active_program != $scope && $programs{$scope}) {
        ($init,$mode,$suffix,$octets,$json_utf8,$round_trip,$external)=@{$programs{$scope}};
        $active_program=$scope;
    }
    if(exists $q->{initialize} && $mode eq 'aggregate'){
        compile_domain_source($q->{initialize});
        die $@ if $@;
        send_result({});
        next;
    }
    my $functions=$scopes{$scope} //= {map {$_=>compile_snippet($init->{$_},$_ eq 'code'?$suffix:'',$scope)} qw(pre code post)};
    # Re-key before installing annotation ties so conversion is not
    # recorded as a write by the user's program.
    if ($octets) {
        %input_octets=();
        $q=transport_text({},1,$q);
    }
    RecsStageJSON::new_epoch($q->{epoch}) if exists $q->{epoch};
    for my $path (@{delete($q->{ref_paths}) || []}) {
        my $slot=\$q;
        for my $k (@$path) {
            $slot=ref($$slot) eq 'ARRAY' ? \($$slot->[$k]) : \($$slot->{$k});
        }
        $$slot=RecsStageJSON::restore($$slot);
        # Linked stages send nested arrays as handles. An incremental
        # aggregate still needs the last consumer's updated value.
        $q->{preserve_refs}=1 if ($identity{$$slot} // 0) & (1<<48);
    }
    if (my $op=$q->{operand}) {
        local $!=0;
        my ($a,$b)=@{$q}{qw(a b)};
        my $value=eval {
            use warnings 'numeric';
            if ($op eq 'moments') {
                # Ord2Univariate maps a sample to [x, x*x] even for avg.
                my $sq=$b*$b;
                $a ? [$a->[0]+$b,$a->[1]+$sq] : [$b,$sq]
            }
            elsif ($op eq 'variance' || $op eq 'stddev') {
                my $var=$a->[1]/$b - ($a->[0]/$b)**2;
                $op eq 'stddev' ? sqrt($var) : $var
            }
            elsif ($op eq 'add') { $a+$b }
            elsif ($op eq 'subtract') { $a-$b }
            elsif ($op eq 'divide') { $a/$b }
            elsif ($op eq 'truth') { $a ? 1 : 0 }
            elsif ($op eq 'text') { "$a" }
            elsif ($op eq 'number') { my $n=0+$a; "$n" }
            else { $a }
        };
        my $error=$@;
        local $RecsStageJSON::carry=$op =~ /^(?:add|subtract|divide|moments|variance|stddev)$/;
        send_result($error ? {error=>$error} : {value=>$value});
        next;
    }
    for my $path (@{delete($q->{record_paths}) || []}) {
        my $slot=$q;
        for my $k (@$path) {
            $slot=ref($slot) eq 'ARRAY' ? $slot->[$k] : $slot->{$k};
        }
        bless $slot, 'App::RecordStream::Record' if ref($slot) eq 'HASH';
    }
    # Plain hashes and arrays have no destructor. A user variable can
    # hold one even when the containing record is gone. Pin just those
    # surviving from the previous result while this callback runs.
    my @retired=map { $live{$_} } grep { defined $live{$_} } @{delete($watched{$scope}) || []};
    local $retiring=$q->{buffered} ? \@retired : undef;
    # Restore aliases only after blessing all nested records. Retain
    # joins and cached annotations, but drop ordinary row aliases when
    # the source advances. An ID is never supplied by public JSON.
    if (my $paths=delete $q->{shared_paths}) {
        # Overlapping windows can share records across consecutive
        # batches. Keep the last batch alive until all aliases resolve,
        # then let references absent from this batch expire.
        my %previous;
        if (!defined($batch_id) || $batch_id != $q->{batch}) {
            %previous=%batch; %batch=(); $batch_id=$q->{batch};
        }
        ALIAS: for my $path (@$paths) {
            my $id=shift @$path;
            my $slot=\$q;
            for my $k (@$path) {
                # A restored parent may have been shortened or edited
                # since the original frame was queued. Probing a removed
                # child by reference would silently create it again.
                if (ref($$slot) eq 'ARRAY') {
                    next ALIAS unless exists $$slot->[$k];
                    $slot=\($$slot->[$k]);
                } else {
                    next ALIAS unless (reftype($$slot)//'') eq 'HASH' && exists $$slot->{$k};
                    $slot=\($$slot->{$k});
                }
            }
            next unless ref $$slot;
            # A no-bucket copy can be materialized before the prior row
            # reaches the next stage. Re-read any edited source fields.
            if ($id & (1<<49)) {
                my $base=$id & ~((1<<49)|(1<<50));
                my $latest=$retained{$base} // $live{$base};
                @{$$slot}{keys %$latest}=values %$latest if $latest;
                next;
            }
            # Incremental array aggregators consume the downstream
            # mutation before concatenating the next input.
            $q->{preserve_refs}=1 if $id & (1<<48);
            my $incremental=$id & (1<<50);
            $id &= ~(1<<50) if $incremental;
            # Restoring a live parent can already restore this child.
            # A redundant STORE on a tied hash would cache an annotation
            # for an input field the snippet never wrote.
            next if ($identity{$$slot} // -1) == $id;
            if ($incremental || exists $retained{$id} || $id % 4 == 0) {
                $$slot=$retained{$id} //= $live{$id} // $$slot;
            } else {
                # Even a live object must stay pinned until all copies
                # sent in this batch have traversed the pipeline.
                $$slot=$batch{$id} //= $previous{$id} // $live{$id} // $$slot;
            }
            $identity{$$slot}=$id;
        }
    }
    if (my $id=$q->{patch_id}) {
        # An intervening native operation may have written to a row
        # still reachable through a user variable or a window in Perl.
        my $row=$retained{$id} // $live{$id};
        if (defined $row) {
            for my $change (@{$q->{patches}}) {
                my ($parts,$new)=@$change;
                if (@$change == 1) {
                    delete $row->{$parts->[0]};
                    next;
                }
                my $field=slot($row,$parts,1,0);
                $$field=$new;
            }
        }
        send_result({});
        next;
    }
    # The reference implementation copies the window arrays, but shares
    # their records. A previous row contains edits from its own execution
    # and writes through $A survive until the affected row becomes current.
    my ($window,$history);
    if (exists $q->{window_before} && $q->{phase} eq 'code') {
        $window=$windows{$scope} //= {before=>[],after=>[]};
        my $current=shift @{$window->{after}};
        $q->{r}=$current if defined $current;
        my $next=$window->{after};
        for my $i (0..$#{$q->{after}}) {
            $next->[$i] //= $q->{after}[$i];
        }
        $q->{before}=[@{$window->{before}}];
        $history=[@{$window->{before}}] if $q->{buffered};
        $q->{after}=[@$next[0..$#{$q->{after}}]];
    }
    if (!$sdk && $mode eq 'xform') {
        for my $neighbor (@{$q->{before} || []}, @{$q->{after} || []}) {
            bless $neighbor, 'App::RecordStream::Record' if ref($neighbor) eq 'HASH';
        }
    }
    $paths=$q->{paths} if exists $q->{paths};
    $chain_keys=$q->{chain_keys} if exists $q->{chain_keys};
    my $changes;
    if($mode eq 'annotate' && !$sdk){
        $changes={};
        # annotate.pm copies the root with as_hash before tying it.
        # An upstream stage may already have blessed the input record.
        $q->{r}=record_writes({%{$q->{r}}},$changes,'');
        if (my $id=$q->{annotation_id}) {
            $annotations{$id}=$changes;
            $identity{$q->{r}}=$id;
            $retained{$id}=$q->{r};
        }
    }
    # A reply writes a number with 15 digits. Where those do not give the
    # number back, the host cannot tell one the snippet left alone from
    # one it rounded. It names those numbers and is told which changed.
    $exact_paths=$q->{exact_paths} if exists $q->{exact_paths};
    my $exact;
    if ($exact_paths && @$exact_paths) {
        my $record=$q->{r};
        my $hash=UNIVERSAL::isa($record,'HASH');
        $exact=[map {
            my $leaf=$hash && @$_ == 1 ? $record->{$_->[0]} : leaf_at($record,$_);
            ref($leaf) ? undef : $leaf
        } @$exact_paths];
    }
    my $r=$sdk ? RecsSDK->new($q->{r}) : App::RecordStream::Record->new($q->{r});
    # Pre/post hooks have no current input record in the original CLI.
    $r=undef if !$sdk && $mode eq 'xform' && $q->{phase} ne 'code';
    $r=undef if !$sdk && $mode eq 'aggregate' && $q->{phase} ne $init->{record_phase};
    @inputs=();@outputs=();$suppress=0;
    my ($result,$printed,$failure)= (undef,'',undef);
    # Perl snippets can transfer control to the surrounding input loop.
    # A bare block supplies that target. Only next runs its continue
    # block, and an ordinary return (even undef) reaches the assignment.
    my $control = "last";
    {
        # The protocol's setup message and batches have their own physical
        # line numbers. Scalar range operators use the input record number.
        tell(ARGV) if defined $q->{line};
        local $. = $q->{line}-$line_base if defined $q->{line};
        local $ARGV = $q->{filename};
        # Internal protocol I/O is not an error from the user's snippet.
        local $! = 0;
        $result=eval { $functions->{$q->{phase}}->($r,$q->{filename},$q->{before},$q->{after},$q->{line},$q->{other},$q->{a},$q->{b}) };
        if ($@) {
            my $error=$@;
            if ($sdk) { $failure="Runtime error in $mode snippet: $error" }
            elsif ($mode eq 'xform' && $q->{phase} eq 'pre') { $failure=$error }
            elsif ($mode eq 'join') { warn "Code died with $error\n"; $result=$r }
            elsif ($mode eq 'aggregate') { $result={__exception=>$error} }
            else { print STDERR $error; exit 255 }
        }
        $control = undef;
    } continue {
        $control = "next" if defined $control;
    }
    undef $retiring;
    push @$history,@retired if @retired;
    if ($window) {
        unshift @{$window->{before}},$r;
        pop @{$window->{before}} if @{$window->{before}} > $q->{window_before};
        # The records already read for lookahead precede push_input.
        push @{$window->{after}},@inputs if @inputs;
    }
    # A filename is attached when a row is pushed. A user variable
    # can still point to the very same row on subsequent calls.
    if (defined $q->{window_filename}) {
        for my $v ($suppress ? () : ref($result) eq 'ARRAY' ? @$result : ($result), @outputs) {
            next unless ref($v) eq 'HASH' || ref($v) eq 'App::RecordStream::Record';
            my $spec=$q->{window_filename};
            my $slot=ref($spec) ? slot($v,$spec,1,0) : App::RecordStream::KeySpec::find_key($v,$spec);
            $$slot=$q->{filename};
        }
    }
    if (my $ahead=$q->{downstream_after}) {
        # Keep just the roots that the next xform is waiting to run.
        # Its first callback may be several input rows away.
        my $pending=$lookahead{$scope} //= [];
        push @$pending,($suppress ? () : ref($result) eq 'ARRAY' ? @$result : ($result)), @outputs;
        shift @$pending while @$pending > $ahead+1;
    }
    $printed=take_output();
    if(defined $failure){
        if(!$sdk && $q->{phase} eq 'pre'){
            send_result({pre_error=>$failure,printed=>$printed});
        } else {
            send_result({error=>$failure});
        }
        next
    }
    # join pushes its original database record after the expression.
    # Mutating its fields is observable, replacing the local $d is not.
    $result=$r if !$sdk && $mode eq 'join';
    my $truth=$result ? 1 : 0;
    if($mode eq 'eval' && !$sdk && defined $result){$result="$result"}
    if($mode eq 'grep'||$mode eq 'assert'){$result=undef}
    # For xform the return value is the same record. Send it just once.
    my $reply={truth=>$truth};
    if (%new_keys) {
        $reply->{chain_keys}={%new_keys};
        %new_keys=();
    }
    $reply->{control}=$control if defined $control;
    $reply->{changes}=$changes if defined $changes;
    $reply->{r}=$r if $mode ne 'xform' && ($mode ne 'eval' || $sdk) && !defined $changes;
    $reply->{value}=$result if defined($result);
    # A single replacement hash is passed through as-is. In contrast,
    # records inside a returned array or push_output are blessed by xform.
    $reply->{unblessed}=1 if $mode eq 'xform' && ref($result) eq 'HASH' && ($q->{preserve_refs} || $init->{stage});
    $reply->{output}=\@outputs if @outputs;
    $reply->{input}=\@inputs if @inputs;
    $reply->{history}=$history if $history && @$history;
    if (!$sdk && ($mode eq 'aggregate' || $init->{stage})) {
        # Keep record methods on values created or forwarded by any
        # snippet stage. Top-level input and output rows are reblessed
        # by the receiver. Only nested records need annotations there.
        local $buffered=$q->{buffered};
        local %revisions;
        ++$message_number;
        my (@classes,@shared);
        for my $field ($mode eq 'aggregate' ? ('value') : qw(value r output input changes history)) {
            my $v=$reply->{$field};
            next unless ref $v;
            my (@paths,@aliases);
            record_paths($v, [$field], \@paths, {}, $q->{preserve_refs} ? \@aliases : undef);
            if ($buffered && !defined($q->{window_before}) && ($field eq 'value' || $field eq 'r' || $field eq 'output')) {
                for my $path (@aliases) {
                    my $id=$path->[0];
                    next unless defined $live{$id};
                    my $kind=ref($live{$id});
                    push @{$watched{$scope}},$id if $kind eq 'HASH' || $kind eq 'ARRAY';
                }
            }
            my $skip=$mode eq 'aggregate' ? 0 : ref($v) eq 'ARRAY' ? 2 : 1;
            push @classes,grep { @$_ > $skip } @paths;
            # Preserve top-level xform identities as well. The input
            # may be pushed twice, or edited by a later window.
            my $root=$field eq 'history' || ($q->{annotation_id} && $field eq 'value')
                     || ($mode eq 'xform' && $field =~ /^(?:value|output)$/)
                     || (($mode eq 'grep' || $mode eq 'assert') && $field eq 'r' && $q->{preserve_refs});
            push @shared,grep { @$_ > $skip+1-($root ? 1 : 0) } @aliases;
        }
        $reply->{revisions}=[map {0+$_} keys %revisions] if %revisions;
        $reply->{shared_paths}=\@shared if @shared;
        $reply->{record_paths}=\@classes if @classes;
    }
    $reply->{suppress}=1 if $suppress;
    $reply->{printed}=$printed if length $printed;
    $reply->{stdout_closed}=1 unless defined fileno(STDOUT);
    if ($main::closed_argv) {
        $line_base=$q->{line}||0;
        $reply->{closed_argv}=1;
        $main::closed_argv=0;
    }
    $reply->{reopened_stdin}=1 unless tied(*STDIN);
    $reply->{cwd}=Cwd::getcwd() if $check_directory;
    $reply->{slurp}=1 unless defined $/;
    if (!$sdk && !$init->{stage} && !exists($reply->{stdout_closed}) &&
        (defined($\) || ($check_stdout && (select() ne 'main::STDOUT' ||
          (join ':',(stat STDOUT)[0,1]) ne $initial_stdout)))) {
        $reply->{write_records}=1;
    }
    # Do not let an unrelated errno from a pipe operation determine the
    # status of a failed JSON encoding.
    local $! = 0;
    $reply=transport_text({},0,$reply) if $external;
    if ($mode eq 'eval' && !$sdk && defined $reply->{value}
        && !utf8::is_utf8($reply->{value}) && $reply->{value}=~/[\x80-\xff]/) {
        $reply->{value_octets}=1;
    }
    local $RecsStageJSON::carry=$q->{preserve_refs};
    local $RecsStageJSON::linked=$q->{linked};
    local %RecsStageJSON::nested;
    if ($q->{linked}) {
        for my $field (qw(r value output input)) {
            my $v=$reply->{$field};
            RecsStageJSON::keep_nested($_) for ref($v) eq 'ARRAY' ? @$v : ($v);
        }
    }
    for my $part (qw(r value output input changes history)) {
        # Looked up one at a time: a slice in a loop would add the keys.
        my $value=$reply->{$part};
        settle($value) if ref $value;
    }
    if ($exact) {
        # Most snippets leave them all alone, and then no place is named.
        $reply->{checked}=1;
        for my $part (qw(r value output)) {
            my $value=$reply->{$part};
            my $type=reftype($value) // next;
            if ($type eq 'HASH') {
                my $changed=changed_in($value,$exact_paths,$exact);
                $reply->{changed}{$part}=$changed if @$changed;
            } elsif ($type eq 'ARRAY') {
                my @each=map {
                    (reftype($_) // '') eq 'HASH' ? changed_in($_,$exact_paths,$exact) : []
                } @$value;
                $reply->{changed}{$part}=\@each if grep { @$_ } @each;
            }
        }
    }
    send_result($reply);
}
