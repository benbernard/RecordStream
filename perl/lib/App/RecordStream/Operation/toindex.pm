package App::RecordStream::Operation::toindex;
use strict;
use warnings;
use base qw(App::RecordStream::Operation);
use App::RecordStream::KeySpec;
use Encode ();
use Cwd ();
use File::Basename ();
use File::Temp ();
use File::Spec ();
use JSON::PP ();
use POSIX ();

sub does_record_output { 0 }

sub init {
  my ($self, $args) = @_;
  my ($key, $update);
  $self->parse_options($args, {
    'key|k=s' => \$key, 'upsert' => \$update,
  });
  die "Expected -k KEY INDEX\n" unless @$args == 1 && length($args->[0]) && length($key)
    && $key !~ m{^[!@#]|\\|^/|/$|//};
  $key = Encode::decode('UTF-8', $key, Encode::FB_CROAK()) unless utf8::is_utf8($key);
  $self->{parts} = App::RecordStream::KeySpec->new($key)->{PARSED_KEYS};
  $self->{json} = JSON::PP->new->utf8->allow_nonref->max_depth(127)->allow_bignum;
  die "Expected an index filename\n" if $args->[0] =~ m{/\z} || ($^O eq 'MSWin32' && $args->[0] =~ /\\\z/);
  my $path = $self->{path} = File::Spec->rel2abs(shift @$args);
  my $dir = Cwd::abs_path(File::Basename::dirname($path));
  die "Unsupported database path\n" if !defined($dir) || $dir =~ /;/ || $path =~ /[;\x00]/;
  require DBI;
  if ($update) {
    my @st = lstat($path);
    die "Expected an existing regular index\n" if !@st || !-f _ || $st[3] != 1;
  } else {
    die "Index already exists\n" if -e $path || -l $path;
    my $temp = $self->{temp} = File::Temp->new(DIR => File::Basename::dirname($path), UNLINK => 1);
    $path = $temp->filename;
    close $temp or die "Index: $!\n";
  }
  # Pass a filesystem path, never a second DBI connection attribute.
  die "Unsupported database path\n" if $path =~ /[;\x00]/ || $path =~ /\A(?:file:|:memory:)/;
  my $db = $self->{db} = DBI->connect('dbi:SQLite:dbname='.$path, '', '', {
    RaiseError => 1, PrintError => 0, sqlite_unicode => 1, sqlite_open_flags => 2,
  });
  $db->do('PRAGMA trusted_schema=OFF');
  $db->begin_work;
  if ($update) {
    my $rows = $db->selectall_arrayref('SELECT version,key_spec FROM recs_index');
    die "Incompatible index\n" unless @$rows == 1 && $rows->[0][0] eq '1'  && $rows->[0][1] eq $key;
  } else {
    $db->do('CREATE TABLE recs_index(version INTEGER NOT NULL,key_spec TEXT NOT NULL)');
    $db->do('INSERT INTO recs_index VALUES(1,?)', undef, $key);
    $db->do('CREATE TABLE records(kind TEXT NOT NULL,key TEXT NOT NULL,record TEXT NOT NULL,PRIMARY KEY(kind,key)) WITHOUT ROWID');
  }
  my $sql = 'INSERT INTO records(kind,key,record) VALUES(?,?,?)';
  $sql .= ' ON CONFLICT(kind,key) DO UPDATE SET record=excluded.record' if $update;
  $self->{insert} = $db->prepare($sql);
}

sub accept_line {
  my ($self, $line) = @_;
  while ($line =~ /"(?:[^"\\]|\\.)*"|(-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?)/g) {
    die "JSON number out of range\n" if defined($1) && !POSIX::isfinite(0 + $1);
  }
  my $key = $self->{json}->decode($line);
  die "Expected a JSON object\n" unless ref($key) eq 'HASH';
  for my $part (@{$self->{parts}}) {
    if (ref($key) eq 'HASH') { $key = $key->{$part} }
    elsif (ref($key) eq 'ARRAY' && $part =~ /^#([0-9]+)$/) { $key = $key->[$1] }
    else { die "Missing index key\n" }
  }
  if (ref($key) eq 'Math::BigFloat' || ref($key) eq 'Math::BigInt') {
    die "Unsafe numeric index key\n" unless $key->is_int && abs($key) <= 9007199254740991;
    $key = $key->numify;
  }
  die "Expected a string or integer index key\n" if !defined($key) || ref($key);
  my $kind = $self->{json}->encode($key) =~ /^"/ ? 'string' : 'integer';
  if ($kind eq 'integer') {
    die "Unsafe numeric index key\n" unless POSIX::isfinite($key) && abs($key) <= 9007199254740991 && $key == int($key);
    $key = sprintf('%.0f', 0 + $key);
  }
  die "Invalid index key\n" if !length($key) || $key =~ /\x00/;
  $line =~ s/\r?\n?\z//;
  $self->{insert}->execute($kind, "$key", Encode::decode('UTF-8', $line, Encode::FB_CROAK()));
  return 1;
}

sub stream_done {
  my ($self) = @_;
  $self->{insert}->finish;
  $self->{db}->commit;
  $self->{db}->disconnect;
  if ($self->{temp}) {
    link($self->{temp}->filename, $self->{path}) or die "Publish index: $!\n";
    delete $self->{temp};
  }
}

sub usage {
  my $options = $_[0]->options_string([
    ['key|k <key>', 'Index by one concrete key spec.'],
    ['upsert', 'Update an existing recs index. Last input row wins.'],
  ]);
  return <<USAGE;
Usage: recs-toindex -k <key> [--upsert] INDEX
   Store full JSON records by a unique string or safe integer key in SQLite.
   Commit once at EOF. By default require a new index and unique input keys.

Arguments:
$options

Examples:
   Build an index
      recs-toindex -k sku catalog.idx
   Replace matching rows
      recs-toindex -k sku --upsert catalog.idx
USAGE
}
1;
