#!/usr/bin/env python3
"""Install pure-Perl test modules into a private directory, without running build scripts."""
import hashlib
import io
from pathlib import Path
import sys
import tarfile
import urllib.request

MODULES = [
    ("T/TA/TAGOMORIS/Woothee-v1.10.0", "lib/Woothee.pm", "Woothee.pm",
     "6a725bc1ade6ede9a468d1bf17423f5a42976899bd38a842b408a1c844c51718"),
    ("T/TA/TAGOMORIS/Apache-Log-Parser-0.02", "lib/Apache/Log/Parser.pm", "Apache/Log/Parser.pm",
     "af68ac9df65f61cebd70154af077aea6950bf46072c606aff274450ad1b425d8"),
    ("T/TB/TBONE/Net-FTPServer-XferLog-1.5", "XferLog.pm", "Net/FTPServer/XferLog.pm",
     "09b88b4f2d4b81741a77004e576f84b0db586da298116cca2338e053c86ad536"),
]

for dist, source, dest, checksum in MODULES:
    url = f"https://cpan.metacpan.org/authors/id/{dist}.tar.gz"
    with urllib.request.urlopen(url, timeout=25) as response:
        data = response.read(1_000_000)
    if hashlib.sha256(data).hexdigest() != checksum:
        raise ValueError(f"Checksum mismatch for {dist}")
    with tarfile.open(fileobj=io.BytesIO(data)) as archive:
        target = Path(sys.argv[1]) / dest
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(archive.extractfile(dist.split("/")[-1] + "/" + source).read())
        if dest == "Woothee.pm":
            for name in ("Appliance","Browser","Crawler","DataSet","Misc","MobilePhone","OS","Util"):
                path = "Woothee/" + name + ".pm"
                target = Path(sys.argv[1]) / path
                target.parent.mkdir(parents=True, exist_ok=True)
                target.write_bytes(archive.extractfile(dist.split("/")[-1] + "/lib/" + path).read())
