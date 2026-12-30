package App::RecordStream::Operation::tofiles;

use strict;
use warnings;
use base qw(App::RecordStream::Operation);
use App::RecordStream::KeySpec;
use File::Path qw(make_path);
use File::Temp;
use Fcntl qw(O_WRONLY O_APPEND O_CREAT O_NOFOLLOW);
use JSON::PP ();
use POSIX ();

sub does_record_output { 0 }

sub init {
  my ($self, $args) = @_;
  my $key;
  $self->{limit} = 32;
  $self->parse_options($args, {
    'by|key|k=s' => \$key, 'max-open=s' => \$self->{limit}, 'replace-document' => \$self->{replace},
  });
  die "Expected --by KEY and a directory\n" unless @$args == 1 && length($args->[0])
    && length($key) && $key !~ /^[!@]/ && $self->{limit} =~ /\A[0-9]+\z/
    && $self->{limit} > 0 && $self->{limit} <= 65536;
  $self->{parts} = App::RecordStream::KeySpec->new($key)->{PARSED_KEYS};
  $self->{json} = JSON::PP->new->allow_nonref->utf8;
  my $dir = shift @$args;
  $dir =~ s{(?:/\.?)+\z}{};
  $dir = '/' unless length $dir;
  make_path($dir);
  die "Expected a real directory\n" if -l $dir || !-d $dir;
  $self->{dir} = $dir;
  $self->{open} = {};
  $self->{order} = [];
}

sub accept_line {
  my ($self, $line) = @_;
  # Reject non-finite numbers before touching any destination. JSON::PP
  # would otherwise serialize an overflow as the invalid token Inf.
  while ($line =~ /"(?:[^"\\]|\\.)*"|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g) {
    die "Number out of range\n" if defined($1) && !POSIX::isfinite(0 + $1);
  }
  my $row = $self->{json}->decode($line);
  die "Expected a JSON object\n" unless ref($row) eq 'HASH';
  my $key = $row;
  # JSON::PP returns oversized integers as strings by default. Reparse
  # only potential long integers to inspect the original key type.
  if ($line =~ /[0-9]{16}/) {
    $key = JSON::PP->new->utf8->allow_bignum->decode($line);
  }
  for my $part (@{$self->{parts}}) {
    if (ref($key) eq 'HASH') { $key = $key->{$part} }
    elsif (ref($key) eq 'ARRAY' && $part =~ /^#([0-9]+)$/) { $key = $key->[$1] }
    else { die "Missing file key\n" }
  }
  if (ref($key) eq 'Math::BigFloat' || ref($key) eq 'Math::BigInt') {
    die "Expected a safe integer\n" unless $key->is_int && abs($key) <= 9007199254740991;
    $key = $key->numify;
  }
  die "Invalid file key\n" if !defined($key) || ref($key);
  my $identity = $self->{json}->encode($key);
  if ($identity !~ /^"/) {
    die "Expected a safe integer\n" if abs($key) > 9007199254740991 || int($key) != $key;
    $key = int($key);
  }
  die "Unsafe file key\n" unless $key =~ /\A[A-Za-z0-9][A-Za-z0-9_-]{0,119}\z/
    && $key !~ /\A(?:CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])\z/i;
  my $prior = $self->{names}{lc $key} //= $identity;
  die "Filename collision\n" if $prior ne $identity;
  my $path = "$self->{dir}/$key." . ($self->{replace} ? 'json' : 'jsonl');
  my @stat = lstat $path;
  die "Unsafe destination\n" if @stat && (!-f _ || $stat[3] != 1);
  my $bytes = $self->{json}->encode($row) . "\n";
  if ($self->{replace}) {
    my $file = File::Temp->new(DIR => $self->{dir});
    print {$file} $bytes or die "write: $!\n";
    close $file or die "close: $!\n";
    rename $file->filename, $path or die "rename: $!\n";
  } else {
    my $open = $self->{open};
    my $order = $self->{order};
    if ($open->{$path}) {
      @$order = grep { $_ ne $path } @$order;
    } else {
      if (@$order >= $self->{limit}) {
        my $old = shift @$order;
        close(delete $open->{$old}) or die "close: $!\n";
      }
      sysopen(my $fh, $path, O_WRONLY|O_APPEND|O_CREAT|O_NOFOLLOW, 0600) or die "open: $!\n";
      $open->{$path} = $fh;
    }
    push @$order, $path;
    print {$open->{$path}} $bytes or die "write: $!\n";
  }
  return 1;
}

sub stream_done {
  my ($self) = @_;
  for my $fh (values %{$self->{open}}) { close $fh or die "close: $!\n" }
}

sub usage {
  my $options = $_[0]->options_string([
    ['by|key|k <key>', 'Read a safe filename stem from this key spec.'],
    ['max-open <N>', 'Keep at most N append handles open (default 32).'],
    ['replace-document', 'Atomically replace one JSON document per row.'],
  ]);
  return <<USAGE;
Usage: recs-tofiles --by <key> [options] DIRECTORY
   Append records by key to local JSONL files or replace JSON documents.

Arguments:
$options

Examples:
   Append per-site logs
      recs-tofiles --by site logs/
   Replace product documents
      recs-tofiles --by sku --replace-document products/
USAGE
}
1;
