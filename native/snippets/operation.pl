# Minimal in-process API for Perl scripts that construct a stream operation.
# These proxies retain only an integer handle. Parsing and record processing
# are done by the Rust command implementation over the existing SDK pipe.
package App::RecordStream::Operation;
sub new {
    my ($class,$args,$next)=@_;
    my $self=bless {next=>$next},$class;
    if ($class=~/::Operation::(\w+)$/) {
        $self->{handle}=main::record_method('open_stage',{},$1,$args||[]);
    }
    return $self;
}
sub _deliver {
    my ($self,$text)=@_;
    my $next=$self->{next};
    if(!$next) {print $text;return 1}
    for my $line (split /\n/,$text) {
        if ($line=~/^\{/ && $next->can("accept_record")) {
            $next->accept_record(App::RecordStream::Record->new(JSON::PP->new->decode($line)));
        } else {
            $next->accept_line($line);
        }
    }
    return 1;
}
sub accept_line {
    my ($self,$line)=@_;
    return $self->_deliver(main::record_method('send_stage',{},"$self->{handle}",$line));
}
sub accept_record {
    my ($self,$row)=@_;
    return $self->_deliver(main::record_method('send_stage',$row,"$self->{handle}",undef));
}
sub finish {
    my ($self)=@_;
    my $ok=$self->_deliver(main::record_method('end_stage',{},"$self->{handle}",undef));
    $self->{next}->finish() if $self->{next} && $self->{next}->can('finish');
    return $ok;
}
package main;
$INC{"App/RecordStream/Operation.pm"}=__FILE__;
sub init_operations {
    my $names=shift;
    no strict 'refs';
    for my $name (@$names) {
        @{"App::RecordStream::Operation::${name}::ISA"}=('App::RecordStream::Operation');
        $INC{"App/RecordStream/Operation/$name.pm"}="FatPacked::Native::Operation::$name";
    }
}

package RecsInput;
sub TIEHANDLE { bless {},$_[0] }
sub READLINE {
    return main::record_method('read_line',{},'') unless wantarray;
    my @lines;
    while(defined(my $line=main::record_method('read_line',{},''))){push @lines,$line}
    return @lines;
}
package main;
