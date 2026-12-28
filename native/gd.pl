# Rendering adapter for the same optional graphics library as recs-togdgraph.
use strict;
use warnings;
use GD::Graph::lines;
use GD::Graph::bars;
use GD::Graph::points;
use JSON::PP;
local $/;
my $plot = JSON::PP::decode_json(<STDIN>);
my $class = {line => 'GD::Graph::lines', bar => 'GD::Graph::bars',
             scatter => 'GD::Graph::points'}->{$plot->{kind}};
my $graph = $class->new($plot->{width}, $plot->{height});
$graph->set(x_label => $plot->{x}, y_label => $plot->{y});
$graph->set(@$_) for @{$plot->{options}};
my $data = $plot->{data};
unshift @$data, [1 .. @{$data->[0]}] if @$data == 1;
my $image = $graph->plot($data);
unless ($image) { print "could not plot data\n"; exit 0 }
open my $file, '>:raw', $plot->{file} or die "Could not write PNG: $!";
print {$file} $image->png;
close $file or die "Could not close PNG: $!";
