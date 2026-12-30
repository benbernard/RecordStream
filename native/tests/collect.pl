# Rebuild the CLI fixtures from the original Perl test declarations.
# Run native/tests/collect.sh from the repository root.
use strict;
use warnings;
use JSON::PP;
use App::RecordStream::Test::OperationHelper ();
use App::RecordStream::Test::Tester ();
my $file=shift @ARGV;
my $json=JSON::PP->new->ascii->canonical;
open my $output, '>>', $ENV{RECS_FIXTURES} or die $!;
open STDOUT, '>', '/dev/null' or die $!;
# This process only extracts fixture declarations, not a TAP test run.
Test::Builder->new->no_ending(1);
my %ord;
sub capture {
    my ($type, $class, $command, $args, $input, $expected)=@_;
    my $i=1;
    $i++ while (caller($i))[1] !~ /\.t$/;
    my $line=(caller($i))[2];
    my $num=++$ord{$line};
    if(ref($input) eq 'ARRAY') {
        my ($kind,@lines)=@$input;
        if($kind eq 'LINES') { $input=join('',map {"$_\n"} @lines); }
        elsif($kind eq 'FILES') { push @$args,@lines; $input=''; }
        else {die $kind}
    }
    for ($input,$expected) {
        $_ //= '';
        if (!ref && !/\n/ && length($_)<240 && -f $_) {
            open my $in,'<',$_ or die $!;
            local $/;
            $_=<$in>;
        }
    }
    print $output $json->encode({source=>"perl/$file",case=>"$type at line $line ($num)",args=>[$command,@$args],input=>$input,expected=>$expected,records=>($type ne 'test_output'?JSON::PP::true:JSON::PP::false)}),"\n";
}
{
    no warnings 'redefine';
    my $operation=\&App::RecordStream::Test::OperationHelper::do_match;
    my $stdin=\&App::RecordStream::Test::Tester::test_stdin;
    *App::RecordStream::Test::Tester::test_stdin=sub {
        my ($self,$args,$input,$output)=@_;
        capture('test_stdin',$self,$self->{OPERATION},$args,$input,$output);
        # The enclosing tests also inspect exceptions outside the helper.
        if ($self->{OPERATION} eq 'fromcsv' && !$output) {
            local *App::RecordStream::Test::OperationHelper::do_match=$operation;
            return $stdin->(@_);
        }
    };
    *App::RecordStream::Test::OperationHelper::do_match=sub {
        capture('do_match',@_);
        return $operation->(@_) if $_[1] eq 'assert' || $_[1] eq 'fromapache';
    };
    *App::RecordStream::Test::OperationHelper::test_output=sub {capture('test_output',@_)};
}
do "./$file";
die $@ if $@;
