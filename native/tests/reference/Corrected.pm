package Corrected;
# Corrections to Perl recs 4.0.25 for the differential tests.
#
# Native recs is compared with Perl on every case. Where native is
# deliberately more correct, this module makes the same correction in
# Perl, so the two still have to agree byte for byte. Each correction
# is listed in docs/native/intentional-differences.md. The module is
# loaded with PERL5OPT=-MCorrected and patches the fatpacked recs once
# its own modules can be found.
use strict;
use warnings;
use Scalar::Util ();
use B ();

# A field the record does not have. Reading it gives undef and leaves
# the record as it is. Assigning to it creates the field.
package Corrected::Absent {
    sub TIESCALAR { my ($class, $make) = @_; bless [$make], $class }
    sub FETCH { $_[0][1] ? ${ $_[0][1] } : undef }
    sub STORE { my ($self, $value) = @_; $self->[1] ||= $self->[0]->(); ${ $self->[1] } = $value }
}

# Leave every scalar of a record with the one type it was created with.
sub exact {
    no warnings;
    my ($value, $seen) = (@_, {});
    my $type = Scalar::Util::reftype($value) // return;
    return if $seen->{ Scalar::Util::refaddr($value) }++;
    for ($type eq 'HASH' ? values %$value : $type eq 'ARRAY' ? @$value : ()) {
        if (ref) {
            exact($_, $seen);
        }
        elsif (defined && !builtin::is_bool($_)) {
            # Only a scalar that has been used as both needs settling.
            my $flags = B::svref_2object(\$_)->FLAGS;
            next unless $flags & B::SVp_POK && $flags & (B::SVp_IOK | B::SVp_NOK);
            $_ = !builtin::created_as_number($_) ? "$_"
                : $flags & B::SVp_NOK ? unpack('F', pack('F', $_))
                :                       $_ + 0;
        }
    }
}

# The scalars of each record as its line gave them.
# They are kept by the address of the record, with a weak reference that
# tells a record from a later one at the same address. Nothing is attached
# to the record itself: JSON::XS does not sort the keys of a hash that
# carries magic, as a field hash would give it.
my %read;

sub remember {
    my ($record) = @_;
    my $entry = $read{ Scalar::Util::refaddr($record) } = [$record, copy($record)];
    Scalar::Util::weaken($entry->[0]);
    return;
}

sub was {
    my ($record) = @_;
    my $address = Scalar::Util::refaddr($record) // return;
    my $entry = $read{$address} // return;
    return $entry->[1] if defined $entry->[0] && Scalar::Util::refaddr($entry->[0]) == $address;
    delete $read{$address};
    return;
}

sub copy {
    no warnings 'recursion';
    my ($value) = @_;
    my $type = Scalar::Util::reftype($value) // return $value;
    return { map { $_ => copy($value->{$_}) } keys %$value } if $type eq 'HASH';
    return [ map { copy($_) } @$value ] if $type eq 'ARRAY';
    return $value;
}

