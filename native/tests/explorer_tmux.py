#!/usr/bin/env python3
"""Black-box Explorer regression tests. Every gesture goes through a real PTY.

The only inputs are the public binary, files, terminal sizes and tmux keys.
Save every asserted frame (including failures) and a readable keystroke log.
Run from any directory. No user's session, clipboard helper or editor is used.
"""
import argparse
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import subprocess
import tempfile
import time
import unittest

ROOT = Path(__file__).resolve().parents[2]
PARSER = argparse.ArgumentParser(description=__doc__)
PARSER.add_argument("--binary", type=Path, default=ROOT / "native/target/release/recs")
PARSER.add_argument("--captures", type=Path, default=ROOT / ".cache/explorer-frames")
PARSER.add_argument("--large", action="store_true", help="also write and exercise a 1 GiB input")
PARSER.add_argument("--timeout", type=float, default=12, help="seconds per expected screen")
PARSER.add_argument("--filter", default=".", help="regex on test names")
ARGS = PARSER.parse_args()
BINARY = ARGS.binary.resolve(strict=True)
CAPTURES = ARGS.captures.resolve()
TMUX = shutil.which("tmux")
if not TMUX:
    raise SystemExit("tmux required (headless OK)")
ORDERS = "name,price\n東京,10\nParis,3\nParis,7\n"
EVENTS = [
    {"city": "東京", "price": 10, "who": {"id": 1, "tags": ["赤", "青"]}, "a|b": 3},
    {"city": "Paris", "price": 3, "who": {"id": 2}, "a|b": 1},
    {"city": "Paris", "price": 7, "who": {"id": 3}, "a|b": 2},
]


def jsonlines(rows):
    return "".join(json.dumps(r, ensure_ascii=False, separators=(",", ":")) + "\n" for r in rows)


