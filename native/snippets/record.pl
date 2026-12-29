# Compatibility methods of the original Perl snippet's $r. The typed
# --lang perl SDK deliberately keeps its own get/set and return semantics.
package App::RecordStream::Record;
our @ISA=('RecsSDK');
our $AUTOLOAD;
my %groups;
sub new {
    my $class=shift;
    return bless((@_ == 1 && ref($_[0]) ? $_[0] : {@_}), $class);
}
sub exists { exists $_[0]->{$_[1]} }
sub get { $_[0]->{$_[1]} }
sub set {
    my ($r,$k,$v)=@_;
    my $old=$r->{$k};
    $r->{$k}=$v;
    return $old;
}
sub AUTOLOAD {
    my $r=shift;
    return $r->get($1) if $AUTOLOAD =~ /::get_(.*)$/;
    return $r->set($1,@_) if $AUTOLOAD =~ /::set_(.*)$/;
    die "Unknown record method $AUTOLOAD";
}
sub DESTROY {}
sub as_hash { %{$_[0]} }
sub as_hashref { +{%{$_[0]}} }
sub cmp { my ($r,$other,@keys)=@_; return main::record_method('compare',$r,join(',',@keys),$other); }
sub sort {
    my ($list,@keys)=@_;
    my $indices=main::record_method('sort',{},join(',',@keys),$list);
    return @$list[@$indices];
}
sub get_key_list_for_spec { main::record_method('keys',@_) }
# has_key_spec uses a throwing, vivifying lookup. The first miss
# creates an undef slot and stops if an intermediate key was absent.
# A successfully resolved path then uses the same accessor on later rows.
my %checked_path;
sub has_key_spec {
    my ($r,$spec)=@_;
    my $parts=$checked_path{$spec} // main::record_method('vivify',$r,$spec);
    my $slot=\$r;
    for my $key (@$parts) {
        if (defined $$slot && !ref $$slot) {
            require Data::Dumper;
            die "Cannot look for $key in scalar: ".Data::Dumper::Dumper($$slot);
        }
        return 0 if !defined $$slot && !$checked_path{$spec};
        if (ref($$slot) eq 'ARRAY' && $key !~ /^#\d+$/) {
            require Data::Dumper;
            die "Cannot select non-numeric index: $key (did you forget to prefix with a '#'?) for array: ".Data::Dumper::Dumper($$slot);
        }
        $slot=$key =~ /^#(\d+)$/ ? \($$slot->[$1]) : \($$slot->{$key});
    }
    $checked_path{$spec}=$parts;
    return 1;
}
sub guess_key_from_spec {
    my ($r,$spec,$no_vivify,$throw)=@_;
    my $parts=main::record_method(($no_vivify || $throw)?'keys':'vivify',$r,$spec);
    if(!@$parts) {
        die "NoSuchKey: $spec" if $throw;
        my $null;
        return \$null;
    }
    my $ref=\$r;
    for my $key (@$parts) {
        $ref= $key =~ /^#(\d+)$/ ? \($$ref->[$1]) : \($$ref->{$key});
    }
    return $ref;
}
sub get_keys_for_group {
    my ($r,$spec,$rerun)=@_;
    return main::record_method('group',$r,$spec) if $rerun;
    return $groups{$spec} //= main::record_method('group',$r,$spec);
}
sub get_group_values {
    my ($r,@args)=@_;
    return [ map { ${$r->guess_key_from_spec($_)} } @{$r->get_keys_for_group(@args)} ];
}
package main;

package App::RecordStream::KeySpec;
sub new { bless {spec=>$_[1]}, $_[0] }
sub guess_key { $_[1]->guess_key_from_spec($_[0]{spec},@_[2..$#_]) }
sub find_key { my $r=shift; $r->guess_key_from_spec(@_) }
sub has_key_spec { $_[1]->has_key_spec($_[0]{spec}) }
sub get_key_list_for_spec { $_[1]->get_key_list_for_spec($_[0]{spec}) }

package App::RecordStream::KeyGroups::Group;
my %spelling;
sub new { my $self=bless {},shift; $self->parse_group(@_); return $self; }
sub parse_group {
    my ($self,$spec)=@_;
    %$self=%{main::record_method('parse_group',{},$spec)};
    $spelling{$self}=$spec;
}
sub DESTROY {delete $spelling{$_[0]}}
sub get_fields {main::record_method('group',$_[1],$spelling{$_[0]})}

package App::RecordStream::KeyGroups;
sub new {
    my $class=shift;
    my @groups=map { /^!/ ? App::RecordStream::KeyGroups::Group->new($_) : $_ } split /,/,join(',',@_);
    return bless {KEY_GROUPS=>\@groups},$class;
}
sub has_any_group { scalar grep {ref} @{$_[0]{KEY_GROUPS}} }
sub get_keyspecs_for_record {
    my ($self,$r)=@_;
    return [map { @{ref($_) ? $_->get_fields($r) : main::record_method('group',$r,$_)} } @{$self->{KEY_GROUPS}}];
}
package main;
# User snippets may explicitly import the already bundled record classes.
$INC{"App/RecordStream/$_.pm"}=__FILE__ for qw(Record KeySpec KeyGroups);
