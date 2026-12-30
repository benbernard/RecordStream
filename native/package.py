"""Package the target binary without a legacy CLI or runtime tree."""
import os
import sys
import tarfile

binary = "recs.exe" if os.name == "nt" else "recs"
with tarfile.open(sys.argv[1], "w:gz", compresslevel=3) as archive:
    archive.add("native/target/release/" + binary, arcname=binary)
    for path in ("LICENSE", "LEGAL", "native/fonts/LICENSE"):
        archive.add(path)
