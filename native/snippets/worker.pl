# Loaded in the same interpreter as RecsSDK.pm, without the recs CLI.
package main;
use JSON::PP;
use Scalar::Util qw(reftype);
use utf8;
no strict;
no warnings;
binmode STDIN, ':raw';
binmode STDOUT, ':raw';
$|=1;
my $codec=JSON::PP->new->utf8->canonical->allow_blessed->convert_blessed;
open my $rpc,'>&',\*STDOUT or die $!;
$rpc->autoflush(1);
open my $rpc_input,'<&',\*STDIN or die $!;
sub record_method {
    my ($method,$row,$spec,$other)=@_;
    print $rpc $codec->encode({record_method=>$method,row=>$row,spec=>$spec,other=>$other}),"\n";
    my $reply=$codec->decode(scalar <$rpc_input>);
    die $reply->{error} if defined $reply->{error};
    return $reply->{result};
}
my $init=$codec->decode(scalar <STDIN>);
my $mode=$init->{mode};
init_operations($init->{operations}) if $init->{operations};
my $sdk=$init->{sdk};
my (@inputs,@outputs,$suppress,$paths);
sub push_input {push @inputs,@_;return}
sub push_output {$suppress=1;push @outputs,@_;return}
sub push_record {push_output(@_)}
sub slot {
    my ($node,$index)=@_;
    my $ref=\$node;
    for my $part (@{$paths->[$index]}) {
        if(ref($part)) { $ref=\($$ref->[$part->[0]]) }
        else { $ref=\($$ref->{$part}) }
    }
    return $ref;
}
sub compile_snippet {
    my ($code,$suffix,$scope)=@_;
    my $src='sub { my ($r,$filename,$B,$A,$line,$i)=@_; my $d=$r; '.
            ($mode eq "aggregate" ? 'local ($a,$b)=@_[6,7];' : "").
            $init->{imports}."\n".$code."\n;".$suffix."\n}";
    if($scope){
        my $pkg="main::RecsGroup$scope";
        for my $method (qw(slot push_input push_output push_record)){
            *{"${pkg}::$method"}=\&{"main::$method"};
        }
        $src="package $pkg; $src";
    }
    my $fn=eval $src;
    if ($@) {
        die $@ unless $sdk;
        print $codec->encode({error=>"Compilation error: $@"}),"\n";
        exit 0;
    }
    return $fn;
}
my $suffix=$mode eq 'join'?'$d':($mode eq 'xform'||$mode eq 'annotate'||($sdk && $mode eq 'eval'))?'$r':'';
my %fn=map {$_=>compile_snippet($init->{$_},$_ eq 'code'?$suffix:'')} qw(pre code post);
my %scopes=(0=>\%fn);
print "{}\n";
while(defined(my $msg=<STDIN>)){
    my $q=$codec->decode($msg);
    if($mode eq 'script' && exists $q->{script}){
        my ($printed,$error)=('','');
        {
            local *STDOUT;
            open STDOUT,'>',\$printed or die $!;
            binmode STDOUT,':utf8';
            local *STDIN;
            tie *STDIN,'RecsInput';
            local @ARGV=@{$q->{argv}};
            my $result=do $q->{script};
            if(!defined $result){$error=$@||($!?"Couldn't read file $q->{script}: $!\n":"")}
        }
        utf8::decode($printed);
        print $codec->encode({printed=>$printed,error=>$error}),"\n";
        next;
    }
    if(exists $q->{initialize} && $mode eq 'aggregate'){
        eval $q->{initialize};
        die $@ if $@;
        print "{}\n";
        next;
    }
    if(my $id=$q->{release}){
        delete $scopes{$id};
        delete $main::{"RecsGroup${id}::"};
        print "{}\n";
        next;
    }
    my $scope=$q->{scope}||0;
    my $functions=$scopes{$scope} //= {map {$_=>compile_snippet($init->{$_},$_ eq 'code'?$suffix:'',$scope)} qw(pre code post)};
    $paths=$q->{paths} if exists $q->{paths};
    my $r=$sdk ? RecsSDK->new($q->{r}) : App::RecordStream::Record->new($q->{r});
    @inputs=();@outputs=();$suppress=0;
    my ($result,$printed,$failure)= (undef,'',undef);
    {
        local *STDOUT;
        open STDOUT,'>',\$printed or die $!;
        binmode STDOUT,':utf8';
        $result=eval { $functions->{$q->{phase}}->($r,$q->{filename},$q->{before},$q->{after},$q->{line},$q->{other},$q->{a},$q->{b}) };
        if ($@) {
            my $error=$@;
            if ($sdk) { $failure="Runtime error in $mode snippet: $error" }
            elsif ($mode eq 'aggregate') { $result={__exception=>$error} }
            else { die $error }
        }
    }
    if(defined $failure){print $codec->encode({error=>$failure}),"\n";next}
    utf8::decode($printed);
    my $truth=$result ? 1 : 0;
    if($mode eq 'eval' && !$sdk){$result=defined($result)?"$result":""}
    if($mode eq 'grep'||$mode eq 'assert'){$result=undef}
    print $codec->encode({r=>$r,value=>$result,truth=>$truth,output=>\@outputs,input=>\@inputs,
                         suppress=>$suppress,printed=>$printed}),"\n";
}
