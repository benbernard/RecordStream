"""The Perl reference, restated where native recs is deliberately right.

Native recs follows Perl 4.0.25 on features and interface, and on results
wherever Perl's result is correct. docs/native/intentional-differences.md
lists where it does not. For those places the differential tests cannot
take Perl's output as it is. Each rule here gives the expected result
without looking at what native printed: it runs Perl in an equivalent way,
loads a correction into Perl, or restates Perl's result from the input.
"""
import json
import re
import subprocess as sp
from pathlib import Path

# Loaded into the reference with PERL5OPT. See Corrected.pm for each fix.
SHIM = Path(__file__).resolve().parent / "reference"
PERL5OPT = f"-I{SHIM} -MCorrected"

CHAIN_OPTIONS = {"-n", "--n", "--dry-run", "--show-chain", "--fk", "--filename-key"}


# Commands that print text and not records.
TEXT = {"eval", "tocsv", "todb", "tofiles", "togdgraph", "tognuplot", "tohtml", "toindex",
        "tojsonarray", "tojsonl", "toprettyprint", "toptable", "totable", "tochart"}


def stages(args):
    """The recs stages of a chain, or None where a pipe is not its equal.

    A chain passes records from one stage to the next. It is compared with
    Perl's chain as it stands when it has options of its own, when a stage
    is a shell command, when a stage before the last prints text and not
    records (tocsv, eval), and when a stage after the first reads text
    (fromcsv).
    """
    if not args or args[0] != "chain" or len(args) < 2 or args[1] in CHAIN_OPTIONS:
        return None
    result, stage = [], []
    for word in args[1:] + ["|"]:
        if word != "|":
            stage.append(word)
            continue
        if not stage or not re.fullmatch(r"recs-[a-z0-9]+", stage[0]):
            return None
        result.append([stage[0][5:], *stage[1:]])
        stage = []
    for index, (name, *_) in enumerate(result):
        if index and name.startswith("from"):
            return None
        if index < len(result) - 1 and name in TEXT:
            return None
    return result


def piped(perl, case, env=None, timeout=25):
    """What the stages of a chain print when a pipe joins them.

    A chain is a faster way to write a pipe. Perl 4.0.25 let one stage see
    another's records, variables and key guesses, so its chain could print
    something else.

    Returns (output, messages, status). A chain stops at the first stage
    that fails and ends with that stage's status, where a pipe goes on:
    the later commands finish with what they were sent and the shell
    reports the last one. So when a stage before the last fails the output
    is None, for "not compared", and the status is the failing stage's. A
    grep that matched nothing has not failed.
    """
    commands = stages(case.args)
    if commands is None:
        return None
    data, errors, status = case.data, b"", 0
    for index, command in enumerate(commands):
        result = sp.run(perl + command, input=data, capture_output=True, timeout=timeout, env=env)
        data, status = result.stdout, result.returncode
        errors += result.stderr
        if status and (result.stderr or status != 1) and index < len(commands) - 1:
            # What the later commands say of the input they were left
            # with is not the chain's to say.
            return None, errors, status
    return data, errors, status


# The options of todb and fromdb themselves, and those of the connection.
# The value says whether the option takes a value.
_OPERATION = {"--table": True, "--sql": True, "--fields": True, "-f": True, "--key": True,
              "-k": True, "--filename-key": True, "--fk": True, "--drop": False,
              "--debug": False}
_CONNECTION = {"--type", "--dbfile", "--host", "--db", "--dbname", "--user", "--password",
               "--port"}


def database(args):
    """The arguments of todb or fromdb in the one order Perl 4.0.25 read.

    Perl read the command's own options up to the first option of the
    connection and took every word after that for an input file, so
    `todb --dbfile F --table T` wrote to the table recs. An option is an
    option wherever it stands before the first input. Returns None where
    the arguments need no change.
    """
    if not args or args[0] not in ("todb", "fromdb"):
        return None
    own, connection, index, late = [], [], 1, False
    while index < len(args):
        word = args[index]
        name = word.split("=", 1)[0] if word.startswith("--") else word
        if name in _OPERATION:
            width = 2 if _OPERATION[name] and name == word else 1
            own += args[index:index + width]
            late = late or bool(connection)
        elif name in _CONNECTION:
            width = 2 if name == word else 1
            connection += args[index:index + width]
        else:
            break
        index += width
    if not late:
        return None
    return [args[0], *own, *connection, *args[index:]]


class Number(str):
    """A number exactly as the input wrote it."""


def _write(value):
    if isinstance(value, Number):
        return str(value)
    if isinstance(value, dict):
        return "{" + ",".join(json.dumps(k, ensure_ascii=False) + ":" + _write(v)
                              for k, v in value.items()) + "}"
    if isinstance(value, list):
        return "[" + ",".join(map(_write, value)) + "]"
    return json.dumps(value, ensure_ascii=False)


def last_values(data):
    """The input with every repeated key reduced to its last value.

    Returns the new input and whether any record repeated a key. A record
    that is not JSON is left as it is.
    """
    repeated = False

    def pairs(items):
        nonlocal repeated
        record = dict(items)
        repeated |= len(record) != len(items)
        return record

    lines = []
    for line in data.split(b"\n"):
        try:
            text = line.decode()
            record = json.loads(text, object_pairs_hook=pairs, parse_float=Number,
                                parse_int=Number, parse_constant=Number)
        except (ValueError, RecursionError):
            lines.append(line)
            continue
        before = repeated
        repeated = False
        json.loads(text, object_pairs_hook=pairs)
        lines.append(_write(record).encode() if repeated else line)
        repeated |= before
    return b"\n".join(lines), repeated


