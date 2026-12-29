"""Exercise explicit Explorer exports on a private PTY with no system clipboard."""

import argparse
import base64
import os
from pathlib import Path
import pty
import select
import shutil
import signal
import tempfile
import termios
import time

ROOT = Path(__file__).resolve().parents[2]
DATA = '{"city":"東京","n":1.5}\n'.encode()


def expect(fd, value):
    buf = bytearray()
    deadline = time.monotonic() + 8
    while value not in buf:
        if not select.select([fd], [], [], max(0, deadline - time.monotonic()))[0]:
            raise AssertionError((value, bytes(buf[-450:])))
        buf.extend(os.read(fd, 8192))


def copied(fd, key, value):
    os.write(fd, key)
    expect(fd, b"\x1b]52;c;" + base64.b64encode(value) + b"\x07")


parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--binary", type=Path, default=ROOT / "native/target/release/recs")
args = parser.parse_args()

with tempfile.TemporaryDirectory() as tmp:
    d = Path(tmp)
    shutil.copy2(args.binary, d / "recs")
    (d / "data.jsonl").write_bytes(DATA)
    editor = d / "stub editor"
    editor.write_text(
        '#!/bin/sh\n/bin/stty -a > modes\n/bin/cat "$1" > opened\nprintf %s "$1" > name\n'
    )
    editor.chmod(0o700)
    pid, fd = pty.fork()
    if pid == 0:
        os.chdir(tmp)
        termios.tcsetwinsize(1, (25, 100))
        os.execve(
            "./recs",
            ["recs", "explorer", "-p", "sort -k n", "data.jsonl"],
            dict(
                HOME=tmp,
                PATH=tmp,
                TMPDIR=tmp,
                EDITOR=str(editor),
                TERM="xterm-256color",
                LANG="C.UTF-8",
            ),
        )
    try:
        expect(fd, "東京".encode())
        source = b" < " + os.fsencode((d / "data.jsonl").resolve())
        one = b"recs sort -k n" + source
        script = b"#!/usr/bin/env bash\n" + one + b"\n"
        copied(fd, b"x", script)
        copied(fd, b"c", one)
        copied(fd, b"Xj\r", b"recs chain recs-sort -k n" + source)
        os.write(fd, b"Xjj\r")
        expect(fd, b"Saved to ")
        assert [p.read_bytes() for p in d.glob("recs-pipeline-*.sh")] == [script]
        os.write(fd, b"v")
        expect(fd, b"Returned from editor")
        os.write(fd, b"q")
        deadline = time.monotonic() + 8
        while time.monotonic() < deadline:
            done, status = os.waitpid(pid, os.WNOHANG)
            if done:
                pid = None
                assert status == 0, status
                break
            time.sleep(0.01)
        assert pid is None
        assert (d / "opened").read_bytes() == DATA
        assert "-icanon" not in (d / "modes").read_text()
        assert not Path((d / "name").read_text()).exists()
        print("Explorer copy, save, editor, terminal restoration and cleanup passed")
    finally:
        os.close(fd)
        if pid:
            os.kill(pid, signal.SIGKILL)
            os.waitpid(pid, 0)