class Explorer(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(prefix="recs-ui-")
        self.addCleanup(tmp.cleanup)
        self.d = Path(tmp.name)
        self.sessions = self.d / ".config/recs-explorer/sessions"
        self.out = CAPTURES / self._testMethodName[5:]
        self.out.mkdir(parents=True, exist_ok=True)
        self.trace = (self.out / "keys.txt").open("w")
        self.addCleanup(self.trace.close)
        self.frame = 0
        (self.d / "recs").symlink_to(BINARY)
        (self.d / "orders.csv").write_text(ORDERS)
        (self.d / "events.jsonl").write_text(jsonlines(EVENTS))
        self.env = dict(HOME=tmp.name, TMPDIR=tmp.name, LANG="C.UTF-8",
                        TERM="xterm-256color", SHELL="/bin/sh", PATH=tmp.name + ":" + os.environ["PATH"],
                        EDITOR="/bin/true", NO_COLOR="1")
        self.live = False
        self.tmux("new-session", "-ds", "keeper", "exec sleep 7200")
        self.addCleanup(self.tmux, "kill-server", check=False)
        self.tmux("set-option", "-g", "status", "off")
        self.tmux("set-option", "-g", "set-clipboard", "off")

    def tmux(self, *args, check=True):
        return subprocess.run([TMUX, "-f", "/dev/null", "-S", str(self.d / "socket"), *args],
                              check=check, cwd=self.d, env=self.env, capture_output=True,
                              text=True, timeout=15).stdout

    def log(self, *args):
        print(*args, file=self.trace, flush=True)

    def start(self, *args, size=(80, 24), env=None):
        if self.live:
            self.tmux("kill-session", "-t", "ui", check=False)
        self.log(size, "recs explorer", shlex.join(args))
        settings = [s for k, v in (env or {}).items() for s in ("-e", f"{k}={v}")]
        self.tmux("new-session", "-ds", "ui", "-x", str(size[0]), "-y", str(size[1]),
                  *settings, "exec " + shlex.join(["./recs", "explorer", *args]))
        self.live = True

    def pane(self):
        return self.tmux("capture-pane", "-p", "-t", "ui", check=False)

    def capture(self, label, screen):
        self.frame += 1
        name = f"{self.frame:03d}-{label}.txt"
        self.log("  ->", name)
        (self.out / name).write_text(screen.rstrip() + "\n")
        return screen

    def see(self, label, *patterns, absent=(), timeout=None):
        """Wait for the requested content, never use sleep as a success criterion."""
        end = time.monotonic() + (timeout or ARGS.timeout)
        while True:
            screen = self.pane()
            missing = [p for p in patterns if not re.search(p, screen, re.I | re.M)]
            wrong = [p for p in absent if re.search(p, screen, re.I | re.M)]
            if screen and not missing and not wrong:
                return self.capture(label, screen)
            if time.monotonic() >= end:
                self.capture("failed-" + label, screen)
                self.fail(f"{label} missing {missing} unexpected {wrong}\n{screen.rstrip()}")
            time.sleep(.035)

    def keys(self, *keys):
        self.log("keys", *keys)
        self.tmux("send-keys", "-t", "ui", "--", *keys)

    def type(self, string):
        self.log("type", repr(string))
        self.tmux("send-keys", "-t", "ui", "-l", "--", string)

    def resize(self, cols, rows):
        self.log("resize", cols, rows)
        self.tmux("resize-window", "-t", "ui", "-x", str(cols), "-y", str(rows))

    def quit(self, key="q"):
        self.keys(key)
        end = time.monotonic() + ARGS.timeout
        while self.tmux("display-message", "-t", "ui", "-p", "#{pane_pid}", check=False).strip():
            if time.monotonic() >= end:
                self.fail("Did not quit\n" + self.capture("still-running", self.pane()))
            time.sleep(.04)
        self.live = False

    def stored(self):
        return [json.loads(f.read_text()) for f in self.sessions.glob("*/session.json")]

    def csv(self):
        self.start("orders.csv")
        self.see("reader", "fromcsv", "東京", "Paris")

    def add(self, name, args="", key="a"):
        self.keys(key)
        self.see("choose", "Add Stage|Insert Stage|Search")
        self.type(name)
        self.see("picked-" + name, re.escape(name))
        self.keys("Enter")
        self.see("args-" + name, "Edit:", re.escape(name))
        if args:
            self.type(args)
        self.keys("Enter")

    def test_import_T1_N1(self):
        self.start("-p", "sort -k name | totable", "orders.csv")
        s = self.see("import", "fromcsv", "sort", "totable", "Paris", "東京")
        self.assertLess(s.index("Paris"), s.index("東京"))
        self.start("-p", "recs sort -k 'a|b'|recs tocsv --header", "events.jsonl")
        self.see("quoted", "tocsv", "a\\|b", "Paris", "東京")

    def test_open_T5(self):
        self.start("events.jsonl")
        self.see("direct", "東京", "Paris", "3 records", "city")

    def test_save_T3_N2(self):
        self.csv()
        self.keys("S")
        self.see("save", "Save")
        self.type("nova")
        self.keys("Enter")
        self.see("named", "nova", "Paris")
        self.quit()
        saved = self.stored()
        self.assertEqual([x.get("name") for x in saved], ["nova"])
        listed = subprocess.check_output(["./recs", "explorer", "--list"], cwd=self.d, env=self.env, text=True)
        self.capture("list", listed)
        self.assertIn(saved[0]["sessionId"], listed)
        self.start("-s", "nova")
        self.see("by-name", "nova", "Paris")

    def test_resume_T2_N2_N3(self):
        self.csv()
        self.add("sort", "-k name")
        self.see("sorted", "sort", "Paris")
        self.quit()
        key = self.stored()[0]["sessionId"]
        self.start("-s", key)
        self.see("by-id", "sort", "Paris")
        self.quit()
        self.start()
        self.see("welcome", "Welcome", "orders.csv", "sort")
        self.keys("Enter")
        self.see("picked", "sort", "Paris")
        self.quit()
        self.start("orders.csv")
        self.see("same-file", "resume", "fresh")
        self.keys("Enter")
        self.see("resume", "sort", "Paris")
        self.quit()
        self.start("orders.csv")
        self.see("again", "fresh")
        self.keys("Escape")
        self.see("fresh", "fromcsv", "Paris", absent=("sort",))

    def test_render_T4_N2(self):
        self.csv()
        self.add("totable")
        self.see("render", "totable", "5 lines", "Paris", "東京", absent=(r"\b0 rec",))
        self.quit()
        self.start("-s", self.stored()[0]["sessionId"])
        self.see("restored", "totable", "5 lines", "Paris", "東京", "cached")

    def test_large_notice_T6_N5(self):
        with (self.d / "notice.jsonl").open("wb") as f:
            f.truncate(106000000)
        self.start("notice.jsonl")
        self.see("warning", "Large file", "selective", "MiB")
        self.keys("Escape")
        self.see("cancelled", "Welcome")

    def test_help_T7_N10(self):
        self.csv()
        self.keys("?")
        self.see("help", "Help", "Add", "Move", "Esc")
        self.keys("q")
        self.see("returned", "fromcsv", "Paris", absent=("Add stage",))

    def test_long_T7_T12(self):
        (self.d / "long.csv").write_text("name,price\n" + "".join(f"item{i},{i}\n" for i in range(1, 58)))
        self.start("long.csv")
        self.see("long", "fromcsv", "item1 ", "57 record")
        self.keys("Tab", "j", "Enter")
        self.see("second", "Record #?2", "item2")
        self.keys("Escape", "End")
        self.see("bottom", "item57", "fromcsv")
        for shape in [(152, 43), (80, 24), (97, 27)]:
            self.resize(*shape)
            s = self.see("resized", "item57", "fromcsv", "Inspector")
            self.assertEqual(len(s.splitlines()), shape[1])

    def test_cancel_T8_N7(self):
        self.csv()
        self.keys("Tab", "l", "c")
        self.see("draft", "Edit:", "collate")
        self.keys("Escape")
        self.see("normal", "normal|\\[N\\]")
        self.keys("Escape")
        self.see("no-collate", "Paris", absent=(r"recs collate|\d collate|ERROR",))
        self.keys("Tab", "A")
        self.see("before", "Search|Insert Stage|Add Stage")
        self.type("sort")
        self.keys("Enter")
        self.see("draft-sort", "Edit:", "sort")
        self.keys("Escape")
        self.see("normal-sort", "normal|\\[N\\]")
        self.keys("Escape")
        self.see("unchanged", "Paris", absent=("sort", "ERROR"))

    def test_burst_T9(self):
        self.csv()
        self.keys("a", "sort", "Enter", "-k name", "Enter")
        s = self.see("burst", "sort", "-k name", "Paris", "東京", absent=("Edit:", "annotate"))
        self.assertLess(s.index("Paris"), s.index("東京"))

    def test_literal_T10(self):
        self.start("events.jsonl")
        self.see("input", "東京")
        self.add("sort", "-k city")
        self.see("sort", "sort", "Paris")
        self.keys("e", "C-u")
        self.type("-k 'a|b'")
        self.see("literal", "Edit:", "a\\|b")
        self.keys("Enter")
        self.see("applied", "sort", "a\\|b", "Paris", absent=("Edit:",))
        self.quit()
        self.assertEqual(self.stored()[0]["pipeline"]["stages"][0][1]["config"]["args"], ["-k", "a|b"])

    def test_prefix_T11_N9(self):
        self.csv()
        self.keys("f")
        self.see("fork", "fork-1", "fromcsv", "東京")
        self.add("sort", "-k name")
        self.see("branch", "sort", "Paris", "fromcsv", "fork-1", absent=("error",))
        self.keys("b", "k", "Enter")
        self.see("main", "fromcsv", "東京", absent=("sort", "error"))
        self.keys("b", "j", "Space")
        self.see("back", "sort", "Paris", "fromcsv")

    def test_scroll_T12(self):
        self.csv()
        self.keys("Tab", "j", "Enter")
        self.see("record2", "Record #?2", "Paris", "price")

    def test_quick_T13_N11(self):
        self.csv()
        self.keys("Tab", "l", "g")
        self.see("grep", "Edit:", "grep", "東京")
        self.keys("Enter")
        self.see("filtered", "1 record", "東京", absent=("Paris", "error"))
        self.keys("u")
        self.see("reverted", "Paris", "東京")
        self.keys("Tab", "l", "c")
        self.see("collate", "Edit:", "collate", "count", absent=("countAll",))
        self.keys("Enter")
        self.see("grouped", "2 records", "Paris", "東京", "count", absent=("error",))

    def test_spotlight_T13_N11(self):
        self.csv()
        self.keys("Tab", "Right", "F")
        self.see("frequencies", "Spotlight", "Paris", "66.7%", "東京")
        self.keys("Enter")
        self.see("grep-paris", "Edit:", "Paris")
        self.keys("Enter")
        self.see("only-paris", "2 records", "Paris", absent=("東京", "error"))

    def test_export_T14_N12(self):
        self.csv()
        self.keys("X", "j")
        self.see("chain", "recs chain", "orders.csv")
        self.start("events.jsonl")
        self.see("json", "東京")
        self.keys("X")
        self.see("identity", "events.jsonl", "cat")

    def test_editor_T15_N13(self):
        self.csv()
        self.keys("v")
        self.see("returned", "editor", "Paris", "fromcsv")
        self.quit()


if __name__ == "__main__":
    tests = unittest.TestSuite(Explorer(n) for n in unittest.defaultTestLoader.getTestCaseNames(Explorer)
                               if re.search(ARGS.filter, n))
    if not tests.countTestCases():
        PARSER.error("no matching tests")
    result = unittest.TextTestRunner(verbosity=2).run(tests)
    raise SystemExit(not result.wasSuccessful())

