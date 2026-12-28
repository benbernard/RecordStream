# Called by the fatpacked recs solely to discover and display documentation.
# A help request should work even without optional database/packet drivers.
use strict;
use warnings;
use App::RecordStream::OptionalRequire ();
use App::RecordStream::Operation;

no warnings 'redefine';
local *App::RecordStream::OptionalRequire::import = sub {};
local *App::RecordStream::OptionalRequire::require_done = sub {};
local $INC{'MongoDB.pm'} = __FILE__;
# fromps calls fields() even when rendering the built-in cross-platform list.
local $ENV{GENERATING_STATIC_DOC} = 1 if $ARGV[0] eq 'fromps';
sub Proc::ProcessTable::new { bless {}, shift }
sub Proc::ProcessTable::fields { () }

# Declarations needed at compile time by modules with optional imports.
# No data operations or constructors are run by this script.
sub App::RecordStream::Operation::fromxml::uniq;
{
    no strict 'refs';
    for my $constant (qw(ETH_TYPE_IP ETH_TYPE_ARP IP_PROTO_TCP IP_PROTO_UDP
        IP_FLAG_MOREFRAGS IP_FLAG_DONTFRAG IP_FLAG_CONGESTION FIN SYN RST PSH
        ACK URG ECE CWR ARP_OPCODE_REQUEST ARP_OPCODE_REPLY RARP_OPCODE_REQUEST
        RARP_OPCODE_REPLY)) {
        *{"App::RecordStream::Operation::fromtcpdump::$constant"} = sub () { 0 };
    }
}

sub help_for {
    my ($name) = @_;
    my $class = App::RecordStream::Operation::load_operation("recs-$name");
    my $op = bless {}, $class;
    $op->init_help();
    return $op;
}

sub flags {
    my ($op) = @_;
    my %options;
    while (my ($topic, $h) = each %{$op->{HELP_TYPES}}) {
        next unless $h->{USE};
        $options{"--".($h->{OPTION_NAME} || "help-$topic")} = $h->{CODE};
    }
    return %options;
}

# The option inventory stops the original initializer at GetOptions.
# No parsed options are applied and no input is read.
if ($ARGV[0] eq 'option-inventory') {
    require Tie::IxHash;
    for my $name (map { s/^App::RecordStream::Operation:://r } App::RecordStream->operation_packages) {
        my $op = help_for($name);
        my @specs;
        unless ($name eq 'examples' || $name eq 'story') {
            my $config = Getopt::Long::Configure();
            local *App::RecordStream::Operation::GetOptions = sub {
                my %args = @_;
                @specs = sort keys %args;
                die "captured\n";
            };
            eval { $op->init(['--help']); };
            die "$name: $@" unless $@ eq "captured\n";
            Getopt::Long::Configure($config);
        }
        print join("\t", $name, @specs), "\n";
    }
    for my $mode (qw(main mysql oracle pg sqlite)) {
        my $spec = App::RecordStream::DBHandle::get_option_spec($mode, {});
        print join("\t", "DBHandle/$mode", sort keys %$spec), "\n";
    }
    exit 0;
}
if ($ARGV[0] eq 'inventory') {
    for my $name (map { s/^App::RecordStream::Operation:://r } App::RecordStream->operation_packages) {
        my $op = eval { help_for($name) };
        die "$name: $@" unless $op;
        my %flags = flags($op);
        print join(" ", $name, sort keys %flags), "\n";
    }
    exit 0;
}
my $op = help_for($ARGV[0]);
my %flags = flags($op);
my $code = $flags{$ARGV[1]} or die "Unknown help topic\n";
$code->($op);
exit 1;
