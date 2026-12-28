"""Package an architecture-matched native binary and its compatibility runtime."""
from pathlib import Path
import os
import sys
import tarfile

suffix = ".exe" if os.name == "nt" else ""
binary = "recs" + suffix
with tarfile.open(sys.argv[1], "w:gz", compresslevel=3) as archive:
    archive.add("native/target/release/" + binary, arcname=binary)
    mongo = "recs-mongo" + suffix
    archive.add("native/target/release/" + mongo, arcname="recs-runtime/bin/" + mongo)
    runtime = ["bin/" + binary, "perl/recs", "native/help.pl", "native/unicode.pl", "native/generated.pl", "LICENSE", "LEGAL",
               "docs/guide/story.md", "docs/guide/examples.md"]
    for directory, pattern in [("perl", "*.pl"), ("perl", "*.pm"), ("python", "*.py")]:
        runtime.extend(Path("src/snippets", directory).glob(pattern))
    for path in runtime:
        archive.add(path, arcname="recs-runtime/" + Path(path).as_posix())
