package App::RecordStream::Operation::fromarchive;
use strict;
use warnings;
use base qw(App::RecordStream::Operation);
use App::RecordStream::Record;
use Encode ();
use JSON::PP ();

sub text {
  my ($bytes) = @_;
  return utf8::is_utf8($bytes) ? $bytes : Encode::decode('UTF-8', $bytes, Encode::FB_CROAK());
}

sub init {
  my ($self, $args) = @_;
  my ($match, $format, $header, $limit) = ('*', 'jsonl', 0, 67108864);
  $self->parse_options($args, {
    'match=s' => \$match, 'format=s' => \$format, 'header' => \$header,
    'name-key=s' => \$self->{name}, 'row-key=s' => \$self->{row},
    'max-bytes=s' => \$limit,
  });
  die "Expected one archive and jsonl or csv with --header\n" unless @$args == 1
    && (($format eq 'jsonl' && !$header) || ($format eq 'csv' && $header));
  die "Invalid byte limit\n" unless $limit =~ /\A[0-9]+\z/ && $limit > 0 && $limit <= 2147483647;
  my %keys;
  for my $key ($self->{name}, $self->{row}, $self->{FILENAME_KEY}) {
    next unless defined $key;
    $key = text($key);
    die "Invalid metadata field\n" if !length($key) || $keys{$key}++ || $key =~ m{[/\\]|\A[!@#]|\A(?:__proto__|constructor|prototype)\z};
  }
  my $pattern = join '', map { $_ eq '*' ? '.*' : $_ eq '?' ? '.' : quotemeta } split //, text($match);
  $self->{match} = qr/\A$pattern\z/s;
  $self->{left} = $limit;
  $self->{file} = shift @$args;
  if ($header) {
    require Text::CSV;
    $self->{csv} = Text::CSV->new({binary => 1});
  }
}

sub wants_input { 0 }
# Stream::Base converts lines and records into each other. This source
# cannot consume either, including when a caller supplies a record directly.
sub accept_record { die "fromarchive must start the chain\n" }

sub member {
  my ($self, $name, $bytes) = @_;
  $self->{left} -= length $bytes;
  die "Archive byte limit exceeded\n" if $self->{left} < 0;
  return if $name !~ $self->{match};
  die "Nested archive\n" if $bytes =~ /\APK(?:\003\004|\005\006)/ || length($bytes) >= 262 && substr($bytes, 257, 5) eq 'ustar';
  my $n = 0;
  my $header;
  open my $input, '<:raw', \$bytes or die "Member: $!\n";
  while (defined(my $line = <$input>)) {
    die "Bare CR at end of CSV\n" if $self->{csv} && $line =~ /\r\z/;
    $line =~ s/\r?\n\z//;
    my $row;
    if (my $csv = $self->{csv}) {
      # After stripping one CRLF, do not let a lenient CSV backend
      # interpret another trailing CR as unquoted field data.
      die "Bare CR at end of CSV\n" if $line =~ /\r\z/;
      $csv->parse(text($line)) or die "Invalid CSV row\n";
      my @fields = $csv->fields;
      if (!$header) {
        my %seen;
        die "Invalid CSV header\n" if !@fields || grep { !length || $seen{$_}++ } @fields;
        $header = \@fields;
        next;
      }
      die "Wrong CSV width\n" if @fields != @$header;
      @{$row}{@$header} = map { "$_" } @fields;
    } else {
      $row = JSON::PP::decode_json($line);
      die "Expected an object\n" unless ref($row) eq 'HASH';
    }
    ++$n;
    for my $pair ([$self->{name}, $name], [$self->{row}, $n], [$self->{FILENAME_KEY}, text($self->{file})]) {
      my ($key, $value) = @$pair;
      next unless defined $key;
      die "Metadata field already exists\n" if exists $row->{$key};
      $row->{$key} = $value;
    }
    $self->push_line(JSON::PP->new->utf8->canonical->encode($row));
  }
  die "Missing CSV header\n" if $self->{csv} && !$header;
}

sub exact {
  my ($fh, $n) = @_;
  my $bytes = '';
  while (length($bytes) < $n) {
    read($fh, $bytes, $n-length($bytes), length($bytes)) or die "Truncated archive\n";
  }
  return $bytes;
}

sub tar {
  my ($self, $fh) = @_;
  while (1) {
    my $h = exact($fh, 512);
    if ($h eq "\0" x 512) {
      die "Bad tar ending\n" unless exact($fh, 512) eq $h;
      return;
    }
    my ($name, $size, $sum, $kind, $prefix) = unpack('Z100 x24 Z12 x12 Z8 a1 x188 Z155', $h);
    substr($h, 148, 8) = ' ' x 8;
    die "Invalid tar header\n" unless $sum =~ /\A *[0-7]+ *\z/ && oct($sum) == unpack('%32C*', $h)
      && $size =~ /\A *[0-7]+ *\z/;
    $size = oct($size);
    next if $kind eq '5' && $size == 0;
    die "Unsupported tar member\n" unless $kind eq '0' || $kind eq "\0";
    die "Archive byte limit exceeded\n" if $size > $self->{left};
    $self->member(text(length($prefix) ? "$prefix/$name" : $name), exact($fh, $size));
    exact($fh, (512 - ($size % 512)) % 512);
  }
}

# Unzip exposes local headers. Check the central directory as well for
# Unix file types, unsupported compression and multi-volume archives.
sub zip_directory {
  my ($fh) = @_;
  my $size = -s $fh;
  my $length = $size < 65557 ? $size : 65557;
  seek($fh, -$length, 2) or die "Bad ZIP offset\n";
  my $tail = exact($fh, $length);
  my $end = rindex($tail, "PK\005\006");
  die "Missing ZIP directory\n" if $end < 0 || $end + 22 > $length;
  my ($disk, $here, $count, $bytes, $pos, $comment) = unpack('VvvVVv', substr($tail, $end + 4));
  die "Invalid or multi-volume ZIP\n" if $disk || $count == 65535 || $bytes == 0xffffffff || $pos == 0xffffffff || $here != $count || $end+22+$comment != $length
    || $pos + $bytes != $size - $length + $end;
  seek($fh, $pos, 0) or die "Bad ZIP directory offset\n";
  my @names;
  for (1..$count) {
    my $header = exact($fh, 46);
    my ($magic, $flags, $method, $n, $extra, $comment, $mode) = unpack('V x4 vv x16 vvv x4 V', $header);
    die "Unsupported ZIP64 member\n" if grep { $_ == 0xffffffff } unpack('x20 VV x14 V', $header);
    my $kind = $mode >> 28;
    die "Unsupported ZIP member\n" if $magic != 0x02014b50 || ($flags & 1)
      || ($method != 0 && $method != 8) || ($kind && $kind != 4 && $kind != 8);
    push @names, text(exact($fh, $n));
    seek($fh, $extra+$comment, 1) or die "Invalid ZIP directory\n";
  }
  die "Inconsistent ZIP member count\n" unless tell($fh) == $pos + $bytes;
  seek($fh, 0, 0) or die "Bad ZIP offset\n";
  return \@names;
}

sub stream_done {
  my ($self) = @_;
  my $file = $self->{file};
  die "Expected regular archive file\n" unless -f $file;
  open my $fh, '<:raw', $file or die "Archive: $!\n";
  my $magic = exact($fh, 4);
  seek($fh, 0, 0) or die "Archive: $!\n";
  return $self->tar($fh) unless $magic =~ /^PK/;
  my $names = zip_directory($fh);
  return unless @$names;
  require IO::Uncompress::Unzip;
  my $zip = IO::Uncompress::Unzip->new($fh, Transparent => 0, Strict => 1) or die "Invalid ZIP archive\n";
  while (1) {
    my $name = text($zip->getHeaderInfo->{Name});
    die "Mismatched ZIP directory\n" unless @$names && $name eq shift @$names;
    my $bytes = '';
    while (1) {
      my $n = $zip->read(my $chunk, 65536);
      die "ZIP read error\n" if !defined($n) || $n < 0;
      last unless $n;
      die "Archive byte limit exceeded\n" if length($bytes) + $n > $self->{left};
      $bytes .= $chunk;
    }
    if ($name =~ m{/$}) { die "Nonempty directory\n" if length $bytes }
    else { $self->member($name, $bytes) }
    my $status = $zip->nextStream;
    die "Invalid ZIP member\n" if $status < 0;
    last unless $status;
  }
  die "Missing ZIP member\n" if @$names;
  $zip->close or die "ZIP close error\n";
}

sub usage {
  my $options = $_[0]->options_string([
    ['match <pattern>', 'Select paths with * and ? wildcards.'],
    ['format <format>', 'Read jsonl (default) or csv.'],
    ['header', 'Use the first line of each CSV member as field names.'],
    ['name-key <field>', 'Attach the member path.'],
    ['row-key <field>', 'Attach the one-based data row within the member.'],
    ['max-bytes <N>', 'Limit total decompressed bytes (default 67108864).'],
  ]);
  return <<USAGE;
Usage: recs-fromarchive [options] ARCHIVE
   Read UTF-8 records from ZIP or tar members without extracting files.
   Use --header with --format csv. Do not recurse into nested archives.

Arguments:
$options

Examples:
   Read JSONL files
      recs-fromarchive --match '*.jsonl' --name-key file logs.tar
   Read CSV files
      recs-fromarchive --format csv --header --name-key file daily.zip
USAGE
}
1;
