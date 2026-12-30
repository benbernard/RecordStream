"""Cases where the native result differs from the Perl reference on purpose.

The differential runner compares every case with Perl. A case listed here
is compared with the stated result instead, and the report gives the
reason. `expected` is (stdout, category, status), exactly as the runner
builds it. `perl_args` names a Perl command line with the meaning the
native one has, for when Perl only rejects the spelling. `perl_data` is
an input for which Perl gives the right records, and `lines` their order.
`expected_xs` is the result where Perl's JSON module is one of the XS ones:
they print an object that JSON::PP prints as null, so the next stage of a
chain is given other records. `only_xs` marks a case where Perl is right
with JSON::PP and wrong with the others. `jsonxs_as_pp` marks a case
where JSON::XS, which the GitHub runner has, prints what JSON::PP does.
"""

REPLAY = "review replay "
NESTED = "A nested group key the first record lacks still groups the stream"
SHORT = b'{"x":"p","l":[1,2],"h":{"q":1,"w":2}}\n'
LONG = b'{"x":"p","l":[10,20,30],"h":{"q":5}}\n'
GROUPED = SHORT + LONG
LONE = b'{"x":"p"}\n'
ZERO = "0 is a value for delta. Perl tests truth and prints null where either side is 0"
MISSING = ("A record without the field, or with null there, is not a sample of 0: "
           "the average or variance of none is null. Perl counts it as 0 and warns")
NO_RECORD = ("A join operation has no record of its own, so a field read from one is null. "
             "Perl gives null or dies, by whether the name is also a join key")
SHOWN = ("A table shows a number no command changed as its input wrote it; "
         "Perl showed its own 15 digits, or a whole number its double held")
EQUAL = ("Numbers that are equal are one group however they are written, and numbers that "
         "differ are two. Perl groups by the text of each value, which is 3e+15 for a float "
         "and 15 digits of any float")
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
        "expected": (b'{"bytes":60,"id":1}\n{"bytes":-36,"bytes_out":30,"id":2}\n'
                     b'{"bytes":-24,"bytes_out":12,"id":3}\n', "silent", 0),
        "reason": ZERO,
    },
    **{REPLAY + name: {"expected": (b'{"b":1,"x":null}\n', "silent", 0), "reason": NO_RECORD}
       for name in ("join prebound a", "join prebound b")},
    REPLAY + "review thirty seven shared containers 1": {
        "expected": (b'{"a":[1,2],"g":"a","h":{"v":1},"m":{"k":"x"}}\n'
                     b'{"a":[3],"g":"b","h":{"v":1},"m":{"k":"x"}}\n'
                     b'{"a":[4],"g":"a","h":{"v":2},"m":{"k":"x"}}\n', "silent", 0),
        "reason": ("An object as a topn key is a group of its own. Perl's key is the object's "
                   "address, which the next record's object now and then reuses"),
    },
    REPLAY + "review fifty four in-process grouping": {
        "expected_xs": (b'{"ct":2,"v":3000000000000000000}\n{"ct":1,"v":4}\n', "silent", 0),
        "only_xs": True,
        "reason": EQUAL,
    },
    **{REPLAY + f"review fifty five integral float keys {order} {i}": {
        "expected_xs": (b'{"ct":2,"sum_w":3,"v":%s}\n' % first, "silent", 0),
        "only_xs": True,
        "reason": EQUAL,
    } for order, first in enumerate((b"3000000000000000", b"3e15")) for i in range(4)},
    REPLAY + "review fifty nanoseconds 7": {
        "expected": (b"ns                     s                \n"
                     b"--------------------   -----------------\n"
                     b"1.71234567811122e+18   1712345678.111221\n"
                     b"1.71234567811122e+18   1712345678.111223\n"
                     b"1.71234567811122e+18   1712345678.111218\n"
                     b"1.7123456995e+18       1712345699.5     \n", "silent", 0),
        "reason": SHOWN,
    },
    REPLAY + "review nine chain names 1": {
        # With an XS JSON module the stage before prints the float 0 as 0.0.
        # JSON::XS prints it as 0, as JSON::PP does.
        "only_xs": True,
        "jsonxs_as_pp": True,
        "expected": (b"bytes   id   q     bytes_out\n"
                     b"-----   --   ---   ---------\n"
                     b"0.0     1    0.0            \n"
                     b"60      2    60    30       \n"
                     b"24      3    24    12       \n"
                     b"0.0     4    0.0            \n", "silent", 0),
        "reason": SHOWN,
    },
    REPLAY + "review fifty literal nanoseconds count": {
        "expected": (b'{"dct_v":4}\n', "silent", 0),
        "reason": EQUAL,
    },
    REPLAY + "review forty five chained keys 13": {
        "expected": (b'{"avg_h_x":null}\n{"avg_h_x":null}\n', "silent", 0),
        "reason": MISSING,
    },
    REPLAY + "review thirty five overloaded values 3": {
        "expected": (b'{"var_b":null}\n', "silent", 0),
        "expected_xs": (b'{"var_b":0}\n', "diagnostic", 0),
        "jsonxs_as_pp": True,
        "reason": MISSING,
    },
    REPLAY + "review thirty five overloaded values 6": {
        "expected": (b' \n', "silent", 0),
        "expected_xs": (b' 0\n', "silent", 0),
        "jsonxs_as_pp": True,
        "reason": MISSING,
    },
    REPLAY + "review thirty four live operands 4": {
        "expected": (b'{"m":null}\n', "silent", 0),
        "expected_xs": (b'{"m":-4.0}\n', "silent", 0),
        "jsonxs_as_pp": True,
        "reason": MISSING,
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
    "nested overflow": {
        "expected": (b"-" * 70 + b"\na = HASH:\n   b = 1e400\n", "silent", 0),
        "reason": "A number no command changed is printed as the input wrote it. Perl prints Inf",
    },
    "path 4 topn -k a/b -n 1": {
        "expected": (b'{}\n', "warning", 0),
        "reason": NESTED,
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
