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
    return CORE::sort { $a->cmp($b,@keys) } @$list;
}
sub get_key_list_for_spec { main::record_method('keys',@_) }
sub has_key_spec { scalar(@{$_[0]->get_key_list_for_spec($_[1])}) ? 1 : 0 }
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
