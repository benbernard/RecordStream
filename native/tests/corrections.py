"""Cases where the native result differs from the Perl reference on purpose.

The differential runner compares every case with Perl. A case listed here
is compared with the stated result instead, and the report gives the
reason. `expected` is (stdout, category, status), exactly as the runner
builds it. `perl_args` names a Perl command line with the meaning the
native one has, for when Perl only rejects the spelling. `perl_data` is
an input for which Perl gives the right records, and `lines` their order.
"""

REPLAY = "review replay "
NESTED = "A nested group key the first record lacks still groups the stream"
SHORT = b'{"x":"p","l":[1,2],"h":{"q":1,"w":2}}\n'
LONG = b'{"x":"p","l":[10,20,30],"h":{"q":5}}\n'
GROUPED = SHORT + LONG
LONE = b'{"x":"p"}\n'
ZERO = "0 is a value for delta. Perl tests truth and prints null where either side is 0"
# The records in these chains are what Perl's shared references and name
# cache across stages leave, which separate commands joined by pipes do
# not give. That aliasing is still open and is NOT stated to be right
# here. Only the named difference from Perl is the correction.
ALIASED_ZERO = ("Chain aliasing as in Perl, still open. The difference: 0 is a value for delta, "
                "where Perl prints null")
ALIASED_END = ("Chain aliasing as in Perl, still open. The difference: substream ends once, "
               "so the last record is not passed")