def unreadable(message):
    """Whether Perl reported an input it could not open and went on."""
    return re.search(rb"^can't open .*: ", message, re.M | re.I) is not None


def _stable(token):
    """Whether Perl prints a number token back as the input wrote it."""
    if re.fullmatch(r"-?[0-9]+", token):
        return token != "-0" and len(token.lstrip("-")) < 19
    return (re.fullmatch(r"-?[0-9]+\.[0-9]*[1-9]", token) is not None
            and token == "%.15g" % float(token))


NUMBER = re.compile(r"(?<![\w.])-?[0-9]+(?:\.[0-9]+)?(?:[eE][-+]?[0-9]+)?(?![\w.])")


def respelled(case):
    """Whether the input of a case writes a number Perl would print otherwise.

    Native prints a number no command changed as the input wrote it: 1.50,
    1E3 and an integer of thirty digits stay as they are. Perl 4.0.25
    printed 1.5 and 1000, and made the long integer a string.
    """
    found = False

    def token(text):
        nonlocal found
        found |= not _stable(text)
        return 0

    def written(text):
        # A command line or a string can hold a record, as generate's does.
        return any(not _stable(number) for number in NUMBER.findall(text))

    def strings(item):
        if isinstance(item, str):
            return written(item)
        if isinstance(item, dict):
            return any(strings(member) for member in item.values())
        return isinstance(item, list) and any(strings(member) for member in item)

    if any(written(word) for word in case.args):
        return True
    for source in _sources(case):
        for line in source.split(b"\n"):
            try:
                record = json.loads(line, parse_float=token, parse_int=token,
                                    parse_constant=token)
            except (ValueError, RecursionError):
                continue
            if found or strings(record):
                return True
    return False


def _sources(case):
    """The command line of a case, its input and the small files it names."""
    sources = [case.data] + [word.encode("utf-8", "surrogateescape") for word in case.args]
    for word in case.args:
        try:
            path = Path(word)
            if path.is_file() and path.stat().st_size < 1 << 20:
                sources.append(path.read_bytes())
        except (OSError, ValueError):
            pass
    return sources


def spelled_as_input(case, expected, native):
    """Whether each number native writes otherwise than Perl is an input's.

    Comparing by value allows a spelling Perl does not print. The only one
    native may print is one the input wrote, so every number that native's
    output has and the expected output has not must stand in the input as
    it is, or be written as Perl writes a number it computed.
    """
    from collections import Counter

    def tokens(blob):
        return Counter(NUMBER.findall(blob.decode("utf-8", "replace")))

    def computed(token):
        # Perl's own form, or the number that form stands for: native
        # holds 1.71234567811122e+18 as the whole number of fifteen digits.
        digits = re.sub(r"[eE].*", "", token).replace(".", "").lstrip("-0").rstrip("0")
        return _stable(token) or token == "%.15g" % float(token) or len(digits) <= 15

    written = set()
    for source in _sources(case):
        written.update(tokens(source))
    return all(token in written or computed(token)
               for token in tokens(native) - tokens(expected))


def numbers_as_values(output):
    """The output with every number written by its value.

    Each line that is JSON has its numbers replaced by the value Perl gives
    them, to fifteen digits. A string of nineteen or more digits is the long
    integer Perl could not hold, and counts as that number. In a line of
    text, as tocsv and totable print, the same is done to each number that
    fifteen digits do not hold, and the width of a column is left out.
    """
    def value(text):
        number = float(text)
        if number in (float("inf"), float("-inf")):
            # Too large for Perl to hold: it prints inf or null, by which
            # JSON module it has. Native prints the digits it was given.
            return None
        digits = "%.15g" % number
        return Number("0" if digits == "-0" else digits)

    def long(item):
        if isinstance(item, dict):
            return {key: long(member) for key, member in item.items()}
        if isinstance(item, list):
            return [long(member) for member in item]
        if isinstance(item, str) and not isinstance(item, Number) \
                and re.fullmatch(r"-?[0-9]{19,}", item):
            return value(item)
        return item

    lines = []
    for line in output.split(b"\n"):
        try:
            text = re.sub(r'(?<=[:\[,])(-?)[Ii]nf(?=[,}\]])', r"\g<1>1e999", line.decode())
            record = json.loads(text, parse_float=value, parse_int=value, parse_constant=value)
        except (ValueError, RecursionError):
            try:
                text = line.decode()
            except UnicodeDecodeError:
                lines.append(line)
                continue
            # A whole number of sixteen digits or more is one Perl may
            # print as a float: 1000000000000000.0 is 1e+15 to it.
            text = NUMBER.sub(
                lambda token: token[0] if _stable(token[0]) and len(token[0].lstrip("-")) < 16
                else str(value(token[0])), text)
            # A table is as wide as its longest cell, and 1.50 is longer
            # than 1.5: the padding and the rules are compared as one each.
            text = re.sub(r" ?\| ?", "|", re.sub(r"-{2,}", "-", re.sub(r" +", " ", text)))
            lines.append(text.rstrip().encode())
            continue
        lines.append(_write(long(record)).encode())
    return b"\n".join(lines)
