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
sub TIEHANDLE { bless {source=>$_[1]||'stdin',args=>\@main::ARGV},$_[0] }
sub TELL { 0 }
sub CLOSE {
    if ($_[0]{source} eq 'argv') { $main::closed_argv=1; return 1 }
    untie *main::STDIN;
    return close main::STDIN;
}
sub READ {
    my ($self,undef,$size,$offset)=@_;
    die "Negative length" if $size<0;
    my $bytes=main::record_method('read_bytes',{},$self->{source},$size);
    utf8::downgrade($bytes);
    $offset//=0;
    $_[1]//='';
    $_[1].="\0" x ($offset-length($_[1])) if $offset>length($_[1]);
    substr($_[1],$offset)=$bytes;
    return length($bytes);
}
sub GETC {
    my $byte;
    return $_[0]->READ($byte,1) ? $byte : undef;
}
sub BINMODE { 1 }
sub EOF { main::record_method('at_eof',{},$_[0]{source}) }
sub OPEN {
    shift;
    untie *main::STDIN;
    return @_==2 ? open(main::STDIN,$_[0],$_[1]) : open(main::STDIN,$_[0]);
}
sub FILENO { 0 }
sub _next {
    my ($self)=@_;
    my $line=main::record_method(defined($/) ? 'read_line':'read_rest',{},$self->{source});
    return $line if defined($line) || $self->{source} ne 'argv';
    # A local @ARGV may supply its own file list. Never consume names
    # already managed by the command's outer record loop.
    return undef if $self->{args}==\@main::ARGV;
    while (1) {
        if (my $fh=$self->{local_file}) {
            my $text=readline $fh;
            return $text if defined $text;
            delete $self->{local_file};
        }
        return undef unless @main::ARGV;
        $main::ARGV=shift @main::ARGV;
        open(my $fh,'<',$main::ARGV) or do { warn "Can't open $main::ARGV: $!\n"; next };
        $self->{local_file}=$fh;
    }
}
sub READLINE {
    my ($self)=@_;
    return $self->_next unless wantarray;
    my @lines;
    while(defined(my $line=$self->_next)){push @lines,$line}
    return @lines;
}
package main;

# A user's own Perl operation may pass Perl references and callbacks for
# custom options. Built-in command flags are always parsed by Rust.
package App::RecordStream::Operation;
sub parse_options {
    my ($self,$argv,$spec,$cfg)=@_;
    require Getopt::Long;
    my $parser=Getopt::Long::Parser->new(config=>['no_ignore_case',@{$cfg||[]}]);
    $self->{WANTS_HELP}=1 unless $parser->getoptionsfromarray($argv,%$spec);
}
sub get_wants_help { $_[0]{WANTS_HELP} }

package App::RecordStream::OptionalRequire;
our $PRINT_WARNING=1;
my @missing;
sub _load {
    my ($caller,$module,@options)=@_;
    return 0 unless defined($module) && $module=~/^\w+(?:::\w+)*$/;
    my $path=$module;
    $path=~s!::!/!g;
    my $loaded=eval {require "$path.pm";1};
    if (!$loaded && $module eq 'JSON::MaybeXS') {
        # Like a fatpacked script, provide the core decoder on minimal Perl.
        @JSON::MaybeXS::ISA=('JSON::PP');
        $INC{"JSON/MaybeXS.pm"}=__FILE__;
        $loaded=1;
    }
    if ($loaded){
        my $ok=eval "package $caller; \$module->import(\@options); 1";
        return 1 if $ok;
    }
    push @missing,$module;
    warn "$0 requires missing module $module\n" if $PRINT_WARNING;
    return 0;
}
sub optional_use { _load(scalar caller,@_) }
sub import {shift; _load(scalar caller,@_) if @_}
sub require_done {die "Please install missing modules above to use this script\n" if @missing}
package main;
$INC{"App/RecordStream/OptionalRequire.pm"}=__FILE__;