# Give back to a scalar that was only read the form it was read in. Perl
# keeps a number in every form it was ever asked for, and its JSON modules
# print whichever they prefer: an integer of 19 digits that was compared
# as a number came out as 9.22337203700025e+18. A scalar that lost a form
# it had was assigned, and stays as it is.
sub unread {
    no warnings;
    my ($slot, $was) = @_;
    my $type = Scalar::Util::reftype($$slot);
    if (defined $type) {
        return if $type ne (Scalar::Util::reftype($was) // '');
        if ($type eq 'HASH') {
            exists $was->{$_} and unread(\$$slot->{$_}, $was->{$_}) for keys %$$slot;
        }
        elsif ($type eq 'ARRAY') {
            $_ <= $#$was and unread(\$$slot->[$_], $was->[$_]) for 0 .. $#$$slot;
        }
        return;
    }
    return if !defined $$slot || !defined $was || ref $was;
    my $forms = B::SVf_IOK | B::SVf_NOK | B::SVf_POK | B::SVp_IOK | B::SVp_NOK | B::SVp_POK;
    my $now = B::svref_2object($slot)->FLAGS & $forms;
    my $then = B::svref_2object(\$was)->FLAGS & $forms;
    return if $now == $then || ($then & ~$now);
    my ($value, $read) = ($$slot, $was);
    $$slot = $was if $then & B::SVf_POK ? "$value" eq "$read" : $value == $read;
}

{
    # A value that is false and is still shown as it is written.
    package Corrected::Cell;
    use overload '""' => sub { ${ $_[0] } }, 'bool' => sub { 1 }, fallback => 1;
}

INIT {
    no warnings 'redefine';
    # Any other Perl program that inherits PERL5OPT is left alone.
    eval { require App::RecordStream::KeySpec; 1 } or return;
    package App::RecordStream::KeySpec;

    # Reading a key must not add it to the record. Perl 4.0.25 took a
    # reference to the hash element to read it, which created the element
    # and any missing parent: grep '{{x}} > 1' added "x":null.
    my $slot_sub = \&_generate_keylookup_sub;
    *_generate_keylookup_sub = sub {
        my ($this, $keys, $no_vivify, $throw_error) = @_;
        my $slot = $slot_sub->(@_);
        return $slot if !@$keys;
        return sub {
            my $record = shift;
            my $ref = \$record;
            for my $key (@$keys) {
                my $node = $$ref;
                undef $ref, last unless defined $node;
                if ($key =~ /^#(\d+)$/) {
                    undef $ref, last unless $1 < @$node;
                    $ref = \($node->[$1]);
                }
                else {
                    undef $ref, last unless exists $node->{$key};
                    $ref = \($node->{$key});
                }
            }
            return $ref if $ref;
            die 'NoSuchKey' if $throw_error;
            return '' if $no_vivify;
            tie my $absent, 'Corrected::Absent', sub { $slot->($record) };
            return \$absent;
        };
    };

    # The first lookup of a spec walks the record to bind its names. That
    # walk must not create anything either.
    *_guess_key_recurse = sub {
        my ($this, $data, $key_chain, $no_vivify, $throw_error,
            $return_key_chain, $search_string, @next_strings) = @_;
        my $type = ref($data);
        if ($type eq 'SCALAR' || UNIVERSAL::isa(\$data, 'SCALAR')) {
            die "Cannot look for $search_string in scalar: " . Data::Dumper::Dumper($data);
        }
        my $key = $this->_guess_key_name_raw($data, $key_chain, $search_string);
        my $value;
        if ($type eq 'ARRAY') {
            $value = $key < @$data ? \($data->[$key]) : \(my $absent);
            $key = "#$key";
        }
        else {
            if (!exists $data->{$key}) {
                return $return_key_chain ? [] : '' if $no_vivify;
                $value = \(my $absent);
            }
            else {
                $value = \($data->{$key});
            }
        }
        if (@next_strings) {
            my $child = $$value;
            if (!defined $child) {
                die "NoSuchKey" if $throw_error;
                return $return_key_chain ? [] : '' if $no_vivify;
                $child = substr($next_strings[0], 0, 1) eq '#' ? [] : {};
            }
            return $this->_guess_key_recurse($child, [@$key_chain, $key], $no_vivify,
                $throw_error, $return_key_chain, @next_strings);
        }
        return $return_key_chain ? [@$key_chain, $key] : $value;
    };

    # Perl 4.0.25 could list the keys of a spec only because a lookup had
    # created them first. List them whether or not the record has them.
    *get_key_list_for_spec = sub {
        my ($this, $data) = @_;
        return $this->_guess_key_recurse($data, [], 0, 0, 1, @{ $this->{'PARSED_KEYS'} });
    };

    # A field keeps the type it has: a number that was printed or matched
    # as text is still a number, and a numeric string that was compared
    # as a number is still a string. Only an assignment changes the type.
    # Perl's JSON modules go by what a scalar was last used as, each in
    # its own way.
    require App::RecordStream::OutputStream;
    my $write_sub = \&App::RecordStream::OutputStream::hashref_string;
    *App::RecordStream::OutputStream::hashref_string = sub {
        if (my $was = Corrected::was($_[0])) {
            Corrected::unread(\$_[0], $was);
        }
        Corrected::exact($_[0]);
        return $write_sub->(@_);
    };
    # A record is read from a line of standard input here, and from a
    # named file or a command's output in InputStream.
    require App::RecordStream::Record;
    my $new_sub = \&App::RecordStream::Record::new;
    *App::RecordStream::Record::new = sub {
        my $record = $new_sub->(@_);
        Corrected::remember($record) if caller eq 'App::RecordStream::Stream::Base';
        return $record;
    };
    require App::RecordStream::InputStream;
    my $read_sub = \&App::RecordStream::InputStream::get_record;
    *App::RecordStream::InputStream::get_record = sub {
        my $record = $read_sub->(@_);
        Corrected::remember($record) if ref $record;
        return $record;
    };

    # A record printed as context is printed once. Perl 4.0.25 printed a
    # record again when it followed a match and came before the next one.
    require App::RecordStream::Operation::grep;
    *App::RecordStream::Operation::grep::accept_record = sub {
        my ($this, $record) = @_;
        my $result = $this->{'EXECUTOR'}->execute_code($record);
        $result = not $result if $this->{'ANTI_MATCH'};
        if ($result) {
            if ($this->{'BEFORE'}) {
                while (my $earlier = shift @{ $this->{'ACCUMULATOR'} }) {
                    $this->push_record($earlier);
                }
            }
            $this->push_record($record);
            $this->{'SEEN_RECORD'} = 1;
            $this->{'FORCED_OUTPUT'} = $this->{'AFTER'} if $this->{'AFTER'} > 0;
        }
        elsif ($this->{'FORCED_OUTPUT'}) {
            $this->push_record($record);
            $this->{'FORCED_OUTPUT'}--;
        }
        elsif ($this->{'BEFORE'} > 0) {
            push @{ $this->{'ACCUMULATOR'} }, $record;
            shift @{ $this->{'ACCUMULATOR'} }
                if @{ $this->{'ACCUMULATOR'} } > $this->{'BEFORE'};
        }
        return 1;
    };

    # flatten leaves out a field the record does not have, keeps an empty
    # array or hash as the value it is, and refuses a name the record
    # already has. Perl 4.0.25 added the missing field as null, dropped
    # the empty value and overwrote the other field.
    require App::RecordStream::Operation::flatten;
    my $has = sub {
        my ($record, $spec) = @_;
        my $node = $record;
        for my $key (@{ $record->get_key_list_for_spec($spec) }) {
            return 0 unless defined $node;
            if ($key =~ /^#(\d+)$/) {
                return 0 unless ref($node) eq 'ARRAY' && $1 < @$node;
                $node = $node->[$1];
            }
            else {
                return 0 unless UNIVERSAL::isa($node, 'HASH') && exists $node->{$key};
                $node = $node->{$key};
            }
        }
        return 1;
    };
    # Whether a record has a field is a question. Perl 4.0.25 answered it
    # by a lookup that added the field, said yes to a missing top-level
    # name, and died on a path through a number.
    # In collate, multiplex and topn a key written out in full is a key of
    # every record. Perl 4.0.25 took the key list from the first record and
    # dropped a nested key that record lacked, so the whole stream fell
    # into one group.
    if (($ARGV[0] // '') =~ /^(?:recs-)?(?:collate|multiplex|topn)$/) {
        require App::RecordStream::KeyGroups;
        my $fields_sub = \&App::RecordStream::KeyGroups::KeySpec::get_fields;
        *App::RecordStream::KeyGroups::KeySpec::get_fields = sub {
            my ($this, $record) = @_;
            goto &$fields_sub if $this->{SPEC} =~ /^\@/;
            return [join('/', @{ $record->get_key_list_for_spec($this->{SPEC}) })];
        };
    }

    # This is the answer a snippet gets. The commands keep their own use.
    my $has_sub = \&App::RecordStream::Record::has_key_spec;
    *App::RecordStream::Record::has_key_spec = sub {
        my ($record, $spec) = @_;
        goto &$has_sub if caller =~ /^App::RecordStream::(?!Executor)/;
        my $found = eval { $has->($record, $spec) };
        return $found ? 1 : 0;
    };

    my $accept_sub = \&App::RecordStream::Operation::flatten::accept_record;
    my $remove_sub = \&App::RecordStream::Operation::flatten::remove_spec;
    my $missing = \'no such field';
    *App::RecordStream::Operation::flatten::remove_spec = sub {
        my ($this, $record, $spec) = @_;
        return $missing unless $has->($record, $spec);
        return $remove_sub->(@_);
    };
    *App::RecordStream::Operation::flatten::split_field = sub {
        my ($this, $record, $name, $depth, $value) = @_;
        return if ref($value) && $value == $missing;
        my $separator = $this->{'SEPARATOR'};
        if ($depth != 0 && ref($value) eq 'ARRAY' && @$value) {
            $this->split_field($record, $name . $separator . $_, $depth - 1, $value->[$_])
                for 0 .. $#$value;
            return;
        }
        if ($depth != 0 && ref($value) eq 'HASH' && %$value) {
            $this->split_field($record, $name . $separator . $_, $depth - 1, $value->{$_})
                for keys %$value;
            return;
        }
        if ($has->($record, $name)) {
            $! = 0;
            die "recs flatten: the record already has a field $name\n";
        }
        ${ $record->guess_key_from_spec($name) } = $value;
    };

    # The commands that print a table show a field named a/b under its
    # own heading, and an array or a hash as JSON. Perl 4.0.25 looked for
    # b inside a, and printed the address of the reference.
    our ($literal, $flat, $shown);
    my (%nested, %written);
    {
        require App::RecordStream::KeyGroups;
        my $new_sub = \&App::RecordStream::KeyGroups::KeySpec::new;
        *App::RecordStream::KeyGroups::KeySpec::new = sub {
            $written{ $_[1] } = 1;
            goto &$new_sub;
        };
    }
    # Perl 4.0.25 kept its compiled lookups under the parts of a key joined
    # by hyphens, so a/b used the lookup of a field named a-b, and @a that
    # of a. Each spec has its own here.
    my %lookups;
    my $guess_sub = sub {
        my ($this, $data, $no_vivify, $throw_error) = @_;
        my $id = join("\0", $this->{'SPEC'}, $no_vivify || 0, $throw_error || 0);
        my $code = $lookups{$id} ||= do {
            my $keys = $this->_guess_key_recurse($data, [], $no_vivify || 0, $throw_error || 0, 1,
                @{ $this->{'PARSED_KEYS'} });
            $this->_generate_keylookup_sub($keys, $no_vivify || 0);
        };
        return $code->($data);
    };
    require JSON::MaybeXS;
    my $cells = JSON::MaybeXS->new(canonical => 1, allow_nonref => 1,
        allow_blessed => 1, convert_blessed => 1);
    *guess_key = sub {
        my ($this, $data) = @_;
        my $keys = $this->{'PARSED_KEYS'};
        my $ref;
        my $spec = $this->{'SPEC'};
        if ($literal && ($spec eq '' || $spec =~ m{^\@|/}) && UNIVERSAL::isa($data, 'HASH')
            && exists $data->{$spec}) {
            # A column the command took from the record is the field of
            # that name. A key the user wrote out is a key spec first.
            if ($written{$spec}) {
                $ref = eval { $guess_sub->(@_) };
                die $@ if $@ && $@ !~ /^NoSuchKey/;
            }
            $ref = \($data->{$spec}) if !ref($ref) || !defined $$ref;
        }
        elsif ($literal && $spec =~ /^\@/ && !$written{$spec}) {
            # A field named @a is not a search for a field that starts
            # with a: a record without it has nothing in that column.
            $ref = \(my $absent);
        }
        else {
            $ref = $guess_sub->(@_);
        }
        if ($flat && ref($ref) && ref($$ref) =~ /^(?:HASH|ARRAY|App::RecordStream::Record)$/) {
            Corrected::exact($$ref);
            my $text = $cells->encode($$ref);
            $nested{$text} = $$ref;
            return \$text;
        }
        if ($shown && ref($ref) && defined($$ref) && !$$ref
            && (ref($$ref) ? UNIVERSAL::isa($$ref, 'JSON::PP::Boolean') : length $$ref)) {
            # tohtml prints `value || ''`, which left the cell of a 0 or
            # of a false empty.
            my $cell = bless \(my $text = "$$ref"), 'Corrected::Cell';
            return \$cell;
        }
        return $ref;
    };
    # toptable --records prints records, not a table: a row label that is
    # an array or a hash goes out as that value, not as the text that
    # stood for it while the rows were grouped.
    {
        require App::RecordStream::Operation::toptable;
        my $class = 'App::RecordStream::Operation::toptable';
        my $records = $class->can('output_records');
        my $push = $class->can('push_record');
        no strict 'refs';
        *{"${class}::output_records"} = sub {
            my ($this, $xfields, $yfields) = @_;
            local *{"${class}::push_record"} = sub {
                my ($operation, $record) = @_;
                for my $field (@$yfields) {
                    my $label = $record->{$field};
                    $record->{$field} = $nested{$label}
                        if defined $label && !ref $label && exists $nested{$label};
                }
                return $push->($operation, $record);
            };
            return $records->(@_);
        };
    }
    my $tabular = sub {
        my ($name) = @_;
        my $class = "App::RecordStream::Operation::$name";
        for my $method (qw(accept_record stream_done)) {
            no strict 'refs';
            my $sub = $class->can($method) or next;
            my $json = $name =~ /^(?:tocsv|tohtml|toptable|todb)$/;
            *{"${class}::$method"} = sub {
                local ($literal, $flat, $shown) = ($name ne 'todb', $json, $name eq 'tohtml');
                return $sub->(@_);
            };
        }
    };
    for my $name (qw(totable toprettyprint tocsv tohtml toptable)) {
        eval "require App::RecordStream::Operation::$name; 1" or die $@;
        $tabular->($name);
    }

    # A die ends with the error number of the moment as its status. Perl
    # clears that number when it loads a command, and the commands this
    # module has loaded already are not loaded again. Clear it as before.
    require App::RecordStream::Operation;
    my $load_sub = \&App::RecordStream::Operation::load_operation;
    my $stored;
    *App::RecordStream::Operation::load_operation = sub {
        my @result = $load_sub->(@_);
        # todb stores an array or a hash as JSON too, where Perl 4.0.25
        # stored HASH(0x55d0c8a3). Its columns are key specs as before.
        # It is changed when it is asked for: loading it needs DBI.
        $tabular->('todb') if $_[0] eq 'recs-todb' && !$stored++;
        $! = 0;
        return wantarray ? @result : $result[0];
    };

    # A field with exactly the name asked for is the match even when its
    # value is null. Perl 4.0.25 tested defined, so {{n}} on
    # {"n":null,"name":"x"} read and wrote name.
    my $name_sub = \&_guess_key_name_raw;
    *_guess_key_name_raw = sub {
        my ($this, $data, $key_chain, $search_string) = @_;
        if ($this->{'FUZZY'} && !UNIVERSAL::isa($data, 'ARRAY')
            && !_search_string_to_key($key_chain, $search_string)
            && defined $search_string && exists $data->{$search_string}) {
            _add_string_key_mapping($key_chain, $search_string, $search_string);
        }
        return $name_sub->(@_);
    };
}

1;
