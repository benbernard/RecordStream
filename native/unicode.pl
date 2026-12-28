# Loaded inside the bundled Perl runtime for legacy text operations. The
# original key accessor generates \xHH escapes, which truncate code points
# above U+00FF. Keep the original accessor for ordinary ASCII key paths.
use strict;
use warnings;
use App::RecordStream::KeySpec;
use App::RecordStream::Operation;
use Encode ();
use PerlIO::encoding;

$PerlIO::encoding::fallback = Encode::FB_CROAK();
binmode STDIN, ':raw:encoding(UTF-8)' or die "Cannot read UTF-8 input: $!\n";
my $original = \&App::RecordStream::KeySpec::_generate_keylookup_sub;
no warnings 'redefine';
local *App::RecordStream::KeySpec::_generate_keylookup_sub = sub {
    my ($self, $keys, $no_vivify) = @_;
    return $original->(@_) unless grep { /[^\x00-\x7f]/ } @$keys;
    return sub {
        my $node = \$_[0];
        for my $key (@$keys) {
            if ($key =~ /^#([0-9]+)$/) {
                my $index = $1;
                return '' if $no_vivify && !exists $$node->[$index];
                $node = \$$node->[$index];
            } else {
                return '' if $no_vivify && !exists $$node->{$key};
                $node = \$$node->{$key};
            }
        }
        return $node;
    };
};
my $operation = 'recs-' . shift @ARGV;
App::RecordStream::Operation::load_operation($operation);
App::RecordStream::Operation::main($operation);
