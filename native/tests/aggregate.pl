# Capture the actual combine calls made by the upstream Test::More cases.
# The original squish result must still satisfy the original assertions.
use strict;
use warnings;
use JSON::PP;
use Scalar::Util qw(reftype);
use Test::More ();
use App::RecordStream::Aggregator;
use App::RecordStream::DomainLanguage::Snippet;
use App::RecordStream::DomainLanguage::Library;
my $file=shift;
my $json=JSON::PP->new->canonical->ascii;
open my $output, '>>', $ENV{RECS_AGGREGATES} or die $!;
my %ord;

sub plain {
    my ($v)=@_;
    return $v unless ref $v;
    if (reftype($v) eq 'ARRAY') { return [map {plain($_)} @$v]; }
    if (reftype($v) eq 'HASH') { return {map {$_=>plain($v->{$_})} keys %$v}; }
    die 'unexpected result type '.ref($v);
}

sub observe {
    my ($aggr, $code)=@_;
    my $class=ref $aggr;
    my $proxy="Monitor::$class";
    my $original=$class->can('initial');
    my $combine=$class->can('combine');
    my $squish=$class->can('squish');
    my $input='';
    $proxy.='::Case'.++$ord{'__all'};
    no strict 'refs';
    @{"${proxy}::ISA"}=($class);
    *{"${proxy}::initial"}=sub { $input='';return $original->(@_) };
    *{"${proxy}::combine"}=sub {
        $input.=$json->encode(plain($_[2]))."\n";
        return $combine->(@_);
    };
    *{"${proxy}::squish"}=sub {
        my $result=$squish->(@_);
        my $expected=$json->encode({result=>plain($result)})."\n";
        my $n=++$ord{"squish $code"};
        print $output $json->encode({source=>"perl/$file",case=>"$code ($n)",args=>['collate','-A',"result=$code"],input=>$input,expected=>$expected,records=>JSON::PP::true}),"\n";
        return $result;
    };
    return bless $aggr,$proxy;
}

if($file=~/DomainLanguage/){
    no warnings 'redefine';
    my $new=App::RecordStream::DomainLanguage::Snippet->can('new');
    my $eval=App::RecordStream::DomainLanguage::Snippet->can('evaluate_as');
    *App::RecordStream::DomainLanguage::Snippet::new=sub {
        my $code=$_[1];
        my $s=$new->(@_);
        $s->{CAPTURE_CODE}=$code;
        return $s;
    };
    *App::RecordStream::DomainLanguage::Snippet::evaluate_as=sub {
        return $eval->(@_) unless (caller)[1]=~/DomainLanguage\.t$/;
        my ($type,$code)=($_[1],$_[0]{CAPTURE_CODE});
        my $result=eval { $eval->(@_) };
        if (my $error=$@) {
            # The caller verifies that these really are cast failures. Use
            # the matching public typed slot when replaying them in Rust.
            my @args=$type eq 'AGGREGATOR' ? ('-A',"result=$code")
                : $type eq 'VALUATION' ? ('-K',"result=$code",'-a','count')
                : ('-A',"result=array(type_scalar($code))");
            print $output $json->encode({source=>"perl/$file",case=>"reject $code as $type",
                args=>['collate',@args],input=>"{}\n",cast_failure=>JSON::PP::true}),"\n";
            die $error;
        }
        if($type eq 'VALUATION' && $code eq 'rec'){
            my @values=({foo=>"bar"},{zoom=>[1,2]});
            print $output $json->encode({source=>"perl/$file",case=>"rec evaluates to the current record",
                args=>['collate','-A',"result=array(rec)"],input=>join('',map {$json->encode($_)."\n"} @values),
                expected=>$json->encode({result=>[map {plain($result->evaluate_record($_))} @values]})."\n",records=>JSON::PP::true}),"\n";
        }
        if($type eq 'AGGREGATOR' && $code eq 'firstrec'){
            my $row={foo=>"bar"};
            print $output $json->encode({source=>"perl/$file",case=>"firstrec as AGGREGATOR",
                args=>['collate','-A',"result=firstrec"],input=>$json->encode($row)."\n{}\n",
                expected=>$json->encode({result=>$row})."\n",records=>JSON::PP::true}),"\n";
        }
        return $type eq 'AGGREGATOR' ? observe($result,$code) : $result;
    };
}else{
    my %names=(StandardDeviation=>'stddev',UniqArray=>'uarray',UniqConcatenate=>'uconcat');
    open my $test,'<',$file or die $!;
    my $raw=join('',<$test>);
    my %modules=map {$_=>1} $raw=~/App::RecordStream::Aggregator::(\w+)/g;
    for my $module(sort keys %modules){
        my $class="App::RecordStream::Aggregator::$module";
        eval "require $class" or die $@;
        my $new=$class->can('new');
        my $name=$names{$module}//lc($module);
        no strict 'refs';
        no warnings 'redefine';
        *{"${class}::new"}=sub {
            my ($self,@args)=@_;
            my $code=$name.'('.join(',',map {"'$_'"} @args).')';
            return observe($new->(@_),$code);
        };
    }
}
do "./$file";
die $@ if $@;
