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
    my $id = 0;
    for my $constant (qw(ETH_TYPE_IP ETH_TYPE_ARP IP_PROTO_TCP IP_PROTO_UDP
        IP_FLAG_MOREFRAGS IP_FLAG_DONTFRAG IP_FLAG_CONGESTION FIN SYN RST PSH
        ACK URG ECE CWR ARP_OPCODE_REQUEST ARP_OPCODE_REPLY RARP_OPCODE_REQUEST
        RARP_OPCODE_REPLY)) {
        # The opcode names are keyed by constant value. Keep them distinct
        # when the optional packet modules are absent.
        my $value = ++$id;
        *{"App::RecordStream::Operation::fromtcpdump::$constant"} = sub () { $value };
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
# Export the formatting calls, keeping literal examples and option prefixes
# outside the reflowable regions. A newline is part of format_text's result.
if ($ARGV[0] eq 'line-breaks') {
    require JSON::PP;
    require Text::Autoformat;
    my $codec = JSON::PP->new->ascii->canonical;
    while (my $line = <STDIN>) {
        my ($indent, $text) = @{$codec->decode($line)};
        my @variants;
        my $limit = $indent + length($text) + 1;
        for my $width ($indent + 5 .. $limit) {
            my $formatted = Text::Autoformat::autoformat($text, {
                left => $indent + 1, right => $width, all => 1,
            });
            $formatted =~ s/^ {$indent}//;
            chomp $formatted;
            push @variants, [$width, $formatted] if !@variants || $formatted ne $variants[-1][1];
        }
        print $codec->encode(\@variants), "\n";
    }
    exit 0;
}
if ($ARGV[0] eq 'templates') {
    require JSON::PP;
    my $codec = JSON::PP->new->ascii->canonical;
    my %pages;
    my @regions;
    local *App::RecordStream::Operation::format_text = sub {
        my ($self,$text,$indent) = @_;
        $indent ||= 0;
        my $id = scalar @regions;
        push @regions, [$indent, $text];
        return (' ' x $indent)."\x1e$id\x1f\n";
    };
    my @names = map { s/^App::RecordStream::Operation:://r } App::RecordStream->operation_packages;
    # Help itself runs without any operation-specific plug-ins loaded.
    for my $name ('help', grep { $_ ne 'help' } @names) {
        next if $name eq 'story' || $name eq 'examples';
        local $ENV{GENERATING_STATIC_DOC} = 1 if $name eq 'fromps';
        my $op = help_for($name);
        if ($name eq 'collate') {
            App::RecordStream::Aggregator->load_implementations();
            $op->{CLUMPER_OPTIONS} = App::RecordStream::Clumper::Options->new();
        }
        App::RecordStream::Deaggregator->load_implementations() if $name eq 'decollate';
        my %flags = flags($op);
        for my $flag (sort keys %flags) {
            my $text = '';
            open my $fh, '>', \$text or die $!;
            local *STDOUT = $fh;
            $flags{$flag}->($op);
            close $fh;
            $pages{"$name\t$flag"} = $text;
        }
    }
    print $codec->encode([\%pages, \@regions]);
    exit 0;
}
my $op = help_for($ARGV[0]);
my %flags = flags($op);
my $code = $flags{$ARGV[1]} or die "Unknown help topic\n";
$code->($op);
exit 1;
