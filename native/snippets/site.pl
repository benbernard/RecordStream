# User-defined Perl modules are loaded only inside a user code evaluator.
package App::RecordStream::Site;
my ($initialized,%registered);
sub bootstrap {
    return if $initialized++;
    my @dirs=(defined $ENV{RECS_SITELIB}?($ENV{RECS_SITELIB}):(),
              defined $ENV{HOME}?("$ENV{HOME}/.recs/site"):(),
              map {"$_/Recs/Site"} grep {!ref} @INC);
    my %sites;
    for my $dir (@dirs) {
        opendir(my $dh,$dir) or next;
        while(defined(my $item=readdir($dh))){
            next unless $item=~/^(.+)\.pm$/ && $item ne 'Bootstrap.pm';
            my $path="$dir/$item";
            $sites{$item}= $path=~m{^/} ? $path : "./$path";
        }
    }
    for my $file (sort keys %sites) { require $sites{$file} }
}
sub register_site {
    my ($class,%spec)=@_;
    my $name=$spec{name} or die "No name given in registration?!\n";
    $registered{$name}={name=>$name,priority=>$spec{priority}||0,
                        path=>$spec{path}||"App::RecordStream::Site::$name"};
}
sub list_sites {values %registered}
package main;
$INC{"App/RecordStream/Site.pm"}=__FILE__;
