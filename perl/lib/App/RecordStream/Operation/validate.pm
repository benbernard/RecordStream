package App::RecordStream::Operation::validate;
use strict;
use warnings;
use base qw(App::RecordStream::Operation);
use Fcntl qw(O_CREAT O_EXCL O_WRONLY);
use JSON::PP ();
use POSIX ();
use Encode ();
use App::RecordStream::Record;

sub init {
  my ($self, $args) = @_;
  my (@specs, @coerce, $reject);
  $self->parse_options($args, {
    'schema|key|k=s' => sub { push @specs, split /,/, $_[1], -1 },
    'coerce=s' => sub { die "Invalid coercion key\n" unless length $_[1]; push @coerce, split /,/, $_[1], -1 },
    'errors-key=s' => \$self->{errors}, 'rejects=s' => \$reject,
  });
  die "Expected --schema\n" unless @specs;
  for my $arg (@specs, @coerce, $self->{errors}, $self->{FILENAME_KEY}) {
    next if !defined $arg || utf8::is_utf8($arg);
    $arg = Encode::decode('UTF-8', $arg, Encode::FB_CROAK());
  }
  my %types;
  for my $spec (@specs) {
    my ($key, $type) = $spec =~ m{\A([^:]+):(string|int|number|bool|object|array|null)\z};
    die "Invalid field: $spec\n" unless defined $key && !$types{$key} && $key !~ /^[!@#]/;
    my @parts = split '/', $key, -1;
    die "Invalid field: $spec\n" if grep { !length || /\\|\A(?:__proto__|constructor|prototype)\z/ } @parts;
    $types{$key} = $type;
    push @{$self->{fields}}, [$key, $type, \@parts];
  }
  for my $key (@coerce) {
    die "Invalid coercion key\n" unless ($types{$key} || '') =~ /^(?:int|number|bool)$/;
    $self->{coerce}{$key} = 1;
  }
  $self->{errors} //= 'errors' if defined $reject;
  if (defined(my $key = $self->{errors})) {
    die "Invalid errors field\n" if !length($key) || $key =~ m{[/\\]|\A(?:__proto__|constructor|prototype)\z};
  }
  if (defined $reject) {
    sysopen(my $fh, $reject, O_WRONLY|O_CREAT|O_EXCL, 0600) or die "rejects: $!\n";
    $self->{rejects} = $fh;
  }
  $self->{json} = JSON::PP->new->utf8->allow_nonref;
  $self->{wide} = JSON::PP->new->utf8->allow_nonref->allow_bignum->canonical;
}

sub valid {
  my ($self, $slot, $type, $coerce) = @_;
  my $v = $$slot;
  return $type eq 'null' unless defined $v;
  return $type eq 'object' if ref($v) eq 'HASH';
  return $type eq 'array' if ref($v) eq 'ARRAY';
  return $type eq 'bool' if JSON::PP::is_bool($v);
  my $string = !ref($v) && $self->{json}->encode($v) =~ /^"/;
  return $string if $type eq 'string';
  if ($string) {
    return 0 unless $coerce;
    if ($type eq 'bool') {
      return 0 unless $v eq 'true' || $v eq 'false';
      $$slot = $v eq 'true' ? JSON::PP::true : JSON::PP::false;
      return 1;
    }
    return 0 unless $v =~ /\A-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?\z/;
    return 0 unless POSIX::isfinite(0 + $v);
    if (0 + $v == 0) { $v = 0 }
    elsif (length($v) > 15) { $v = $self->{wide}->decode($v) }
    else { $v = 0 + $v }
  }
  return 0 unless POSIX::isfinite($v) && ($type eq 'number' ||
    ($type eq 'int' && abs($v) <= 9007199254740991 && $v == int($v)));
  $$slot = $v if $string;
  return 1;
}

# The bundled JSON::PP quotes BigFloat zeros when encoding containers.
# Keep ordinary values on the native path and preserve just wide numbers.
sub use_wide_numbers {
  my ($slot, $precise) = @_;
  if (ref($precise) eq 'HASH') {
    for my $key (keys %$precise) { use_wide_numbers(\$$slot->{$key}, $precise->{$key}) }
  } elsif (ref($precise) eq 'ARRAY') {
    for my $i (0 .. $#$precise) { use_wide_numbers(\$$slot->[$i], $precise->[$i]) }
  } elsif (ref($precise) eq 'Math::BigFloat' || ref($precise) eq 'Math::BigInt') {
    $$slot = $precise if 0 + $$slot != 0;
  }
}

sub accept_line {
  my ($self, $line) = @_;
  # Parse before examining numbers. A rewrite must never make malformed
  # input (00 or 0.0.0, for example) into a valid record.
  my $row = $self->{json}->decode($line);
  my $wide = 0;
  while ($line =~ /"(?:[^"\\]++|\\.)*+"|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g) {
    next unless defined $1;
    my $token = $1;
    die "Invalid leading zero\n" if $token =~ /\A-?0[0-9]/;
    die "Number out of range\n" unless POSIX::isfinite(0 + $token);
    $wide = 1 if length($token) > 15 && 0 + $token != 0;
  }
  if ($wide) {
    my $precise = $self->{wide}->decode($line);
    use_wide_numbers(\$row, $precise);
  }
  die "Expected a JSON object\n" unless ref($row) eq 'HASH';
  my $errors = $self->{errors};
  die "Errors field already exists\n" if defined $errors && exists $row->{$errors};
  my @issues;
  FIELD: for my $field (@{$self->{fields}}) {
    my ($key, $type, $parts) = @$field;
    my $slot = \$row;
    for my $part (@$parts) {
      if (ref($$slot) eq 'HASH' && exists $$slot->{$part}) { $slot = \$$slot->{$part} }
      elsif (ref($$slot) eq 'ARRAY' && $part =~ /^#([0-9]+)$/ && exists $$slot->[$1]) { $slot = \$$slot->[$1] }
      else { push @issues, "$key is missing"; next FIELD }
    }
    push @issues, "$key must be $type" unless $self->valid($slot, $type, $self->{coerce}{$key});
  }
  if (@issues && !defined $errors) { die join(', ', @issues) . "\n" }
  $row->{$errors} = \@issues if defined $errors && (@issues || !$self->{rejects});
  if (defined $self->{FILENAME_KEY} && !(@issues && $self->{rejects})) {
    my $record = App::RecordStream::Record->new(%$row);
    my $filename = App::RecordStream::Operation::get_current_filename();
    $filename = Encode::decode('UTF-8', $filename, Encode::FB_CROAK()) unless utf8::is_utf8($filename);
    ${$record->guess_key_from_spec($self->{FILENAME_KEY})} = $filename eq '-' ? 'NONE' : $filename;
    $row = { %$record };
  }
  my $bytes = $self->{wide}->encode($row);
  if (@issues && $self->{rejects}) {
    print {$self->{rejects}} $bytes, "\n" or die "rejects: $!\n";
  } else {
    $self->push_line($bytes);
  }
  return 1;
}

sub stream_done {
  my ($self) = @_;
  if ($self->{rejects}) { close $self->{rejects} or die "rejects: $!\n" }
}

sub usage {
  my $options = $_[0]->options_string([
    ['schema|key|k <key:type,...>', 'Append required key specs and types.'],
    ['coerce <keys>', 'Convert named fields from strings when possible.'],
    ['errors-key <field>', 'Attach a list of violations to each record.'],
    ['rejects <file>', 'Write invalid records to a new JSONL file.'],
  ]);
  return <<USAGE;
Usage: recs-validate --schema <key:type,...> [options] [files...]
   Check string, int, number, bool, array, object and null fields in schema order.
   Stop on the first invalid record unless --errors-key or --rejects is given.

Arguments:
$options

Examples:
   Collect all issues
      recs-validate --schema id:string,qty:int --errors-key issues
   Convert quantities
      recs-validate --schema id:string,qty:int --coerce qty
USAGE
}
1;
