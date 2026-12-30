#!/usr/bin/env python3
"""Compare XML and paged Atom requests using only a private loopback server."""

import json
import os
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading

ROOT = Path(__file__).resolve().parents[2]


class Handler(BaseHTTPRequestHandler):
    def do_GET(self):
        contents = {
            "/xml": "<doc><i>one</i><i>two</i></doc>",
            "/feed": f'<feed><link rel="next" href="{self.server.base}/more"/><entry><title>first</title></entry></feed>',
            "/more": "<feed><entry><title>second</title></entry></feed>",
        }.get(self.path)
        self.send_response(404 if contents is None else 200)
        self.send_header("Content-Type", "application/xml")
        self.end_headers()
        self.wfile.write((contents or "").encode())

    def log_message(self, *args):
        pass


def main():
    with (
        tempfile.TemporaryDirectory() as d,
        ThreadingHTTPServer(("127.0.0.1", 0), Handler) as server,
    ):
        base = server.base = f"http://127.0.0.1:{server.server_port}"
        t = threading.Thread(target=server.serve_forever, daemon=True)
        t.start()
        exe = Path(d) / "recs"
        shutil.copy2(ROOT / "native/target/release/recs", exe)
        try:
            for args, expected in [
                (["fromxml", "--element", "i", base + "/xml"], 2),
                (["fromxml", "--fk", "source", "--element", "i", base + "/xml"], 2),
                (["fromxml", "--element", "i", base + "/bad", base + "/xml"], 2),
                (["fromatomfeed", base + "/feed"], 2),
                (["fromatomfeed", "--fk", "url", base + "/feed"], 2),
                (["fromatomfeed", "--nofollow", base + "/feed"], 1),
                (["fromatomfeed", "--max", "1", base + "/feed"], 1),
                (["fromatomfeed", base + "/bad", base + "/feed"], 2),
            ]:

                def run(native):
                    cmd = [exe] if native else ["perl", ROOT / "perl/recs"]
                    env = (
                        dict(HOME=d, PATH=d, RECS_TRACE_BACKEND="1")
                        if native
                        else dict(os.environ, HARNESS_ACTIVE="1")
                    )
                    r = subprocess.run(
                        [*cmd, *args],
                        env=env,
                        cwd=d,
                        capture_output=True,
                        timeout=10,
                        input=b"",
                    )
                    if native:
                        assert (
                            r.stderr.startswith(b"recs-backend=rust\n")
                            and b"recs-snippet" not in r.stderr
                        )
                    return (
                        r.returncode,
                        r.stdout,
                        bool(r.stderr.removeprefix(b"recs-backend=rust\n")),
                    )

                p, n = run(False), run(True)
                # An address that cannot be read is an input that was not
                # read: the status says so, where Perl ended with 0.
                want = (1, *p[1:]) if base + "/bad" in args else p
                assert (
                    want == n and len(list(map(json.loads, p[1].splitlines()))) == expected
                ), (args, p, n)
        finally:
            server.shutdown()
            t.join()
    print("8/8 loopback XML and Atom comparisons passed")


if __name__ == "__main__":
    main()
