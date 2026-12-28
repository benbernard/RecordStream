package App::RecordStream::Deaggregator::Unpivot;

use strict;
use warnings;
use App::RecordStream::Deaggregator;

sub argct { return undef }

sub new
{
  my ($class, @fields) = @_;
  my $skip = @fields && $fields[0] eq '--skip-missing';
  shift @fields if $skip;
  my %seen;
  die long_usage() if !@fields || grep { !length || $seen{$_}++ } @fields;
  return bless {fields => \@fields, skip => $skip}, $class;
}

sub omit_fields { return ('key', 'value', @{$_[0]->{fields}}) }

sub deaggregate
{
  my ($this, $record) = @_;
  my @rows;
  for my $name (@{$this->{fields}})
  {
    if (exists $record->{$name})
    {
      push @rows, {key => $name, value => $record->{$name}};
    }
    elsif (!$this->{skip})
    {
      push @rows, {key => $name};
    }
  }
  return \@rows;
}

sub short_usage { return 'expand selected top-level columns in order' }

sub long_usage
{
  return <<'HELP';
Usage: unpivot,[--skip-missing,]<field>[,<field>...]
   Emit key/value rows in field order, removing all selected columns.
   Use literal top-level names. Missing fields omit value unless skipped.
HELP
}

App::RecordStream::Deaggregator->register_implementation('unpivot', __PACKAGE__);

1;
