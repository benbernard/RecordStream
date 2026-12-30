"""Cases where the native result is right and the Perl reference is not.

The differential runner compares every case with Perl. A case listed here
is compared with the stated result instead, and the report gives the
reason. `expected` is (stdout, category, status), exactly as the runner
builds it. `perl_args` names a Perl command line with the meaning the
native one has, for when Perl only rejects the spelling.
"""

REPLAY = "review replay "

CORRECTIONS = {
    REPLAY + "multiplex CLI delimiter": {
        "perl_args": ["multiplex", "-k", "a", "recs-collate", "-a", "ct"],
        "reason": "The -- that multiplex's own usage shows before the child command is accepted",
    },
    REPLAY + "review nineteen parsers 1": {
        "expected": (b'{"0":"a","1":"\\"z\\""}\n{"0":"b","1":"c"}\n', "silent", 0),
        "reason": "fromcsv --quote '' turns quoting off, so a quote is an ordinary character",
    },
    REPLAY + "review twenty parser 1": {
        "expected": (b'{"0":"\\"un\\"x\\""}\n{"0":"\\"c\\\\d\\""}\n', "silent", 0),
        "reason": "fromcsv --quote '' turns quoting off, so a quote is an ordinary character",
    },
}