ENDS = "substream ends once in a chain, as it does in a pipe"
UNRUNNABLE = "A chain stage that cannot be run ends the chain. Perl passes the records on unfiltered"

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
    REPLAY + "review twenty parser 0": {
        "expected": (b'{"0":"a","1":"b"}\n{"0":"c","1":"d"}\n', "silent", 0),
        "reason": "A blank after a closing quote is padding. Text::CSV_XS keeps the quote",
    },
    REPLAY + "review six pivot --noheaders": {
        "expected": (b"+-+-+-+-+\n| |a|b| |\n+-+-+-+-+\n| |1|0|0|\n+-+-+-+-+\n|z|1| | |\n+-+-+-+-+\n"
                     b"|c| |2| |\n+-+-+-+-+\n|a| | |3|\n+-+-+-+-+\n", "warning", 0),
        "reason": "A false value labels its column 0 with every JSON module, not blank with one",
    },
    REPLAY + "review twenty eight boolean after nonzero label": {
        "expected": (b"+---+-+-+-+-+\n|   |x|2|1|0|\n+---+-+-+-+-+\n|y  | | | | |\n+---+-+-+-+-+\n"
                     b"|foo| |1| | |\n+---+-+-+-+-+\n|1  | | |2| |\n+---+-+-+-+-+\n|0  | | | |3|\n"
                     b"+---+-+-+-+-+\n", "silent", 0),
        "reason": "A true value labels its row and column 1 with every JSON module, not blank with one",
    },
    "parsedate ": {
        "expected": (b'{"x":{"d":"2024-01-15T12:30:00Z"},"i":0,"parsed_x_d":"2024-01-15T12:30:00.000Z"}\n'
                     b'{"x":{"d":"2000-02-29"},"i":1,"parsed_x_d":"2000-02-29T00:00:00.000Z"}\n'
                     b'{"x":{"d":"bad date"},"i":2}\n{"x":{"d":""},"i":3}\n{"x":{"d":null},"i":4}\n{}\n',
                     "diagnostic", 1),
        "reason": "A value that is not a date is reported and its record kept. TypeScript drops the record silently",
    },
    "delta --key=value": {
        "expected": (b'{"id":2,"team":"a","value":-5}\n{"id":1,"team":"b","value":2}\n', "silent", 0),
        "reason": "0 is a value: from 5 to 0 is -5 and from 0 to 2 is 2. Perl tests truth and prints null",
    },
    REPLAY + "review nine chain names 4": {
        "expected": (b'{"bytes":null,"bytes_out":60,"id":1}\n{"bytes_out":-36,"id":2}\n'
                     b'{"bytes_out":-24,"id":3}\n', "silent", 0),
        "reason": ALIASED_ZERO,
    },
    # A nested group key the first record lacks. Perl is asked about the
    # same records with a keyed one first, and its lines are put in the
    # order the groups now appear. `lines` lists Perl's line for each
    # native line.
    **{name: {"perl_data": data, "lines": lines, "reason": NESTED} for name, data, lines in (
        ("path 2 collate -k a/b -a count", b'{"a":{"b":2},"v":2}\n{"v":1}\n', [1, 0]),
        ("path 2 topn -k a/b -n 1", b'{"a":{"b":2},"v":2}\n{"v":1}\n', [1, 0]),
        (REPLAY + "topn missing parent", b'{"h":{"x":1}}\n{}\n{}\n', [1, 0, 2]),
        (REPLAY + "missing group parent h/q/1", GROUPED + LONE, [2, 0, 1]),
        (REPLAY + "missing multiplex parent h/q/1", GROUPED + LONE, [2, 0, 1]),
        (REPLAY + "missing multiplex parent l/#2/1", GROUPED + LONE, [2, 0, 1]),
        (REPLAY + "missing group parent l/#2/1", LONG + LONE + SHORT, [1, 0]),
    )},
    "path 4 collate -k a/b -a count": {
        "expected": (b'{"a":{"b":""},"count":2}\n', "silent", 0),
        "reason": NESTED,
    },
    "path 4 topn -k a/b -n 1": {
        "expected": (b'{"a":{"b":null}}\n', "warning", 0),
        "reason": NESTED,
    },
    REPLAY + "review thirty eight held rows 2": {
        "expected": (b'{"n":2}\n'
                     b'{"n":3}\n'
                     b'{"n":4}\n',
                     "silent", 0),
        "reason": ALIASED_ZERO,
    },
    REPLAY + "review forty two chain 23": {
        "expected": (b'{"host":{"ip":1,"name":"wet"},"k":"x","n":2,"v":3}\n'
                     b'{"host":{"ip":1,"name":"wet"},"k":"x","n":2,"v":3}\n'
                     b'{"host":{"ip":2,"name":"dry"},"k":"y","n":3,"v":6}\n'
                     b'{"host":{"ip":2,"name":"dry"},"k":"y","n":3,"v":6}\n'
                     b'{"host":{"ip":3,"name":"dry"},"k":"x","n":4,"v":9}\n'
                     b'{"host":{"ip":3,"name":"dry"},"k":"x","n":4,"v":9}\n'
                     b'{"host":{"ip":4,"name":"wet"},"k":"y","n":5,"v":12}\n'
                     b'{"host":{"ip":4,"name":"wet"},"k":"y","n":5,"v":12}\n'
                     b'{"host":{"ip":5,"name":"dry"},"k":"x","n":0,"v":15}\n',
                     "silent", 0),
        "reason": ALIASED_ZERO,
    },
    REPLAY + "review forty four shared field 3": {
        "expected": (b'{"g":"p","h":{"x":71},"hh":{"w":1},"id":1,"q":null}\n'
                     b'{"g":"p","h":{"x":72},"hh":{"w":1},"id":2,"q":1,"seen":1}\n'
                     b'{"g":"p","h":{"x":73},"hh":{"w":1},"id":3,"q":1,"seen":1}\n',
                     "silent", 0),
        "reason": ALIASED_END,
    },
    REPLAY + "review forty four shared field 4": {
        "expected": (b'{"g":"p","recs":[{"g":"p","h":{"x":71},"hh":{"w":1},"id":1,"l":[1,2,3]},{"g":"p","h":{"x":72},"hh":{"w":1},"id":2,"l":[1,2,3]},{"g":"p","h":{"x":73},"hh":{"w":1},"id":3,"l":[1,2,3]}]}\n',
                     "silent", 0),
        "reason": ALIASED_END,
    },
    REPLAY + "review forty four shared field 19": {
        "expected": (b'{"array_id":[1,2,3],"f":{"x":null},"g":"p","t":{"x":""}}\n'
                     b'{"array_id":[4],"f":{"x":null},"g":"q","t":{"x":""}}\n',
                     "silent", 0),
        "reason": NESTED,
    },
    REPLAY + "review forty five chained keys 14": {
        "expected": (b'{"g":"p","h":{"x":71},"id":1,"list":[1],"seen":1}\n'
                     b'{"g":"p","h":{"x":72},"id":1,"list":[2],"prev":{"x":71},"seen":2}\n',
                     "silent", 0),
        "reason": ENDS,
    },
    **{REPLAY + f"review fifty five missing program {n}": {
        "expected": (b"", "command", 1),
        "reason": UNRUNNABLE,
    } for n in (0, 1, 2)},
    REPLAY + "review fifty invalid comparator at eof": {
        "expected": (b"", "command", 1),
        "reason": "The stage that cannot be run is reported before the sort key of an earlier stage",
    },
    **{REPLAY + f"review eight shell errors {n}": {
        "expected": (b"", "diagnostic", 1),
        "reason": UNRUNNABLE,
    } for n in (1, 2, 3)},
    REPLAY + "segment termination 1": {
        "expected": (b'{"b":1,"e":1,"i":1}\n', "silent", 0),
        "reason": ENDS,
    },
    REPLAY + "segment termination 2": {
        "expected": (b'{"ct":1}\n', "silent", 0),
        "reason": ENDS,
    },
}
