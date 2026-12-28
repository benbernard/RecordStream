# A generator program may have side effects. Decode its remaining output
# with Perl's own parser without launching the program a second time.
use strict;
use warnings;
use App::RecordStream::InputStream;
use App::RecordStream::OutputStream;
my $key = shift @ARGV;
my $input = App::RecordStream::InputStream->new(FH => \*STDIN);
eval {
    my $parent = $input->get_record()->as_hashref();
    while (my $row = $input->get_record()) {
        ${$row->guess_key_from_spec($key)} = $parent;
        print App::RecordStream::OutputStream::hashref_string($row->as_hashref()), "\n";
    }
};
if ($@) { warn $@; exit 29 }
