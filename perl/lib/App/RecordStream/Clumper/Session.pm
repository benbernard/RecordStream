package App::RecordStream::Clumper::Session;
use strict;
use warnings;
use App::RecordStream::Clumper;
use parent 'App::RecordStream::Clumper::Base';
use App::RecordStream::Record;
use JSON::PP ();
use POSIX ();

sub requires_input { 1 }
sub short_usage { 'group adjacent events by an inactivity gap' }
sub long_usage {
  return <<'HELP';
Usage: session,<time>,<gap>[,<field>]
   Number sessions from one within each parent group. Start a new
   session only when the gap between adjacent timestamps exceeds gap.
   Time is a concrete numeric key spec. The default field is session.
HELP
}
sub argct { [2, 3] }

sub new {
  my ($class, $key, $gap, $name) = @_;
  $name //= 'session';
  die long_usage() unless length($key) && $key !~ /^[!@]/
    && $gap =~ /\A(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?\z/ && POSIX::isfinite(0+$gap)
    && length($name) && $name !~ /^[!@#]/ && $name !~ m{[/\\]|\A(?:__proto__|constructor|prototype)\z};
  return bless {key => $key, gap => 0+$gap, field => $name, json => JSON::PP->new->allow_nonref}, $class;
}

sub clumper_begin { return {keys => $_[1], number => 0} }

sub clumper_push_record {
  my ($self, $state, $record, $next) = @_;
  my $field = $self->{field};
  die "Session field already exists\n" if exists $record->{$field} || exists $state->{keys}{$field};
  my $ref = $record->guess_key_from_spec($self->{key}, 1);
  my $t = $ref ? $$ref : undef;
  die "Expected a numeric timestamp\n" if !defined($t) || ref($t)
    || $self->{json}->encode($t) =~ /^"/ || !POSIX::isfinite($t);
  die "Decreasing timestamp\n" if $state->{number} && $t < $state->{last};
  if (!$state->{number} || $t - $state->{last} > $self->{gap}) {
    $next->clumper_callback_end($state->{child}) if $state->{number};
    ++$state->{number};
    $state->{child} = $next->clumper_callback_begin({%{$state->{keys}}, $field => $state->{number}});
  }
  $state->{last} = $t;
  my $event = App::RecordStream::Record->new({%$record, $field => $state->{number}});
  $next->clumper_callback_push_record($state->{child}, $event);
}

sub clumper_end {
  my ($self, $state, $next) = @_;
  $next->clumper_callback_end($state->{child}) if $state->{number};
}

App::RecordStream::Clumper->register_implementation('session', __PACKAGE__);
1;
