package App::RecordStream::Clumper::Dedup;
use strict;
use warnings;
use App::RecordStream::Clumper;
use parent 'App::RecordStream::Clumper::Base';
use JSON::PP ();
use Fcntl qw(O_CREAT O_RDWR);

sub requires_input { 1 }
sub short_usage { 'one group for each first occurrence of a key' }
sub long_usage {
  return <<'HELP';
Usage: dedup,<key>[,<previous rows>|memory=<keys>]
   Open a single-record group on first occurrence of a scalar key.
   Use --no-bucket to keep the original row. A number limits history to
   that many preceding input rows. memory=N sets the exact spill limit.
HELP
}
sub argct { [1, 2] }

sub new {
  my ($class, $key, $option) = @_;
  die long_usage() if !length($key) || $key =~ /^[!@]/;
  $option = 'memory=100000' unless defined $option;
  die long_usage() unless $option =~ /\A(memory=)?([0-9]+)\z/ && $2 <= 2147483647;
  return bless {key => $key, exact => !!$1, limit => 0+$2,
                codec => JSON::PP->new->allow_nonref->utf8}, $class;
}

sub clumper_begin {
  my ($self, $bucket) = @_;
  return {bucket => $bucket, seen => {}, queue => []};
}

# Treat a comparison made in a chain as a JSON boolean when the
# interpreter exposes that type. Never infer it from "1" or "".
my $is_bool = eval q{use builtin qw(is_bool); no warnings 'experimental::builtin'; sub { is_bool($_[0]) }};

sub clumper_push_record {
  my ($self, $state, $record, $next) = @_;
  my $spec = $self->{key};
  my $key = '';
  my $value = $record;
  my $present = 1;
  for my $part (@{App::RecordStream::KeySpec->new($spec)->{PARSED_KEYS}}) {
    if (ref($value) eq 'ARRAY' && $part =~ /^#([0-9]+)$/ && exists $value->[$1]) {
      $value = $value->[$1];
    } elsif ((ref($value) eq 'HASH' || UNIVERSAL::isa($value, 'App::RecordStream::Record')) && exists $value->{$part}) {
      $value = $value->{$part};
    } else {
      $present = 0;
      last;
    }
  }
  if ($present) {
    die "dedup requires a scalar key\n" if ref($value) eq 'ARRAY' || ref($value) eq 'HASH';
    $value = $value ? JSON::PP::true : JSON::PP::false if $is_bool && $is_bool->($value);
    $key = $self->{codec}->encode($value);
    # JSON::PP rounds doubles when writing. Preserve all bits for identity
    # and canonicalize integral floats, integers and signed zero together.
    if ($key =~ /^[-0-9]/) {
      # Keep exact native integer digits above the binary64 safe range.
      $key = '#' . ($key =~ /\A-?[0-9]+\z/ && abs($value) > 9007199254740991
                    ? $key : sprintf('%.17g', $value == 0 ? 0 : $value));
    }
  }
  my $seen = $state->{seen};
  my $fresh = !exists $seen->{$key};
  if ($self->{exact}) {
    return unless $fresh;
    if (!$state->{dir} && !$state->{spilled} && keys(%$seen) >= $self->{limit}) {
      require File::Temp;
      require DB_File;
      $state->{dir} = File::Temp->newdir();
      my %disk;
      tie %disk, 'DB_File', "$state->{dir}/seen", O_RDWR|O_CREAT, 0600
        or die "Cannot create dedup database: $!\n";
      # Berkeley DB keeps the open file alive. Removing its directory
      # entry now also handles a downstream reader closing the pipe.
      if ($^O ne 'MSWin32' && unlink "$state->{dir}/seen") {
        delete $state->{dir};
        $state->{spilled} = 1;
      }
      @disk{keys %$seen} = values %$seen;
      $seen = $state->{seen} = \%disk;
    }
    $seen->{$key} = 1;
  } else {
    ++$seen->{$key};
    push @{$state->{queue}}, $key;
    if (@{$state->{queue}} > $self->{limit}) {
      my $old = shift @{$state->{queue}};
      delete $seen->{$old} unless --$seen->{$old};
    }
    return unless $fresh;
  }
  my $cookie = $next->clumper_callback_begin($state->{bucket});
  $next->clumper_callback_push_record($cookie, $record);
  $next->clumper_callback_end($cookie);
}

sub clumper_end {
  my ($self, $state) = @_;
  delete $state->{seen};
  delete $state->{dir};
}

App::RecordStream::Clumper->register_implementation('dedup', __PACKAGE__);
1;
