package App::RecordStream::Operation::fromfixed;

use strict;
use warnings;
use base qw(App::RecordStream::Operation);
use App::RecordStream::Record;


sub init {
  my ($this, $args) = @_;
  my @specs;
  $this->parse_options($args, {
    'fields|key|k=s' => sub { push @specs, split /,/, $_[1], -1 },
    'chars' => \$this->{chars},
    'no-trim' => \$this->{no_trim},
  });
  die "fromfixed requires --fields\n" unless @specs;
  my %shape;
  for my $spec (@specs) {
    my ($key, $width, $type) = $spec =~ /\A([^:]+):([0-9]+)(?::(int|string))?\z/;
    die "Invalid fixed field: $spec\n" unless defined $key && $width > 0 && $width <= 2147483647;
    my $path = '';
    my @parts = split '/', $key, -1;
    die "Invalid destination: $key\n" if @parts > 64 || $key =~ /^[#@]/;
    for my $part (@parts) {
      die "Invalid destination: $key\n" if $part eq '' || $part =~ /\\|\A(?:__proto__|constructor|prototype)\z/
        || ($part =~ /^#/ && ($part !~ /^#(0|[1-9][0-9]*)\z/ || $1 > 100000));
      my $kind = $part =~ /^#/ ? 'array' : 'object';
      die "Conflicting destination: $key\n" if ($shape{$path} ||= $kind) ne $kind;
      $path .= "/$part";
    }
    die "Conflicting destination: $key\n" if exists $shape{$path};
    $shape{$path} = 'field';
    push @{$this->{fields}}, [$key, $width, ($type || 'string')];
  }
}

sub decode_field {
  my ($s, $n) = @_;
  # utf8::decode accepts noncharacters. Exclude surrogates and non-Unicode
  # code points which Perl also permits in its internal representation.
  die "fromfixed: invalid UTF-8 on row $n\n"
    unless utf8::decode($s) && $s !~ /[\x{d800}-\x{dfff}]|[^\x00-\x{10ffff}]/;
  return $s;
}

sub accept_line {
  my ($this, $line) = @_;
  my $n = ++$this->{line};
  $line =~ s/\r\z//;
  $line =~ s/^\xef\xbb\xbf// if $n == 1 || $this->{new_file};
  $line = decode_field($line, $n) if $this->{chars};
  my $record = App::RecordStream::Record->new();
  my $offset = 0;
  for my $field (@{$this->{fields}}) {
    my ($key, $width, $type) = @$field;
    die "fromfixed: short row $n at $key\n" if length($line) < $offset + $width;
    my $value = substr($line, $offset, $width);
    $offset += $width;
    $value = decode_field($value, $n) unless $this->{chars};
    unless ($this->{no_trim} && $type eq 'string') {
      $value =~ s/^[ \t]+//;
      $value =~ s/(?<![ \t])[ \t]+\z//;
    }
    if ($type eq 'int') {
      die "fromfixed: invalid integer on row $n at $key\n"
        unless $value =~ /\A[+-]?[0-9]+\z/ && abs($value) <= 9007199254740991;
      $value = 0 + $value;
    } else {
      # The legacy output stream writes bytes directly.
      utf8::encode($value);
    }
    ${$record->guess_key_from_spec($key)} = $value;
  }
  die "fromfixed: long row $n\n" if $offset != length($line);
  $this->push_record($record);
  $this->{new_file} = defined($ARGV) && eof(ARGV);
  return 1;
}

sub add_help_types { $_[0]->use_help_type('keyspecs') }

sub usage {
  my $options = $_[0]->options_string([
    ['fields|key|-k <spec>', 'Append comma-separated name:width[:int|string] fields. May be repeated.'],
    ['chars', 'Count Unicode code points instead of UTF-8 bytes.'],
    ['no-trim', 'Preserve space and tab padding on string fields.'],
  ]);
  return <<USAGE;
Usage: recs-fromfixed --fields <spec> [options] [<files>]
   Read one fixed-width record per line. Require exact widths.
   Preserve leading zeros unless the field type is int.

Arguments:
$options

Examples:
   Read three bytes of ID and four bytes of city
      recs-fromfixed --fields id:3,city:4
   Count characters and convert the quantity to an integer
      recs-fromfixed --chars -k city:2,qty:3:int
USAGE
}

1;
