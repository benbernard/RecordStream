package App::RecordStream::Operation::asofjoin;
use strict;
use warnings;
use base qw(App::RecordStream::Operation);
use App::RecordStream::KeySpec;
use JSON::PP ();
use POSIX ();
use Encode ();
use App::RecordStream::Record;

sub init {
  my ($self, $args) = @_;
  my ($time, $by, $age, @fields);
  $self->parse_options($args, {
    'time=s' => \$time, 'by|key|k=s' => \$by, 'max-age=s' => \$age,
    'field|f=s' => sub { push @fields, split /,/, $_[1], -1 },
  });
  die "Expected --time, --field and an observations file\n" unless @$args == 1 && @fields && length($time);
  for my $arg (@fields, $time, $by, $self->{FILENAME_KEY}) {
    next if !defined $arg || utf8::is_utf8($arg);
    $arg = Encode::decode('UTF-8', $arg, Encode::FB_CROAK());
  }
  for my $item (['time', $time], ['by', $by]) {
    my ($name, $key) = @$item;
    next unless defined $key;
    die "Invalid key spec\n" if !length($key) || $key =~ /^[!@#]/;
    $self->{$name} = App::RecordStream::KeySpec->new($key)->{PARSED_KEYS};
  }
  my %seen;
  die "Invalid destination\n" if grep { !length || $seen{$_}++ || /\A(?:__proto__|constructor|prototype)\z/ } @fields;
  $self->{fields} = \@fields;
  if (defined $age) {
    die "Invalid maximum age\n" unless $age =~ /\A(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?\z/ && POSIX::isfinite(0+$age);
    $self->{age} = 0+$age;
  }
  my $path = shift @$args;
  die "Expected a regular file\n" unless -f $path;
  open(my $fh, '<:raw', $path) or die "Observations: $!\n";
  $self->{file} = $fh;
  $self->{json} = JSON::PP->new->utf8->allow_nonref->canonical;
}

sub lookup {
  my ($row, $parts) = @_;
  for my $part (@$parts) {
    if (ref($row) eq 'HASH') { $row = $row->{$part} }
    elsif (ref($row) eq 'ARRAY' && $part =~ /^#([0-9]+)$/) { $row = $row->[$1] }
    else { die "Missing key\n" }
  }
  if (ref($row) eq 'Math::BigFloat' || ref($row) eq 'Math::BigInt') {
    $row = $row->numify;
  }
  die "Expected a non-null scalar\n" if !defined($row) || (ref($row) && !JSON::PP::is_bool($row));
  return $row;
}

sub parse_row {
  my ($self, $line, $side) = @_;
  $line =~ s/\A\xEF\xBB\xBF// if $side eq 'event' && !exists $self->{last}{$side};
  my $row = $self->{json}->decode($line);
  # JSON::PP may decode a very wide integer as a string. Inspect such keys
  # separately so a floating-point comparison cannot alter output fields.
  my $keys = $line =~ /[0-9]{19}/ ? JSON::PP->new->utf8->allow_bignum->decode($line) : $row;
  die "Expected a JSON object\n" unless ref($row) eq 'HASH';
  my $time = lookup($keys, $self->{time});
  die "Expected a numeric timestamp\n" if ref($time) || $self->{json}->encode($time) =~ /^"/ || !POSIX::isfinite($time);
  die "Unsorted $side stream\n" if defined $self->{last}{$side} && $time < $self->{last}{$side};
  $self->{last}{$side} = $time;
  my $by = '';
  if ($self->{by}) {
    my $key = lookup($keys, $self->{by});
    $by = $self->{json}->encode($key);
    if (!ref($key) && $by !~ /^"/) {
      die "Group number out of range\n" unless POSIX::isfinite($key);
      $by = sprintf('%.17g', 0 + $key);
    }
  }
  return [$time, $by, $row];
}

sub advance {
  my ($self) = @_;
  my $fh = $self->{file};
  my $line = <$fh>;
  die "Observations read error: $!\n" if !defined($line) && !eof($fh);
  return $self->{next} = defined $line ? $self->parse_row($line, 'observation') : undef;
}

# Older JSON::PP backends stringify native Perl comparisons as "" and
# "1". Preserve the boolean type at the in-memory chain boundary, without
# guessing from string values or requiring a newer Perl to load this module.
my $is_bool = eval q{use builtin qw(is_bool); no warnings 'experimental::builtin'; sub { is_bool($_[0]) }};
sub json_value {
  my ($v) = @_;
  return $v ? JSON::PP::true : JSON::PP::false if $is_bool && $is_bool->($v);
  return [map { json_value($_) } @$v] if ref($v) eq 'ARRAY';
  return {map { $_ => json_value($v->{$_}) } keys %$v} if ref($v) eq 'HASH';
  return $v;
}

sub accept_record {
  my ($self, $record) = @_;
  return $self->accept_line($self->{json}->encode(json_value({ %$record })));
}

sub accept_line {
  my ($self, $line) = @_;
  my ($time, $by, $row) = @{$self->parse_row($line, 'event')};
  $self->advance() unless exists $self->{next};
  while (my $obs = $self->{next}) {
    last if $obs->[0] > $time;
    $self->{active}{$obs->[1]} = $obs;
    $self->advance();
  }
  my $found = $self->{active}{$by};
  $found = undef if $found && defined $self->{age} && $time - $found->[0] > $self->{age};
  for my $name (@{$self->{fields}}) {
    die "Existing event field: $name\n" if exists $row->{$name};
    $row->{$name} = $found ? $found->[2]{$name} : undef;
  }
  if (defined $self->{FILENAME_KEY}) {
    my $record = App::RecordStream::Record->new(%$row);
    ${$record->guess_key_from_spec($self->{FILENAME_KEY})} = 'NONE';
    $row = { %$record };
  }
  $self->push_line($self->{json}->encode($row));
  return 1;
}

sub stream_done {
  my ($self) = @_;
  while ($self->advance()) {}
  close $self->{file} or die "Observations close error: $!\n";
}

sub usage {
  my $options = $_[0]->options_string([
    ['time <key>', 'Numeric timestamp key in both inputs.'],
    ['by|key|k <key>', 'Optional grouping key in both inputs.'],
    ['field|f <keys>', 'Copy top-level observation fields. Repeat or use commas.'],
    ['max-age <N>', 'Inclusive maximum observation age.'],
  ]);
  return <<USAGE;
Usage: recs-asofjoin --time <key> --field <keys> [options] OBSERVATIONS
   Join ordered events to the last matching observation at or before each event.

Arguments:
$options

Examples:
   Join prices by host
      recs-asofjoin --time t --by host --field price prices.jsonl
   Expire old observations
      recs-asofjoin --time t --max-age 2 -f price prices.jsonl
USAGE
}
1;
