package App::RecordStream::Operation::tojsonl;

use strict;
use warnings;
use base qw(App::RecordStream::Operation);
use Digest::SHA;
use POSIX ();
use JSON::PP ();
use IO::Compress::Gzip ();
use File::Path qw(make_path);
use File::Temp qw(tempfile);
use Fcntl qw(O_WRONLY O_CREAT O_EXCL);

sub does_record_output { 0 }

sub init {
  my ($self, $args) = @_;
  $self->{rows} = 100000;
  $self->parse_options($args, {
    'rows=s' => \$self->{rows}, 'batch-id=s' => \$self->{id}, 'gzip' => \$self->{gzip},
  });
  die "Expected a directory and valid options\n" unless @$args == 1 && length $args->[0] && $args->[0] !~ /^-/
    && $self->{rows} =~ /\A[0-9]+\z/ && $self->{rows} > 0 && $self->{rows} <= 2147483647
    && (!defined($self->{id}) || $self->{id} =~ /\A[0-9A-Za-z._-]{1,128}\z/);
  my $dir = shift @$args;
  $dir =~ s{(?:/\.?)+\z}{};
  $dir = '/' unless length $dir;
  $self->{dir} = $dir;
  make_path($dir);
  die "Expected a real directory\n" if -l $dir || !-d $dir;
  sysopen(my $lock, "$dir/.recs-lock", O_CREAT|O_EXCL|O_WRONLY) or die "Cannot acquire batch lock: $!\n";
  $self->{locked} = 1;
  $self->{json} = JSON::PP->new->utf8->max_depth(127);
  $self->{sha} = Digest::SHA->new(256);
  $self->{manifest} = {version => 1, batches => []};
  $self->{shards} = [];
  $self->{count} = $self->{index} = 0;
  my $file = "$dir/manifest.json";
  die "Invalid manifest\n" if -l $file;
  if (-e $file) {
    die "Invalid manifest\n" unless -f $file;
    open(my $fh, '<:raw', $file) or die "$file: $!\n";
    local $/;
    my $m = $self->{manifest} = $self->{json}->decode(<$fh>);
    die "Invalid manifest\n" unless $m->{version} == 1 && ref $m->{batches} eq 'ARRAY';
    my %seen;
    for my $batch (@{$m->{batches}}) {
      die "Invalid manifest\n" unless exists $batch->{id} && ref $batch->{shards} eq 'ARRAY'
        && $batch->{sha256} =~ /\A[0-9a-f]{64}\z/;
      if (defined $batch->{id}) {
        die "Invalid batch ID\n" if $batch->{id} !~ /\A[0-9A-Za-z._-]{1,128}\z/ || $seen{$batch->{id}}++;
        $self->{old} = $batch->{sha256} if defined $self->{id} && $self->{id} eq $batch->{id};
      }
      for my $s (@{$batch->{shards}}) {
        my $name = sprintf('%04d.jsonl', ++$self->{index});
        die "Invalid shard\n" unless ($s->{name} eq $name || $s->{name} eq "$name.gz")
          && $s->{rows} > 0 && -f "$dir/$s->{name}" && !-l "$dir/$s->{name}";
      }
    }
  }
}

sub close_shard {
  my ($self) = @_;
  if (my $zip = delete $self->{zip}) { $zip->close or die "gzip close failed\n" }
  if (my $fh = delete $self->{fh}) { close $fh or die "close: $!\n" }
}

sub accept_line {
  my ($self, $line) = @_;
  $line =~ s/\r\z//;
  die "Invalid JSON whitespace\n" if $line =~ /[\x00-\x08\x0b\x0c\x0e-\x1f]/;
  die "Expected a JSON object\n" unless ref($self->{json}->decode($line)) eq 'HASH';
  while ($line =~ /"(?:[^"\\]|\\.)*"|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g) {
    die "JSON number out of range\n" if defined($1) && !POSIX::isfinite(0 + $1);
  }
  $line .= "\n";
  $self->{sha}->add($line);
  return 1 if defined $self->{old};
  if ($self->{count}++ % $self->{rows} == 0) {
    $self->close_shard();
    my $name = sprintf('%04d.jsonl', ++$self->{index}) . ($self->{gzip} ? '.gz' : '');
    sysopen(my $fh, "$self->{dir}/$name", O_CREAT|O_EXCL|O_WRONLY, 0600) or die "$name: $!\n";
    push @{$self->{shards}}, {name => $name, rows => 0};
    $self->{fh} = $fh;
    binmode $fh;
    if ($self->{gzip}) {
      $self->{zip} = IO::Compress::Gzip->new($fh, AutoClose => 0) or die "gzip open failed\n";
    }
  }
  my $out = $self->{zip} || $self->{fh};
  print {$out} $line or die "write failed: $!\n";
  $self->{shards}[-1]{rows}++;
  return 1;
}

sub stream_done {
  my ($self) = @_;
  $self->close_shard();
  my $hash = $self->{sha}->hexdigest;
  if (defined $self->{old}) {
    die "Batch ID reused with different data\n" if $self->{old} ne $hash;
  } elsif ($self->{count} || defined $self->{id}) {
    push @{$self->{manifest}{batches}}, {id => $self->{id}, sha256 => $hash, shards => $self->{shards}};
    my ($fh, $tmp) = tempfile(DIR => $self->{dir});
    $self->{tmp} = $tmp;
    print {$fh} $self->{json}->encode($self->{manifest}), "\n" or die "$!\n";
    close $fh or die "$!\n";
    rename $tmp, "$self->{dir}/manifest.json" or die "$!\n";
    delete $self->{tmp};
    $self->{committed} = 1;
  }
  $self->cleanup();
}

sub cleanup {
  my ($self) = @_;
  return unless delete $self->{locked};
  unlink $self->{tmp} if $self->{tmp};
  unless ($self->{committed}) {
    unlink "$self->{dir}/$_->{name}" for @{$self->{shards} || []};
  }
  unlink "$self->{dir}/.recs-lock";
}

sub DESTROY { $_[0]->cleanup() }

sub usage {
  my $options = $_[0]->options_string([
    ['rows <N>', 'Rotate after N records (default 100000).'],
    ['gzip', 'Write gzip-compressed .jsonl.gz files.'],
    ['batch-id <ID>', 'Commit a named batch at most once. Reject changed data.'],
  ]);
  return <<USAGE;
Usage: recs-tojsonl [options] DIRECTORY
   Write JSONL shards and commit the batch by replacing manifest.json.

Arguments:
$options

Examples:
   Rotate every two rows
      recs-tojsonl --rows 2 events/
   Commit a compressed batch once
      recs-tojsonl --batch-id day7 --gzip events/
USAGE
}

1;
