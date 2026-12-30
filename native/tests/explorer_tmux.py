#!/usr/bin/env python3
"""Black-box Explorer regression tests. Every gesture goes through a real PTY.

The only inputs are the public binary, files, terminal sizes and tmux keys.
Save every asserted frame (including failures) and a readable keystroke log.
Run from any directory. No user's session, clipboard helper or editor is used.
"""
import argparse
import csv
import json
import os
from pathlib import Path
import re
import shlex
import shutil
import signal
import statistics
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
        forbidden = self.d / "unexpected-runtime"
        forbidden.write_text("#!/bin/sh\necho attempted >> \"$HOME/perl-called\"\nexit 1\n")
        forbidden.chmod(0o700)
        self.env = dict(HOME=tmp.name, TMPDIR=tmp.name, LANG="C.UTF-8",
                        TERM="xterm-256color", SHELL="/bin/sh", PATH=tmp.name + ":" + os.environ["PATH"],
                        RECS_SNIPPET_PERL=str(forbidden), EDITOR="/bin/true", NO_COLOR="1")
        self.live = False
        self.tmux("new-session", "-ds", "keeper", "exec sleep 7200")
        self.addCleanup(self.tmux, "kill-server", check=False)
        self.tmux("set-option", "-g", "status", "off")
        self.tmux("set-option", "-g", "set-clipboard", "off")

    def tearDown(self):
        self.assertFalse((self.d / "perl-called").exists(), "Explorer requested a Perl runtime")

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
        # A tmux server can put its own PATH back before it invokes the shell.
        # Set overrides in the child, after shell startup.
        settings = ["/usr/bin/env", *(f"{k}={v}" for k, v in env.items())] if env else []
        self.tmux("new-session", "-ds", "ui", "-x", str(size[0]), "-y", str(size[1]),
                  "exec " + shlex.join([*settings, "./recs", "explorer", *args]))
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
        # tmux reflows the previous image before Explorer gets SIGWINCH.
        # A full-width separator proves the application repainted too.
        if cols < 38 or rows < 9:
            frame = "Resize to"
        else:
            left = min(max(cols * 35 // 100, 23), 51, cols // 2)
            frame = rf"^(?:─{{{cols}}}|─{{{left}}}┼─{{{cols - left - 1}}})$"
        screen = self.see(f"geometry-{cols}x{rows}", frame)
        self.assertEqual(len(screen.splitlines()), rows)

    def quit(self, key="q"):
        self.keys(key)
        end = time.monotonic() + ARGS.timeout
        while "ui" in self.tmux("list-sessions", "-F", "#{session_name}").splitlines():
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
        self.start("-p", "recs sort -k 'a|b'|recs tocsv -k city,price", "events.jsonl")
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
        self.see("normal", r"Args \[normal\]")
        self.keys("Escape")
        self.see("no-collate", "Paris", absent=(r"recs collate|\d collate|ERROR",))
        self.keys("Tab", "A")
        self.see("before", "Search|Insert Stage|Add Stage")
        self.type("sort")
        self.keys("Enter")
        self.see("draft-sort", "Edit:", "sort")
        self.keys("Escape")
        self.see("normal-sort", r"Args \[normal\]")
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

    def active(self):
        saved = self.stored()
        self.assertTrue(saved, "no recovery point written")
        return max(saved, key=lambda item: item["lastAccessedAt"])

    def active_stages(self):
        p = self.active()["pipeline"]
        ids = dict(p["forks"])[p["activeForkId"]]["stageIds"]
        return [dict(p["stages"])[key] for key in ids]

    def tokens(self):
        result = self.active()
        current = result["pipeline"]["activeInputId"]
        return {i["stageId"]: i.get("token") for i in result["cacheManifest"] if i["inputId"] == current}

    def rerun_cached(self, *navigation):
        """Wait for the last stage to publish a different result file.

        A repaint after r can be identical to the previous frame. Seeing
        the same count alone could let assertions read the old cache or
        the interval between invalidation and commit.
        """
        last = self.active_stages()[-1]["id"]
        original = self.tokens()[last]
        self.assertTrue(original)
        self.keys(*navigation, "r")
        deadline = time.monotonic() + ARGS.timeout
        while self.tokens().get(last) in (None, original):
            if time.monotonic() >= deadline:
                self.fail("Rerun did not replace the final result\n" + self.capture("stale-rerun", self.pane()))
            time.sleep(.035)

    def pipeline(self):
        self.start("-p", "sort -k name | totable", "orders.csv")
        self.see("three", "1 fromcsv.*3 cached", "2 sort.*3 cached", "3 totable.*5L cached", "Paris")

    def test_middle_N7_N8(self):
        self.pipeline()
        original = self.tokens()
        first, second, last = [s["id"] for s in self.active_stages()]
        self.keys("A", "grep", "Enter", "--lang fast '{{price}} >= 7'", "Enter")
        self.see("before", "3 grep.*2 cached", "4 totable.*4L cached", "2 records", "東京")
        self.assertEqual(self.tokens()[first], original[first])
        self.assertEqual(self.tokens()[second], original[second])
        self.assertNotEqual(self.tokens()[last], original[last])
        self.keys("K")
        self.see("up", "2 grep.*2 cached", "3 sort.*2 cached", "4 totable.*4L cached")
        self.assertNotEqual(self.tokens()[second], original[second])
        self.assertEqual(self.tokens()[first], original[first])
        self.keys("J", "Space")
        self.see("disabled", "3 grep.*disabled", "4 totable.*5L cached", "3 records")
        self.keys("Space")
        self.see("enabled", "3 grep.*2 cached", "4 totable.*4L cached")
        self.keys("d")
        self.see("confirm", r"Delete stage 3 \(grep\)")
        self.keys("n")
        self.see("no", "3 grep.*2 cached")
        self.keys("d")
        self.see("ask-again", r"Delete stage 3 \(grep\)")
        self.keys("Escape")
        self.see("no-again", "3 grep.*2 cached")
        self.keys("d", "y")
        self.see("removed", "3 totable.*5L cached", absent=("grep",))
        self.keys("u")
        self.see("undo", "3 grep.*2 cached", "4 totable.*4L cached", "redo 1")
        self.keys("C-r")
        self.see("redo", "3 totable.*5L cached", "redo 0", absent=("grep",))
        self.keys("Home", "a", "grep", "Space", "--lang fast '{{price}} < 5'", "Enter")
        self.see("after", "2 grep.*1 cached", "3 sort.*1 cached", "4 totable.*3L cached", "Paris")
        self.keys("End")
        self.see("tail", "3 lines", "Paris", absent=("東京",))
        self.assertEqual(self.tokens()[first], original[first])

    def test_edit_operation_N7(self):
        self.pipeline()
        original = self.tokens()
        first, second, last = [s["id"] for s in self.active_stages()]
        self.keys("k", "e")
        self.see("args", "Edit: sort", "-k name")
        self.keys("C-o")
        self.see("change", "Search", "recs ")
        self.keys("grep", "Enter")
        self.see("old-args", "Edit: grep", "-k name")
        self.keys("C-u", "--lang fast '{{price}} <= 3'", "Enter")
        self.see("new-op", "2 grep.*1 cached", "3 totable.*3L cached", "Paris", absent=("sort",))
        self.assertEqual(self.tokens()[first], original[first])
        for key in (second, last):
            self.assertNotEqual(self.tokens()[key], original[key])
        self.keys("e", "C-u", "--lang fast '{{price}} > 3'", "Enter")
        self.see("changed-args", "2 grep.*2 cached", "3 totable.*4L cached", "東京")
        self.keys("j")
        self.see("downstream", "4 lines", "東京", "Paris")

    def test_errors_N6_N7(self):
        self.pipeline()
        self.keys("Left", "e", "C-u", "-k 'name", "Enter")
        self.see("unclosed", "Stage 2", "Unclosed quote", "Edit: sort", "-k 'name")
        self.keys("C-u", "--not-a-flag", "Enter")
        self.see("bad-flag", "2 sort.*ERROR", "3 totable.*blocked", "--not-a-flag", "ERROR at")
        self.keys("l")
        self.see("blocked", "3/3", "ERROR at", "sort", absent=("Paris",))
        self.keys("h", "e", "C-u", "-k price=numeric", "Enter")
        self.see("fixed", "sort.*3 cached", "totable.*5L cached", "Paris", absent=("ERROR", "blocked"))
        self.keys("Right")
        s = self.see("sorted", "5 lines", "Paris", "東京")
        self.assertLess(s.index("Paris"), s.index("東京"))
        self.keys("Up", "a", "no-such-operation", "Enter")
        self.see("unknown", "No matching operation")
        self.keys("C-c")
        self.see("cancel", "2 sort", "3 totable", absent=("no-such-operation",))
        self.start("-p", "nosuchstage | totable", "events.jsonl")
        self.see("import-error", "nosuchstage", "ERROR", "blocked")
        self.keys("Home", "e", "C-o", "sort", "Enter", "-k city", "Enter")
        self.see("recovered", "sort.*3 cached", "totable.*5L cached", absent=("nosuchstage", "ERROR"))

    def test_rerun_N8(self):
        self.pipeline()
        original = self.tokens()
        first, second, last = [s["id"] for s in self.active_stages()]
        self.rerun_cached("k")
        self.see("rerun-tail", "2/3", "3 totable.*5L cached")
        self.assertEqual(self.tokens()[first], original[first])
        for key in (second, last):
            self.assertNotEqual(self.tokens()[key], original[key])
        (self.d / "orders.csv").write_text(ORDERS + "Toronto,9\n")
        self.rerun_cached("k")
        self.see("reloaded", "fromcsv.*4 cached", "sort.*4 cached", "totable.*6L cached", "Toronto")
        for key in (first, second, last):
            self.assertNotEqual(self.tokens()[key], original[key])
        self.keys("End")
        self.see("new-tail", "Toronto", "6 lines")

    def test_kill_and_recover_N2_N3(self):
        self.pipeline()
        self.keys("k", "f", "Tab", "j", "Right")
        self.see("at-kill", "fork-1", "2/2", "Paris", "name")
        saved = self.active()
        original = self.tokens()
        pid = int(self.tmux("display-message", "-p", "-t", "ui", "#{pane_pid}"))
        self.log("SIGKILL", pid)
        os.kill(pid, signal.SIGKILL)
        deadline = time.monotonic() + ARGS.timeout
        while "ui" in self.tmux("list-sessions", "-F", "#{session_name}").splitlines():
            self.assertLess(time.monotonic(), deadline, "terminal did not close after SIGKILL")
            time.sleep(.04)
        self.live = False
        self.start("-s", saved["sessionId"])
        self.see("recovered", "fork-1", "2/2", "Paris", "name")
        self.assertEqual(self.tokens(), original)
        now = self.active()
        for k in ["inspector", "focusedPanel", "pipeline", "undoStack"]:
            self.assertEqual(now[k], saved[k])
        self.keys("Enter")
        self.see("same-record", "Record #2", "Paris")
        self.keys("q", "Tab", "b", "Up", "Enter")
        self.see("main", "2/3", "3 totable.*5L cached")
        self.keys("Down")
        self.see("rendered", "5 lines", "東京")
        self.quit("C-c")
        token = self.tokens()[self.active_stages()[-1]["id"]]
        (self.sessions / saved["sessionId"] / "cache" / token).unlink()
        self.start("-s", saved["sessionId"])
        self.see("missing-cache", "5 lines", "Paris", "東京")
        self.assertNotIn(token, self.tokens().values())
        self.quit()
        (self.d / "orders.csv").write_text("name,price\nKiel,8\n")
        self.start("-s", saved["sessionId"])
        self.see("source-changed", "3 lines", "Kiel", "Input changed.*3L cached",
                 absent=("東京", "Paris", "rebuilding"))

    def test_fork_manager_N9(self):
        self.pipeline()
        self.keys("Up", "b", "n", "variant", "Enter")
        self.see("fork", "variant", "2/2", "sort", absent=("totable",))
        self.keys("e", "C-u", "-k price=numeric", "Enter")
        self.see("variant", "price=numeric", "sort.*3 cached")
        self.keys("b", "Up", "Space")
        self.see("main", "2/3", "-k name", "totable", absent=("numeric",))
        self.keys("b", "d")
        self.see("protected", "Keep the main")
        self.keys("Down", "d")
        self.see("confirm", "Delete fork variant")
        self.keys("n")
        self.see("cancel", "Forks", "variant")
        self.keys("Down", "d", "Enter")
        self.see("deleted", "totable", "2/3", absent=("variant",))
        self.keys("u")
        self.see("restored", "variant", "totable")
        self.keys("b", "j", "Enter")
        self.see("intact", "variant", "price=numeric", "3 records")
        self.keys("b", "d", "y")
        self.see("delete-active", "totable", "Paris", absent=("variant",))

    def test_copy_session_T3(self):
        self.csv()
        self.keys("S", "original", "Enter")
        self.see("original", "Saved session original")
        self.keys("S")
        self.see("choices", "Rename", "Save as new")
        self.keys("j", "Enter", "original", "Enter")
        self.see("duplicate", "already in use")
        self.keys("C-u", "copy", "Enter")
        self.see("copy", "Saved session copy", "Paris")
        self.keys("S", "k", "Enter", "C-u", "renamed", "Enter")
        self.see("renamed", "Saved session renamed")
        self.add("totable")
        self.see("independent", "5 lines")
        self.quit()
        self.assertEqual(sorted(x["name"] for x in self.stored()), ["original", "renamed"])
        self.start()
        self.see("picker", "original", "renamed", "recent")
        self.keys("Down", "Up", "j", "Enter")
        self.see("older", "original", "fromcsv", "Paris", absent=("totable",))
        self.quit()
        self.start("orders.csv")
        self.see("again", "original", "renamed", "fresh")
        self.keys("Down", "Enter")
        self.see("newer", "renamed", "totable", "5 lines")

    def test_inputs_N4_N5(self):
        (self.d / "other.csv").write_text("name,price\nLondon,4\nOslo,6\n")
        with (self.d / "big.csv").open("wb") as f:
            f.truncate(120000000)
        self.pipeline()
        original = self.tokens()
        self.keys("i", "d")
        self.see("last", "Inputs", "only input")
        self.keys("a", "big.csv", "Enter")
        self.see("big", "Large file", "big.csv", "selective")
        self.keys("Escape")
        self.see("discard", "Inputs", "orders.csv", absent=("big.csv",))
        self.keys("a", "absent.csv", "Enter")
        self.see("invalid", "absent.csv", "No such file")
        self.keys("C-u", "other.csv", "Enter")
        self.see("other", "other.csv", "sort", "totable", "London", "Oslo", "4 lines", absent=("東京",))
        self.keys("i", "Up", "Space")
        self.see("switch", "orders.csv", "5 lines", "東京")
        self.assertEqual(self.tokens(), original)
        self.keys("i", "j", "k", "Down", "Enter")
        self.see("back", "other.csv", "4 lines", "London")
        self.keys("i", "d")
        self.see("remove-current", "5 lines", "東京")
        self.assertEqual(self.tokens(), original)
        self.keys("u")
        self.see("undo", "other.csv", "London", "4 lines")
        self.keys("i", "Up", "d")
        self.see("remove-other", "other.csv", "4 lines", "undo 2  redo 0")
        self.keys("i")
        self.see("alone", "Inputs", "other.csv", absent=("orders.csv",))
        self.keys("Escape")
        self.see("done", "London", "Oslo")

    def test_welcome_paths(self):
        self.start()
        self.see("welcome", "Welcome")
        self.keys("o")
        self.see("open", "Open file", r"Path \[insert\]")
        self.keys("Escape", "Escape")
        self.see("cancel", "Welcome")
        self.keys("o", "orders.csvv", "BSpace", "Enter")
        self.see("opened", "fromcsv", "東京", "Paris")
        self.quit()
        self.start()
        self.see("recent", "orders.csv")
        self.keys("n")
        self.see("blank", "empty pipeline", "no file", "Inspector", absent=("Welcome",))
        self.keys("i", "a", "orders.csv", "Enter")
        self.see("add", "fromcsv", "東京", "Paris")
        self.quit()
        self.start("orders.csv")
        self.see("same", "fresh", "orders.csv")
        self.keys("End", "Enter")
        self.see("fresh", "fromcsv", "東京", "Paris")
        self.quit()
        self.assertEqual(len(self.stored()), 3)
        self.start("orders.csv")
        self.see("offer", "fresh")
        self.keys("n")
        self.see("fresh-n", "fromcsv", "東京", "Paris")
        self.quit()
        self.start()
        self.see("exit", "Welcome")
        self.quit()

    def test_empty_bad_and_log(self):
        (self.d / "empty.jsonl").touch()
        self.start("empty.jsonl")
        self.see("empty", "0 records", "No records", absent=("ERROR",))
        self.keys("Tab", "Enter")
        self.see("empty-detail", "No record to inspect")
        (self.d / "bad.jsonl").write_text('{"ok": 1}\n\n{"oops":]\n')
        self.start("bad.jsonl")
        self.see("bad", "ERROR at input", "Invalid JSON on line 3", "column")
        (self.d / "bad.jsonl").write_text('{"fixed":"green"}\n')
        self.keys("r")
        self.see("fixed", "1 record", "fixed", "green", absent=("ERROR",))
        (self.d / "server.log").write_text(
            "2026-12-27 INFO GET /index.html 200\n"
            "2026-12-28 WARN GET /old 301\n"
            "2026-12-29 ERROR GET /oops 500\n")
        self.start("server.log")
        self.see("raw", "3 lines", "GET /index", "GET /oops")
        self.add("fromre", r"-k level,path,code '(\w+) GET (\S+) (\d+)$'")
        self.see("parsed", "3 records", "level", "INFO", "WARN", "/oops", "500")
        self.keys("a", "grep", "Enter", "--lang fast '{{code}} >= 300'", "|")
        self.see("pipe", "Add Stage", "position 3")
        self.keys("tocsv", "Enter", "-k path,code", "Enter")
        self.see("incident-report", "3 lines", "path,code", "/old,301", "/oops,500", absent=("index.html",))

    def test_bad_record_location_with_initial_pipeline(self):
        for label, command, invalid, message in [
            ("json", "grep --lang fast '{{id}} > 0'", b'{"id":bad}', "Invalid JSON"),
            ("utf8", "sort -k id", b'{"id":"\xff"}', "UTF-8"),
            ("array", "collate -a count", b'[1]', "Expected a JSON object"),
            ("scalar", "sort -k id", b'42', "Expected a JSON object"),
            ("blank", "grep --lang fast '{{id}} > 0'", b'', "Blank record"),
        ]:
            with self.subTest(input=label):
                file = self.d / f"{label}.jsonl"
                file.write_bytes(b'{"id":1}\n' * 49 + invalid + b'\n')
                self.start("-p", command + " | totable", file.name)
                self.see(label, "ERROR at stage 1", "totable.*blocked", message, r"line 50\b",
                         absent=(r"\bline 1\b", "49 cached", "50 cached"))
                file.write_bytes(b'{"id":3}\n')
                self.keys("Home", "r", "End")
                self.see("fixed-" + label, "totable.*3L cached", absent=("ERROR", "blocked"))

    def test_named_record_error_and_array_reader(self):
        (self.d / "second.jsonl").write_text('{"name":"Mika"}\n[1,2]\n')
        self.start("-p", "sort -k name - second.jsonl | totable", "orders.csv")
        self.see("bad-file", "ERROR at stage 2", "Expected a JSON object", "line 2",
                 "second.jsonl", "totable.*blocked")
        (self.d / "array.json").write_text('[{"name":"Athens"},{"name":"Toronto"}]')
        self.start("-p", "fromjsonarray | totable", "array.json")
        self.see("reader", "fromjsonarray.*2 cached", "4 lines", "Athens", "Toronto")
        self.compare_exports(chain=False)

    def test_auto_readers(self):
        (self.d / "cities.tsv").write_text(ORDERS.replace(",", "\t"))
        self.start("cities.tsv")
        self.see("tsv", "fromcsv", "price", "3 records", "東京")
        self.start("-p", "recs fromcsv --header orders.csv | sort -k name")
        self.see("pasted", "2/2", "fromcsv", "sort", "3 records", "Paris")
        self.start("-p", "sort -k name")
        self.see("no-source", "sort", "No input")
        self.keys("i", "a", "events.jsonl", "Enter")
        self.see("source", "3 records", "東京", "Paris", absent=("ERROR",))

    def test_detail_N10(self):
        self.start("events.jsonl")
        self.see("input", "3 records", "東京")
        self.keys("Enter", "Enter")
        self.see("tree", "Record #1", "who", "tags", "赤", "青")
        self.keys("Down", "j", "Space")
        self.see("closed", "▸ who", absent=("tags", "青"))
        self.keys("Enter", "j", "k", "Down", "y")
        self.see("copied", "tags", "OSC 52")
        self.keys("Right")
        self.see("second", "Record #2", "Paris", "id  2")
        self.keys("l")
        self.see("third", "Record #3", "id  3")
        self.keys("h", "Left")
        self.see("first", "Record #1", "東京", "青")
        self.keys("End", "Up", "Home", "q")
        self.see("return", "row 1/3", "Inspector", "price")
        self.keys("h")
        self.see("last-column", r"Column a\|b")
        self.keys("Left", "Right", "Escape")
        self.see("clear", "row 1/3", absent=("Column a",))
        self.keys("Escape")
        self.see("pipeline", "▸ Pipeline")

    def test_preview_N7(self):
        self.start("events.jsonl")
        self.see("direct", "東京")
        self.keys("a", "Down", "Up")
        self.see("search", "fromapache", "Input sample.*3 rows", "東京")
        self.keys("Tab", "j", "Enter")
        self.see("input-zoom", "Record #2", "Paris")
        self.keys("Right", "Left", "h", "Down", "Down", "Space")
        self.see("folded", "Record #1", "▸ who", absent=("tags",))
        self.keys("Escape", "C-d")
        self.see("docs-down", r"docs [2-9]\d*–")
        self.keys("C-u")
        self.see("docs-up", "docs 1–")
        self.keys("Escape", "sort", "Space", "-k city")
        self.see("preview", "Edit: sort", "Output preview · 3 rows", "Paris")
        self.keys("Tab", "Tab", "Enter")
        self.see("output-zoom", "Record #1", "Paris", "price")
        self.keys("q", "Down", "Up", "j", "k", "End", "Enter")
        self.see("output-end", "Record #3", "東京")
        self.keys("Escape", "Home", "BTab", "Escape", "PageDown")
        self.see("paged", r"docs [2-9]\d*–", "Edit: sort")
        self.keys("PageUp", "C-u", "--not-a-sort-option")
        self.see("error-preview", "Edit: sort", "Unknown|invalid|unrecognized", "Output preview")
        self.keys("Escape", "Escape")
        self.see("cancelled", "empty pipeline", "東京", absent=("Edit:", "not-a-sort", "ERROR"))

    def test_reverse_tab_at_each_panel(self):
        self.csv()
        self.keys("BTab", "j", "l")
        self.see("choose", "▸ Inspector", "Column name", "Paris")
        self.keys("BTab")
        self.see("left", "▸ Pipeline", absent=("Column name",))
        self.keys("Enter")
        self.see("row", "▸ Inspector", "row 2/3", absent=("Column name",))
        self.keys("BTab", "a", "sort", "Enter", "-k name")
        self.see("preview", "Edit: sort", "Output preview · 3 rows")
        self.keys("BTab", "Enter")
        self.see("sorted", "Record #1", "Paris", absent=("東京",))
        self.keys("q", "BTab", "Enter")
        self.see("original", "Record #1", "東京", absent=("Paris",))
        self.keys("q", "BTab", "Enter")
        self.see("applied", "2 sort.*3 cached", "▸ Pipeline")

    def test_external_opt_in(self):
        stage = self.d / "observe"
        stage.write_text('#!/bin/sh\necho run >> calls\ncat\n')
        stage.chmod(0o700)
        self.csv()
        self.keys("a", "C-u", "observe", "Enter")
        self.see("opt-in", "Edit: !observe", r"Ctrl\+E to run")
        self.assertFalse((self.d / "calls").exists())
        self.keys("C-e")
        self.see("sample", "Output preview · 3 rows")
        self.assertEqual((self.d / "calls").read_text(), "run\n")
        self.keys("Enter")
        self.see("done", "!observe.*3 cached", "Paris", "東京")
        self.assertEqual((self.d / "calls").read_text(), "run\nrun\n")
        self.quit()
        saved = self.active()
        self.start("-s", saved["sessionId"])
        self.see("cached", "!observe.*3 cached", "Paris")
        self.quit()
        self.assertEqual((self.d / "calls").read_text(), "run\nrun\n")
        token = self.tokens()[self.active_stages()[-1]["id"]]
        (self.sessions / saved["sessionId"] / "cache" / token).unlink()
        self.start("-s", saved["sessionId"])
        self.see("no-auto-run", "press r", "observe", "stale")
        self.assertEqual((self.d / "calls").read_text(), "run\nrun\n")
        self.keys("r")
        self.see("explicit", "!observe.*3 cached", "東京")
        self.assertEqual((self.d / "calls").read_text(), "run\nrun\nrun\n")

    def test_slow_N6(self):
        stage = self.d / "wait-data"
        stage.write_text('#!/bin/sh\necho $$ > child\nwhile ! test -f ready; do sleep .05; done\ncat\n')
        stage.chmod(0o700)
        self.start("-p", "!wait-data | sort -k name | totable", "orders.csv")
        self.see("slow", "wait-data.*running", "sort.*stale", "totable.*stale")
        self.keys("Home", "?")
        self.see("responsive", "Keyboard Help", timeout=3)
        self.keys("Escape")
        self.see("upstream", "fromcsv.*3 cached", "東京", "running")
        self.keys("l")
        self.see("running", "Running", "Esc cancels", absent=("東京",))
        child = int(self.wait_file("child"))
        self.keys("Escape")
        self.see("stopped", "Cancelled", "wait-data.*stale")
        with self.assertRaises(ProcessLookupError):
            os.kill(child, 0)
        self.keys("r")
        self.see("restart", "wait-data.*running")
        (self.d / "ready").touch()
        self.see("result", "wait-data.*3 cached", "sort.*3 cached", "totable.*5L cached", "Paris")
        (self.d / "ready").unlink()
        self.keys("r")
        self.see("again", "wait-data.*running", "sort.*stale", "totable.*stale", absent=("Paris",))
        self.keys("e", "C-o", "grep", "Enter", "--lang fast '{{price}} > 9'", "Enter")
        self.see("replace-running", "grep.*1 cached", "totable.*3L cached", "東京", absent=("Paris", "wait-data"))

    def test_spotlight_actions_N11(self):
        self.csv()
        self.keys("Tab", "l", "l", "F")
        self.see("numeric", "price", "3 unique", "Min 3", r"Mean 6\.667", "Median 7", "Max 10")
        self.keys("Down", "Up", "j", "k", "s")
        self.see("sort", "Edit: sort", "-k price")
        self.keys("C-c")
        self.see("column", "Column price")
        self.keys("F")
        self.see("numeric-again", "3 unique", "Min 3")
        self.keys("c")
        self.see("collate", "Edit: collate", "-k price")
        self.keys("Escape", "Escape", "h", "F")
        self.see("cities", "2 unique", "66.7%")
        self.keys("Escape", "s")
        self.see("sort-name", "Edit: sort", "-k name")
        self.keys("Enter")
        s = self.see("ordered", "sort.*3 cached", "東京", "Paris")
        self.assertLess(s.index("Paris"), s.index("東京"))

    def test_v1_session_import_T2_T11(self):
        # Actual TS session from the interactive audit. The empty TS fork
        # is rooted at fromcsv, whose JSONL cache has no native page index.
        src = ROOT / "native/tests/fixtures/explorer-v1"
        info = json.loads((src / "session.json").read_text())
        dest = self.sessions / info["sessionId"]
        shutil.copytree(src, dest)
        (self.d / "orders.csv").write_text("name,price\n東京,10\nParis,3\n")
        self.start("--session", info["sessionId"])
        self.see("v1", "tokyo", "fork-1", "2 records", "東京", "Paris")
        self.keys("b", "j", "Enter")
        self.see("inherited", r"\[fork-1\]", "1 fromcsv", "2 records", "東京")
        self.add("sort", "-k name")
        s = self.see("sorted", "2 sort.*2 cached", "東京", "Paris")
        self.assertLess(s.index("Paris"), s.index("東京"))
        self.quit()
        self.start("-s", "tokyo")
        self.see("resume", r"\[fork-1\]", "sort", "2 records")
        self.keys("u")
        self.see("undo", "fromcsv", "2 records", absent=("sort",))

    @staticmethod
    def make_large(path, mib):
        # Write the bytes. A sparse hole never exercises JSON parsing.
        prefix = b'{"key":"first","payload":"'
        suffix = b'"}\n'
        row = prefix + b"x" * (4096 - len(prefix) - len(suffix)) + suffix
        chunk = row * 256
        with path.open("wb") as f:
            for _ in range(mib - 1):
                f.write(chunk)
            f.write(row * 255 + row.replace(b"first", b"final"))
        assert path.stat().st_size == mib * 1024**2

    @unittest.skipUnless(ARGS.large, "use --large for the 1 GiB responsiveness test")
    def test_gibibyte_T6_N5(self):
        path = self.d / "large.ndjson"
        self.make_large(path, 1024)
        self.start(str(path))
        self.see("large", "Large file warning", "1024.0 MiB", "rows", "Cache all", "No caching")
        started = time.monotonic()
        self.keys("Enter")
        self.see("first-screen", "first", "payload", r"indexing [0-9]+%|262144 cached", timeout=6)
        self.log("seconds to first records", round(time.monotonic() - started, 3))
        then = time.monotonic()
        self.keys("Tab", "PageDown", "?")
        self.see("keys-while-reading", "Keyboard Help", timeout=3)
        self.log("seconds to help", round(time.monotonic() - then, 3))
        self.resize(140, 43)
        # End can arrive while the sparse index only has its first page.
        # Honor it when the last row is known, even after a resize.
        self.keys("Escape", "End")
        self.see("complete", "262144 records", "cached", "final", "262144/262144", timeout=180)
        self.log("seconds to index", round(time.monotonic() - started, 3))
        pid = self.tmux("display-message", "-p", "-t", "ui", "#{pane_pid}").strip()
        proc = Path("/proc") / pid / "status"
        if proc.exists():
            peak = int(re.search(r"VmHWM:\s*(\d+)", proc.read_text()).group(1))
            self.log("peak KiB", peak)
            self.assertLess(peak, 256 * 1024)
        self.keys("Home")
        self.see("home", "1/262144", "first", absent=("final",))
        self.keys("End")
        self.see("last", "final", "262144/262144", timeout=4)
        self.quit()
        saved = self.active()
        self.assertEqual(len(saved["cacheManifest"][0]["offsets"]), 1024)
        started = time.monotonic()
        self.start("-s", saved["sessionId"])
        self.see("resume-end", "final", "262144/262144", timeout=5)
        self.log("seconds to resume", round(time.monotonic() - started, 3))
        self.keys("Home")
        self.see("first-again", "1/262144", "first")

    @unittest.skipUnless(ARGS.large, "use --large to exercise all large input policies")
    def test_cache_policy_N5(self):
        self.make_large(self.d / "policy.jsonl", 101)
        # Trim the stream upstream of two further stages. The source size
        # triggers the policy selector without creating giant stage files.
        self.start("-p", "!head -n 3 | sort -k key | tocsv -k key", "policy.jsonl")
        self.see("choose", "notice", "101.0 MiB")
        self.keys("Down", "Enter")
        self.see("selective", "head.*ready", "sort.*ready", "tocsv.*ready", "4 lines", "first")
        self.keys("Up", "p")
        self.see("pinned", "Pinned stage", "sort.*cached")
        self.assertEqual(len(self.tokens()), 1)
        self.keys("p")
        self.see("unpinned", "Unpinned", "sort.*ready")
        self.assertEqual(self.tokens(), {})
        self.keys("p")
        self.see("pinned-again", "sort.*cached", "Pinned")
        original = self.tokens()
        self.quit()
        saved = self.active()
        self.assertEqual(saved["cacheConfig"]["cachePolicy"], "selective")
        self.start("-s", saved["sessionId"])
        self.see("resume", "sort.*cached", "3 records", "first")
        self.assertEqual(self.tokens(), original)
        self.quit()
        self.start("-p", "!head -n 2 | tocsv -k key", "policy.jsonl")
        self.see("choose-again", "No caching")
        self.keys("j", "j", "k", "Down", "Enter")
        self.see("none", "head.*ready", "tocsv.*ready", "3 lines", "first")
        self.assertEqual(self.active()["cacheConfig"]["cachePolicy"], "none")
        self.assertEqual(self.tokens(), {})
        self.keys("Up")
        self.see("revisit", "2 records", "first", "ready")
        self.quit()
        saved = self.active()
        self.assertEqual(list((self.sessions / saved["sessionId"] / "cache").glob("data-*")), [])

    def test_vim_insert_controls(self):
        self.csv()
        self.keys("S", "two words", "M-b")
        self.see("back-word", "two ▏words")
        self.keys("M-f")
        self.see("forward-word", "two words▏")
        self.keys("C-w")
        self.see("erase-word", r"two ▏$", absent=("words",))
        self.keys("C-u", "acbd", "Left", "C-t")
        self.see("transpose", "abc▏d")
        self.keys("Right", "C-h", "Delete")
        self.see("erase-behind", "ab▏")
        self.keys("C-a", "C-d")
        self.see("erase-ahead", "▏b")
        self.keys("C-e", "anana", "Left", "C-k")
        self.see("kill", "banan▏")
        self.keys("C-l", "a", "Left", "BSpace")
        self.see("redrawn", "bana▏a")
        self.keys("C-u")
        self.type("東🌷京")
        self.keys("Left", "BSpace")
        self.see("unicode", "東▏京", absent=("🌷",))
        self.keys("Enter")
        self.see("name", "Saved session 東京")
        self.assertEqual(self.active()["name"], "東京")

    def test_vim_normal_motions(self):
        self.csv()
        self.keys("S", "abc-def GHI jkl", "Escape", "0")
        self.see("normal", r"\[normal\] ▏abc-def GHI jkl")
        self.keys("l", "Right", "Left", "h", "w")
        self.see("small-word", "abc▏-def")
        self.keys("W")
        self.see("big-word", "abc-def ▏GHI")
        self.keys("B", "e")
        self.see("end-word", "ab▏c-def")
        self.keys("$", "b")
        self.see("begin", "GHI ▏jkl")
        self.keys("g", "e")
        self.see("prev-end", "GH▏I jkl")
        self.keys("g", "i")
        self.see("insert-again", r"\[insert\].*jkl▏")
        self.keys("Escape", "0", "~", "r", "B", "l", "x")
        self.see("case-replace-delete", "AB▏-def")
        self.keys("s", "_", "Escape", "a", "+", "Escape", "i", "X")
        self.see("substitute", r"AB_X▏\+def")
        self.keys("Escape", "I", "=", "Escape", "A", "=")
        self.see("both-ends", r"=AB_X\+def GHI jkl=▏")
        self.keys("Escape", "S", "one two three", "Escape", "0", "d", "w")
        self.see("delete-word", "▏two three")
        self.keys("c", "e", "2")
        self.see("change-word", "2▏ three")
        self.keys("Escape", "w", "D")
        self.see("delete-tail", r"2▏ $|2▏$", absent=("three",))
        self.keys("0", "C", "new", "Escape", "d", "d")
        self.see("delete-line", r"Name \[normal\] ▏$", absent=("new",))
        self.keys("c", "c", "new name", "Escape", "d", "Escape")
        self.see("cancel-operator", "new nam▏e")
        self.keys("Escape")
        self.see("cancel-dialog", "fromcsv", "Paris", absent=("new name",))

    def test_vim_find_and_change(self):
        self.csv()
        self.keys("S", "a-b-c-d", "Escape", "0", "f", "-")
        self.see("find", "a▏-b-c-d")
        self.keys("\\;")
        self.see("repeat", "a-b▏-c-d")
        self.keys(",")
        self.see("reverse", "a▏-b-c-d")
        self.keys("t", "c")
        self.see("til", "a-b▏-c-d")
        self.keys("$")
        self.see("end-of-name", "a-b-c-▏d")
        self.keys("T", "b")
        self.see("back-til", "a-b▏-c-d")
        self.keys("F", "-")
        self.see("back-find", "a▏-b-c-d")
        self.keys("0", "d", "t", "b")
        self.see("delete-til", "▏b-c-d")
        self.keys("c", "f", "-", "B")
        self.see("change-find", "B▏c-d")
        self.keys("Escape", "$", "d", "T", "B")
        self.see("back-delete", "B▏d")
        self.keys("c", "F", "B", "finish")
        self.see("back-change", "finish▏d")

    def test_paste_T9_T10(self):
        self.start("events.jsonl")
        self.see("direct", "東京")
        self.keys("a", "sort", "Enter")
        self.see("args", "Edit: sort")
        value = "-k 'a|b'"
        self.tmux("set-buffer", "--", value)
        self.tmux("paste-buffer", "-pt", "ui")
        self.see("paste", re.escape(value), "Edit: sort")
        self.keys("Enter")
        self.see("applied", "sort.*3 cached", "Paris")
        self.assertEqual(self.active_stages()[0]["config"]["args"], ["-k", "a|b"])

    def test_wide_and_unicode_T7_N10(self):
        obj = {"name": "東京札幌", "count": 123, "accent": "e\u0301té", "padding": "a" * 120 + "END-CELL"}
        obj.update({f"field_{i:03}": f"value-{i:03}" for i in range(80)})
        (self.d / "wide.jsonl").write_text(jsonlines([obj]))
        self.start("wide.jsonl")
        self.see("wide", "東京札幌", "123", "e\u0301té", "table")
        self.keys("Tab", "h")
        self.see("last-column", "Column field_079", "value-079")
        self.keys("Escape", "]")
        self.see("pan", r"x\+16", "padding", absent=("東京",))
        self.keys("[", "t")
        self.see("pretty", "prettyprint", "東京札幌")
        self.keys("PageDown")
        self.see("pretty-page", "field_02", absent=("東京",))
        self.keys("End")
        self.see("pretty-end", "value-079")
        self.keys("Home", "t")
        self.see("json", "· json", '"name"', "東京札幌")
        self.keys(*(["]"] * 10))
        self.see("long-cell", "END-CELL")
        self.keys("Left", "Right", "h", "l", "Home", "t")
        self.see("schema", "schema", "Filled", "100%", "string", "count")
        self.keys("End")
        self.see("last-field", "field_079", "field 84/84")
        self.keys("PageUp", "Up", "Down")
        self.see("schema-page", "field 67/84", "field_062")
        self.keys("Home", "t")
        self.see("table", "table", "東京札幌", "123")
        for cols, rows in [(170, 49), (42, 12), (30, 6), (92, 27), (80, 24)]:
            self.resize(cols, rows)
            pattern = "Resize to" if rows < 9 else "Inspector"
            s = self.see(f"size-{cols}", pattern)
            self.assertEqual(len(s.splitlines()), rows)
        self.keys("Tab", "C-l")
        self.see("refresh", "▸ Pipeline", "東京札幌", "123", "e\u0301té", absent=("Resize", "field_079"))

    def test_text_and_scroll_N10(self):
        content = [f"line-{i:03} " + "好" * 60 + "TAIL" for i in range(120)]
        (self.d / "wide.log").write_text("\n".join(content) + "\n")
        self.start("wide.log")
        self.see("raw", "120 lines", "line-000", "好")
        self.keys("Tab", "j", "Down", "Up", "k", "PageDown")
        self.see("page", "line 18/120", "line-017", absent=("line-000",))
        self.keys("PageUp", "End")
        self.see("end", "line 120/120", "line-119")
        self.keys("]", "]", "]", "]", "]", "]")
        self.see("far-right", "TAIL", absent=("line-119",))
        self.keys("[", "[", "Left", "Right", "Home", "Enter")
        self.see("full-line", "Line #1", "line-000")
        self.keys(*(["]"] * 8))
        self.see("pan-record", "TAIL")
        self.keys("q", "t")
        self.see("explain-text", "Rendered text")

    def test_formatters_N6(self):
        for cmd, patterns in [
            ("totable", ("name", "price", "-----", "5 lines")),
            ("tocsv -k name,price", ("name,price", "Paris,3", "4 lines")),
            ("toprettyprint", ('name = "Paris"', "price = ", "----")),
            ("tochart -k price --label-key name --width 35 --title Orders --no-color", ("Orders", "Paris", "█")),
        ]:
            with self.subTest(cmd=cmd):
                op = cmd.split()[0]
                self.start("-p", cmd, "orders.csv")
                self.see(op, "· text", "東京", *patterns, absent=("ERROR", "0 records"))
                self.keys("k")
                self.see(op + "-up", "fromcsv · 3 records", "東京", "Paris")
                self.keys("j")
                self.see(op + "-down", "· text", "東京", *patterns)
                self.quit()
                saved = self.active()
                self.start("-s", saved["sessionId"])
                self.see(op + "-restore", "· text", "東京", *patterns, "cached")
                self.quit()

    def test_help_navigation(self):
        self.csv()
        self.keys("?", "j", "Down", "Up", "k", "PageDown")
        self.see("last", "Ctrl\\+L", "Refresh the terminal")
        self.keys("PageUp", "Home")
        self.see("first", "Move between stages")
        self.keys("?")
        self.see("toggle", "fromcsv", "Paris")
        self.keys("?")
        self.see("opened-again", "Keyboard Help", "Move between stages")
        self.keys("Escape")
        self.see("esc", "fromcsv", "Paris")
        self.keys("d", "Enter")
        self.see("delete-enter", "empty pipeline", "4 lines")
        self.keys("u")
        self.see("undo-delete", "fromcsv", "3 records")

    def copied(self, label, *keys):
        # This tmux server has only detached sessions and no system clipboard.
        # Capture the actual OSC 52 payload, including characters outside the pane.
        self.tmux("set-option", "-g", "set-clipboard", "on")
        self.tmux("delete-buffer", check=False)
        self.keys(*keys)
        end = time.monotonic() + ARGS.timeout
        while time.monotonic() < end:
            payload = self.tmux("show-buffer", check=False)
            if payload:
                self.see(label, "Sent copy request")
                return self.capture(label + "-buffer", payload)
            time.sleep(.03)
        self.fail("Missing clipboard request\n" + self.capture("clipboard-failed", self.pane()))

    def run_export(self, cmd, timeout=30):
        result = subprocess.run(["bash", "-o", "pipefail", "-c", cmd], cwd=self.d, env=self.env,
                                stdin=subprocess.DEVNULL, capture_output=True, timeout=timeout)
        self.assertEqual(result.returncode, 0, (cmd, result.stderr[:500]))
        return result.stdout

    def compare_exports(self, chain=True):
        saved = self.active()
        if self.active_stages():
            last = self.active_stages()[-1]["id"]
            expected = (self.sessions / saved["sessionId"] / "cache" / self.tokens()[last]).read_bytes()
        else:
            p = saved["pipeline"]
            expected = Path(dict(p["inputs"])[p["activeInputId"]]["source"]["path"]).read_bytes()
        script = self.copied("script", "x")
        self.assertTrue(script.startswith("#!/usr/bin/env bash\n"))
        self.assertEqual(self.run_export(script), expected)
        one = self.copied("one", "c")
        self.assertNotIn("\n", one)
        self.assertEqual(self.run_export(one), expected)
        self.keys("X", "x", "X")
        self.see("save", "› Save pipe script to file")
        self.keys("Enter")
        self.see("saved", "Saved to")
        path, = self.d.glob("recs-pipeline-*.sh")
        self.assertEqual(path.read_text(), script)
        self.assertEqual(self.run_export('bash "$PWD/' + path.name + '"'), expected)
        path.unlink()
        if chain:
            cmd = self.copied("chain", "X", "j", "Enter")
            self.assertEqual(self.run_export(cmd), expected)
        else:
            self.keys("X", "Down")
            self.see("unsupported", "Use the pipe script")
            self.keys("Escape")
        return script

    def test_export_roundtrip_T14_N12(self):
        name = "Sam's orders $(touch should-not-run).csv"
        (self.d / name).write_text(ORDERS)
        self.start("-p", "sort -k name | grep --lang fast '{{price}} > 4' | tocsv -k name,price", name)
        self.see("ready", "tocsv.*3L cached", "Paris,7", "東京")
        self.compare_exports()
        self.assertFalse((self.d / "should-not-run").exists())
        self.keys("k", "Space", "f")
        self.see("disabled-fork", "fork-1", "3/3", "disabled", "3 records")
        script = self.compare_exports()
        self.assertNotIn("grep", script)
        self.assertNotIn("tocsv", script)
        self.assertIn("fromcsv", script)

    def test_export_script_N12(self):
        self.start("events.jsonl")
        self.see("raw", "東京")
        self.assertIn("cat --", self.compare_exports())
        self.keys("a", "!head", "Enter", "-n 2", "Enter")
        self.see("external", "head.*2 cached", "Paris")
        self.assertIn("head -n 2", self.compare_exports(chain=False))
        self.start("-p", "tochart -k price --width 35 --label-key name --no-color", "orders.csv")
        self.see("chart", "tochart.*cached", "Paris")
        self.compare_exports(chain=False)

    @unittest.skipUnless(shutil.which("node"), "the explicit JS snippet needs Node")
    def test_export_js_N12(self):
        self.start("-p", """grep 'r.get("price") >= 7' | sort -k price=numeric""", "events.jsonl")
        self.see("result", "2 records", "Paris", "東京")
        self.assertIn("grep --lang js", self.compare_exports())

    def test_clipboard_detail(self):
        self.start("events.jsonl")
        self.see("input", "東京")
        self.keys("Tab", "Enter")
        self.see("detail", "Record #1")
        self.assertEqual(self.copied("city", "y"), "東京")
        self.assertEqual(self.copied("price", "j", "y"), "10")
        self.assertEqual(json.loads(self.copied("nested", "j", "y")), EVENTS[0]["who"])

    def test_xml_reader(self):
        (self.d / "cities.xml").write_text(
            '<?xml version="1.0"?>\n<!-- a catalog -->\n<cities>'
            '<city name="Tokyo" /><city name="Paris" /></cities>\n')
        self.start("cities.xml")
        self.see("xml", "fromxml", "--element city", "2 records", "Tokyo", "Paris")
        self.compare_exports(chain=False)

    def test_no_interpreters(self):
        # The tmux server still has its normal PATH. The app and all stages
        # have only the standalone recs executable.
        self.start("orders.csv", env=dict(PATH=str(self.d)))
        self.see("input", "fromcsv", "東京")
        self.keys("Tab", "j", "l", "g")
        self.see("draft", "--lang fast", "Paris")
        self.keys("Enter")
        self.see("filtered", "2 records", "Paris")
        self.keys("Tab", "l", "c", "Enter")
        self.see("grouped", "1 record", "count", "Paris", absent=("ERROR",))
        self.keys("a", "totable", "Enter", "Enter")
        self.see("table", "3 lines", "count", "Paris", absent=("ERROR",))

    def test_missing_metadata(self):
        self.pipeline()
        self.keys("S", "recovered", "Enter")
        self.see("name", "Saved session recovered")
        self.quit()
        key = self.active()["sessionId"]
        meta = self.sessions / key / "meta.json"
        meta.unlink()  # interrupted between publishing the session and metadata
        self.start()
        self.see("recovered", "Recent sessions", "recovered", "fromcsv", "totable")
        self.keys("Enter")
        self.see("output", "5 lines", "Paris")
        self.quit()
        self.assertEqual(json.loads(meta.read_text())["sessionId"], key)

    def test_no_implicit_external(self):
        stage = self.d / "counter"
        stage.write_text('#!/bin/sh\necho run >> calls\ncat\n')
        stage.chmod(0o700)
        self.start("-p", "!counter | totable", "orders.csv")
        self.see("completed", "5 lines", "Paris")
        self.quit()
        saved = self.active()
        for token in self.tokens().values():
            (self.sessions / saved["sessionId"] / "cache" / token).unlink()
        self.start("-s", saved["sessionId"])
        self.see("prompt", "press r", "counter.*stale")
        self.keys("Home")
        self.see("reader", "1/3", "press r", "fromcsv")
        self.keys("j")
        self.see("command", "2/3", "press r", "counter.*stale")
        self.keys("End", "?", "Escape")
        self.see("still-deferred", "3/3", "press r", "counter.*stale")
        self.assertEqual((self.d / "calls").read_text(), "run\n")
        self.keys("r")
        self.see("ran", "5 lines", "Paris")
        self.assertEqual((self.d / "calls").read_text(), "run\nrun\n")

    def test_picked_operation_survives_preview(self):
        self.csv()
        # The list starts fromapache, fromatomfeed, fromarchive, fromcsv.
        self.keys("a", "Down", "Down", "Down")
        self.see("chosen", "› in  fromcsv", "Input sample.*3 rows")
        self.keys("Tab", "Enter")
        self.see("zoom", "Record #1")
        self.keys("Escape", "Escape")
        self.see("still-chosen", "› in  fromcsv")
        self.keys("Enter")
        self.see("correct", "Edit: fromcsv")
        self.keys("Escape", "Escape", "?", "Escape", "b")
        self.see("forks", "Forks", "main", absent=("Keyboard Help",))

    def test_long_arguments_and_export(self):
        self.start("-p", " | ".join(["sort -k price=numeric"] * 22 + ["tocsv -k city,price"]), "events.jsonl")
        self.see("tail", "23/23", "4 lines", "Paris", timeout=35)
        self.keys("Home")
        self.see("first", "1/23", "1 sort")
        self.keys("PageDown")
        self.see("page", "10/23")
        self.keys("PageUp", "e", "C-u")
        self.type("-k " + "a" * 115 + "last")
        self.see("tail-of-arg", r"\[insert\] …", "last▏")
        self.keys("C-a")
        self.see("head-of-arg", r"▏-k a+…", absent=("last",))
        self.keys("Escape", "Escape", "X")
        self.see("top", "Copy pipe script", "#!/usr/bin/env bash", "PgUp/PgDn", absent=("tocsv",))
        self.keys("PageDown", "PageDown")
        self.see("bottom", "tocsv -k city,price", absent=("#!/usr/bin/env bash",))
        self.keys("PageUp", "PageUp")
        self.see("top-again", "#!/usr/bin/env bash")
        self.keys("Escape", "End")
        self.see("finish", "23/23", "4 lines", "Paris")

    def test_walkthrough(self):
        shutil.copy(ROOT / "docs/explorer/orders.csv", self.d / "orders.csv")
        self.start("orders.csv")
        self.see("orders-input", "8 records", "東京", "Boston", "Paris", "Montréal")
        self.keys("Tab", "j", "Enter")
        self.see("orders-detail", "Record #2", "returned")
        self.keys("Left", "Right", "Escape", "Home", "h", "F")
        self.see("orders-spotlight", "paid", "62.5%", "returned", "pending")
        self.keys("Enter")
        self.see("orders-filter", "Edit: grep", "Output preview · 5 rows", "paid")
        self.keys("Enter")
        self.see("orders-paid", "5 records", "paid", absent=("pending", "returned"))
        self.add("totable")
        self.see("orders-before", "7 lines", "東京", "Paris")
        self.add("sort", "-k amount=-n", key="A")
        self.see("orders-sort", "3 sort.*5 cached", "4 totable.*7L cached", "82", "Paris")
        self.keys("j")
        s = self.see("orders-table", "7 lines", "Paris", "Boston", "東京")
        amounts = re.findall(r"│\s+(\d+)\s+\S+\s+\d+\s+paid", s)
        self.assertEqual(amounts, ["82", "60", "44", "35", "27"])
        self.keys("k", "e", "C-u", "--not-a-flag", "Enter")
        self.see("orders-error", "3 sort.*ERROR", "4 totable.*blocked", "ERROR at stage 3")
        self.keys("e", "C-u", "-k amount=-n", "Enter")
        self.see("orders-fix", "sort.*5 cached", "totable.*7L cached")
        self.keys("S", "paid orders", "Enter", "j")
        self.see("orders-name", "paid orders", "7 lines", "82")
        self.quit()
        self.start("-s", "paid orders")
        self.see("orders-resume", "paid orders", "7 lines", "4/4", "cached")
        self.compare_exports()
        self.keys("k", "k", "f")
        self.see("orders-fork", "fork-1", "5 records", "2/2")
        self.add("collate", "-k city -a count")
        self.see("orders-grouped", "4 records", "count", "Paris")
        self.keys("b", "Up", "Enter", "End")
        self.see("orders-main", "7 lines", "4/4", "82")

    def wait_file(self, name, expected=None):
        path = self.d / name
        end = time.monotonic() + ARGS.timeout
        while time.monotonic() < end:
            if path.exists() and path.stat().st_size:
                data = path.read_text()
                if expected is None or data == expected:
                    return data
            time.sleep(.04)
        self.fail(f"{name} not written\n{self.capture('missing-file', self.pane())}")

    @unittest.skipUnless(Path("/proc/self/exe").exists(), "Linux process lifecycle")
    def test_terminal_killed_with_running_child(self):
        program = self.d / "waiting"
        program.write_text('#!/bin/sh\necho $$ > active-pid\necho partial\n'
                           'while test -f running; do sleep .05; done\n')
        program.chmod(0o700)
        flag = self.d / "running"
        flag.touch()
        self.addCleanup(flag.unlink, missing_ok=True)
        self.start("-p", "!waiting | totable", "orders.csv")
        self.see("working", "fromcsv.*cached", "waiting.*running", "totable.*stale")
        child = int(self.wait_file("active-pid"))
        recovery = self.active()
        parent = int(self.tmux("display-message", "-p", "-t", "ui", "#{pane_pid}"))
        os.kill(parent, signal.SIGKILL)
        self.log("SIGKILL", parent)
        until = time.monotonic() + 4
        while time.monotonic() < until:
            try:
                state = Path(f"/proc/{child}/stat").read_text().split(") ")[1].split()[0]
            except (FileNotFoundError, ProcessLookupError):
                # Linux reports ENOENT if /proc lost the entry before open,
                # ESRCH if the process exits between open and read.
                break
            if state == "Z":
                break
            time.sleep(.05)
        else:
            self.fail("Stage process outlived the killed Explorer")
        self.start("-s", recovery["sessionId"])
        self.see("recovered", "fromcsv.*cached", "waiting.*stale", "press r")
        cache = self.sessions / recovery["sessionId"] / "cache"
        self.assertEqual({p.name for p in cache.glob("data-*.jsonl")}, set(self.tokens().values()))

    @unittest.skipUnless(Path("/proc/self/exe").exists(), "Linux executable replacement")
    def test_replaced_executable(self):
        (self.d / "recs").unlink()
        shutil.copy2(BINARY, self.d / "recs")
        self.csv()
        # A package update replaces the executable under a long-lived TUI.
        (self.d / "recs").unlink()
        self.keys("a", "sort", "Enter", "-k name", "Enter")
        self.see("still-works", "sort.*3 cached", "東京", "Paris", absent=("ERROR",))

    def test_preview_after_slow_predecessor(self):
        gate = self.d / "delayed"
        gate.write_text('#!/bin/sh\nwhile ! test -f ready; do sleep .05; done\ncat\n')
        gate.chmod(0o700)
        self.csv()
        self.keys("a", "!delayed", "Enter", "|", "sort", "Enter", "-k name")
        self.see("wait", "Edit: sort", "Waiting for stage 2")
        (self.d / "ready").touch()
        self.see("refreshed", "Output preview · 3 rows", "Paris", absent=("Waiting",))
        self.keys("Enter")
        self.see("complete", "sort.*3 cached", "Paris")

    def test_rapid_preview_and_cancel(self):
        self.csv()
        self.keys("a", "grep", "Enter", "--lang fast '{{price}} > 9'")
        self.see("first", "Output preview · 1 row", "東京")
        self.keys("C-u", "--lang fast '{{price}} < 4'", "C-u", "--lang fast '{{price}} < 10'")
        self.see("last", "Output preview · 2 rows", "price.*10")
        self.keys("Tab", "Tab", "Enter")
        self.see("last-zoom", "Record #1 of 2", "Paris", absent=("東京",))
        self.keys("Escape", "Escape", "C-c")
        self.see("cancel", "3 records", "東京", absent=("grep",))
        self.keys("a", "grep", "Enter", "--lang fast '{{price}} > 5'", "|", "sort", "Enter", "-k name")
        self.see("piped-preview", "Edit: sort", "Output preview · 2 rows")
        self.keys("C-c")
        self.see("previous-only", "2 grep", "2 records", absent=("sort",))

    def test_spotlight_high_cardinality(self):
        rows = [{"value": f"label-{i:03}", "id": i} for i in range(80)]
        (self.d / "labels.jsonl").write_text(jsonlines(rows))
        self.start("labels.jsonl")
        self.see("loaded", "80 records", "label-000")
        self.keys("Tab", "l", "F")
        self.see("list", "80 unique", "label-000")
        self.keys("End")
        self.see("last", "›.*label-079")
        self.keys("Enter", "Enter")
        self.see("filtered", "grep.*1 cached", "label-079", absent=("label-000",))

    def test_quick_special_values(self):
        rows = [{"note": "x \" | ' $", "ok": True, "n": None},
                {"note": "different", "ok": False, "n": 0}]
        (self.d / "types.jsonl").write_text(jsonlines(rows))
        self.start("types.jsonl")
        self.see("loaded", "2 records", "different")
        for n, label in enumerate(("note", "ok", "n"), 1):
            with self.subTest(field=label):
                self.keys("Tab", *(["l"] * n), "g")
                op = "grep" if label == "note" else "explorer"
                self.see("draft-" + label, f"Edit: {op}")
                self.keys("Enter")
                self.see("value-" + label, f"{op}.*1 cached", "true", absent=("different", "ERROR"))
                self.keys("u")
                self.see("reset-" + label, "2 records", "different", "▸ Pipeline")

    def test_script_exit_and_stderr(self):
        cmd = self.d / "problem"
        cmd.write_text("#!/bin/sh\nprintf 'bad request\\033[2J at row 3\\n' >&2\nexit 9\n")
        cmd.chmod(0o700)
        self.start("-p", "!problem | totable", "orders.csv")
        self.see("error", "ERROR at stage 2", "bad request at row 3", "blocked")
        self.keys("k", "Space")
        self.see("disabled", "problem.*disabled", "totable.*5L cached", "Paris", absent=("ERROR",))
        self.keys("Space")
        self.see("failed-again", "ERROR at stage 2", "bad request")
        self.keys("d", "y")
        self.see("removed", "totable.*5L cached", "東京", absent=("problem", "ERROR"))

    def test_clean_and_list(self):
        self.csv()
        self.quit()
        saved = self.active()
        path = self.sessions / saved["sessionId"]
        meta = json.loads((path / "meta.json").read_text())
        meta["lastAccessedAt"] = 1
        (path / "meta.json").write_text(json.dumps(meta))
        self.start("events.jsonl")
        self.see("keep", "3 records", "東京")
        self.quit()
        cleaned = subprocess.check_output(["./recs", "explorer", "--clean"], cwd=self.d, env=self.env, text=True)
        self.capture("clean", cleaned)
        self.assertIn("Removed 1 session", cleaned)
        self.assertFalse(path.exists())
        self.assertEqual(len(self.stored()), 1)
        self.assertEqual((self.d / "orders.csv").read_text(), ORDERS)

    def test_quick_nested_without_runtime(self):
        rows = [{"payload": {"name": "東京"}, "a/b": "x"},
                {"payload": {"name": "Paris"}, "a/b": "y"}]
        (self.d / "nested.jsonl").write_text(jsonlines(rows))
        self.start("nested.jsonl", env=dict(PATH=str(self.d)))
        self.see("input", "2 records", "東京", "Paris")
        self.keys("Tab", "l", "g", "Enter")
        self.see("nested", "1 record", "東京", absent=("ERROR", "Paris", "--lang js"))
        self.compare_exports(chain=False)
        self.keys("u")
        self.see("undo", "empty pipeline", "Paris")
        self.keys("Tab", "h", "g", "Enter")
        self.see("slash", "1 record", "東京", absent=("ERROR", "Paris", "--lang js"))
        self.compare_exports(chain=False)

    def test_long_error_message(self):
        program = self.d / "diagnostic"
        program.write_text("#!/bin/sh\n" + "".join(f"echo 'detail number {i}' >&2\n" for i in range(1, 40)) +
                           "echo 'trailing diagnostic' >&2\nexit 1\n")
        program.chmod(0o700)
        self.start("-p", "!diagnostic", "orders.csv")
        self.see("error", "ERROR at stage 2", "detail number 1", absent=("trailing diagnostic",))
        self.keys("Tab", "End")
        self.see("tail", "ERROR at stage 2", "trailing diagnostic")
        self.keys("Home")
        self.see("first", "detail number 1", absent=("trailing diagnostic",))

    def test_relative_count_and_age(self):
        self.csv()
        self.keys("a", "grep", "Enter", "--lang fast '{{price}} >= 7'", "Enter")
        self.see("percent", "2 records", r"2/3 \(67%\)", "cached (now|just now|\\d+s ago)")

    def test_saved_stdin_capture(self):
        self.pipeline()
        self.quit()
        saved = self.active()
        p = saved["pipeline"]
        for _, info in p["inputs"]:
            info["source"] = {"kind": "stdin-capture", "records": [
                {"name": "O'Brien", "price": 12}, {"name": "Paris", "price": 4},
                {"name": "東京", "price": 7}]}
            info["label"] = "saved records"
            info.pop("stamp", None)
        first = self.active_stages()[0]["id"]
        dict(p["stages"])[first]["config"]["enabled"] = False
        saved["cacheManifest"] = []
        (self.sessions / saved["sessionId"] / "session.json").write_text(json.dumps(saved))
        self.start("-s", saved["sessionId"], size=(146, 32))
        self.see("capture", "saved records", "5 lines", "東京", "Paris")
        self.compare_exports()

    def test_spotlight_keeps_scalar_types(self):
        rows = [{"active": True, "id": "first"}, {"active": "true", "id": "string"},
                {"active": True, "id": "second"}]
        (self.d / "flags.jsonl").write_text(jsonlines(rows))
        self.start("flags.jsonl", env=dict(PATH=str(self.d)))
        self.see("source", "3 records", "string")
        self.keys("Tab", "l", "F")
        self.see("frequency", "true.*66.7%", '"true".*33.3%')
        self.keys("Enter")
        self.see("bool-draft", "Output preview · 2 rows")
        self.keys("Enter")
        self.see("bool-only", "2 records", "first", "second", absent=("string",))
        self.compare_exports(chain=False)
        self.keys("u")
        self.see("reset", "empty pipeline", "3 records", "string")
        self.keys("Tab", "j", "l", "g", "Enter")
        self.see("string-only", r"1 record\b", "string", absent=("first", "second"))
        self.compare_exports(chain=False)

    def test_pan_stops_at_edge(self):
        row = {f"key-{i}": f"{i} units" for i in range(15)}
        (self.d / "wide.jsonl").write_text(jsonlines([row]))
        self.start("wide.jsonl")
        self.see("first", "0 units")
        self.keys("Tab", "h")
        self.see("highlight", "Column key-14", "14 units")
        self.keys(*(["]"] * 8), "?")
        self.see("after-panning", "Keyboard Help")
        self.keys("Escape")
        self.see("still-visible", "Column key-14", "14 units")
        self.keys("Escape", "Home", *(["]"] * 25))
        self.see("right-limit", r"x\+[1-9]", "14 units")
        self.resize(260, 40)
        self.see("wider", r"x\+0", "0 units", "14 units")
        self.resize(80, 24)
        self.see("restored", r"x\+0", "0 units", absent=("14 units",))
        self.keys("Enter", *(["]"] * 12))
        self.see("short-values", "Record #1", "14 units")

    def test_picker_long_names(self):
        self.csv()
        name = "quarterly acquisition numbers from all stores with a long name - final"
        self.keys("S", name, "Enter")
        self.see("name", "quarterly")
        self.quit()
        self.start()
        self.see("recent", "quarterly")
        self.keys(*(["]"] * 12))
        self.see("pan", "final", "fromcsv")
        self.keys("Enter")
        self.see("resume", "quarterly", "東京", "Paris")
        self.keys("b")
        self.see("single", r"main\s+1 stage\b")

    def test_guard_collate_code(self):
        # A key expression or custom fold can start the snippet runtime at
        # parse time. Merely typing the arguments must not do this.
        runtime = self.d / "fake-runtime"
        runtime.write_text("#!/bin/sh\necho started >> runtime-starts\nexit 1\n")
        runtime.chmod(0o700)
        self.start("orders.csv", env=dict(RECS_SNIPPET_NODE=str(runtime)))
        self.see("ready", "3 records", "東京")
        for index, args in enumerate((
            "--mr-agg total 1 '$a + $b' '$a'",
            "--ii-agg total 0 '$a + 1' '$a'",
            "-K 'bucket=<<1>>' -a count",
            "-A 'total=sum(<<1>>)'",
            "-C 'key(<<1>>)' -a count",
        )):
            self.keys("a", "collate", "Enter")
            self.type(args)
            self.see(f"guard-{index}", "Edit: collate", r"Ctrl\+E to run")
            self.assertFalse((self.d / "runtime-starts").exists())
            self.keys("Escape", "Escape")
            self.see(f"abort-{index}", "fromcsv.*3 cached", "東京")
        self.keys("a", "collate", "Enter", "-k name -a count")
        self.see("count", "Output preview · 2 rows", "Paris")

    def test_filename_newline_and_tab(self):
        name = "product's\norders\t2026.csv"
        (self.d / name).write_text(ORDERS)
        self.start("-p", "tocsv -k name,price", name)
        self.see("render", "name,price", "Paris,3", "東京")
        self.compare_exports()

    def test_saved_plus_pipeline_needs_opt_in(self):
        stage = self.d / "observe"
        stage.write_text('#!/bin/sh\necho ran >> calls\ncat\n')
        stage.chmod(0o700)
        self.start("-p", "!observe", "orders.csv")
        self.see("completed", "observe.*3 cached", "Paris")
        self.quit()
        saved = self.active()
        token = self.tokens()[self.active_stages()[-1]["id"]]
        (self.sessions / saved["sessionId"] / "cache" / token).unlink()
        self.start("--session=" + saved["sessionId"], "--pipeline=totable")
        self.see("deferred", "fromcsv.*3 cached", "observe.*stale", "totable", "press r")
        self.assertEqual((self.d / "calls").read_text(), "ran\n")
        self.keys("r")
        self.see("run", "5 lines", "東京")
        self.assertEqual((self.d / "calls").read_text(), "ran\nran\n")

    def test_stale_session_summary(self):
        self.pipeline()
        self.keys("S", "monthly report", "Enter")
        self.see("save", "Saved session monthly report")
        self.quit()
        files = self.sessions / self.active()["sessionId"]
        summary = files / "meta.json"
        previous = json.loads(summary.read_text())
        previous.update(name="previous month", stageCount=1, pipelineSummary="fromcsv", lastAccessedAt=1)
        summary.write_text(json.dumps(previous))
        # Simulate death after the new session.json was published, but before
        # replacing the previous session summary.
        os.utime(summary, (1, 1))
        listed = subprocess.check_output(["./recs", "explorer", "--list"], cwd=self.d, env=self.env, text=True)
        self.capture("list", listed)
        self.assertIn("monthly report", listed)
        self.assertNotIn("previous month", listed)
        cleaned = subprocess.check_output(["./recs", "explorer", "--clean"], cwd=self.d, env=self.env, text=True)
        self.assertIn("No sessions", cleaned)
        self.start("-s", "monthly report")
        self.see("resume", "totable.*5L cached", "Paris", "東京")

    def test_visible_tsv_and_errors(self):
        (self.d / "stores.tsv").write_text(ORDERS.replace(",", "\t"))
        self.start("stores.tsv")
        self.see("tsv", "東京", "--delim '⇥'")
        self.keys("e")
        self.see("edit", "Edit: fromcsv", "--delim '⇥'")
        self.keys("Enter")
        self.see("retained", "3 records", "東京")
        self.assertEqual(self.active_stages()[0]["config"]["args"][-1], "\t")
        self.compare_exports()
        (self.d / "invalid.jsonl").write_text("{not a record}\n")
        self.start("invalid.jsonl")
        self.see("input-hint", "ERROR at input", "i  Choose input", absent=("Edit stage",))
        self.start("-p", "badstage | totable", "events.jsonl")
        self.see("blocked-hint", "ERROR at stage 1", "Select stage 1", absent=("Edit stage",))

    def test_history_limit_and_resume(self):
        self.csv()
        self.keys(*(["Space"] * 203))
        self.see("bounded", "undo 200  redo 0", "fromcsv.*disabled", "4 lines", timeout=25)
        self.assertEqual(len(self.active()["undoStack"]), 200)
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("same", "undo 200  redo 0", "fromcsv.*disabled", "4 lines")
        self.keys(*(["u"] * 200))
        self.see("oldest", "undo 0  redo 200", "fromcsv.*disabled", "4 lines", timeout=25)
        self.keys("u")
        self.see("limit", "Nothing to undo")
        self.keys("C-r")
        self.see("redo", "undo 1  redo 199", "fromcsv.*3 cached", "東京")
        self.keys("Space")
        self.see("changed", "undo 2  redo 0", "fromcsv.*disabled")

    def test_review_zero_matches(self):
        for expr in ("--lang fast '.price > 99'", """'r.get("price") > 99'"""):
            with self.subTest(expr=expr):
                self.start("-p", "sort -k city", "events.jsonl")
                self.see("input", "3 records", "東京")
                self.keys("a", "grep", "Enter")
                self.type(expr)
                if "--lang fast" not in expr:
                    self.see("paused-preview", r"Ctrl\+E to run", absent=("Output preview · 0 rows",))
                    self.keys("C-e")
                self.see("preview", "Output preview · 0 rows", absent=("exit status", "ERROR"))
                self.keys("Enter")
                self.see("empty", "grep.*0 cached", "No records", absent=("ERROR",))
                self.keys("a", "totable", "Enter", "Enter")
                self.see("output", "totable.*L cached", "text", absent=("ERROR", "blocked"))
                self.keys("k")
                self.see("upstream", "0 records", "No records")
                self.quit()

    def make_counter(self, name="observe", wait=False):
        stage = self.d / name
        stage.write_text("#!/bin/sh\necho started >> calls\n" +
                         ("while ! test -f ready; do sleep .02; done\n" if wait else "") +
                         "cat\n")
        stage.chmod(0o700)

    def test_review_consent_per_branch(self):
        self.make_counter()
        self.csv()
        self.keys("f", "a", "!observe", "Enter", "Enter")
        self.see("branch", "fork-1", "observe.*3 cached")
        self.quit()
        saved = self.active()
        cache = self.sessions / saved["sessionId"] / "cache"
        (cache / self.tokens()[self.active_stages()[-1]["id"]]).unlink()
        self.start("-s", saved["sessionId"])
        self.see("paused", "observe.*stale", "press r")
        self.keys("b", "Up", "Enter")
        self.see("main", "1/1", "fromcsv.*3 cached")
        self.keys("a", "totable", "Enter", "Enter")
        self.see("edit", "totable.*5L cached")
        self.rerun_cached()
        self.see("main-r", "totable.*5L cached")
        self.keys("b", "Down", "Enter")
        self.see("still-paused", "observe.*stale", "press r")
        self.assertEqual((self.d / "calls").read_text(), "started\n")
        self.keys("r")
        self.see("ran", "observe.*3 cached")
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 2)

    def test_review_consent_before_saved(self):
        self.make_counter()
        self.start("-p", "!observe", "orders.csv")
        self.see("input", "observe.*3 cached")
        self.quit()
        key = self.active()["sessionId"]
        self.start("-s", key)
        self.see("resume", "observe.*3 cached")
        self.keys("A", "sort", "Enter", "-k name", "Enter")
        self.see("inserted", "sort.*3 cached", "observe.*stale", "press r")
        self.assertEqual((self.d / "calls").read_text(), "started\n")
        self.keys("r")
        self.see("run", "observe.*3 cached")
        self.quit()
        self.start("--session", key, "orders.csv")
        self.see("new-input", "sort.*3 cached", "observe.*stale", "press r")
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 2)

    def test_review_filter_float_and_mixed(self):
        rows = [{"price": n, "m": v, "id": i} for i, (n, v) in enumerate(
            [(10.0, 1), (12.5, "1"), (10, 1.0), (3.75, True), (0.05, ""), (0.2, None)])]
        rows.append({"price": 1.75, "id": 6})
        (self.d / "mix.jsonl").write_text(jsonlines(rows))
        self.start("mix.jsonl", env=dict(PATH=str(self.d)))
        self.see("input", "7 records", "12.5")
        self.keys("Tab", "l", "F")
        self.see("price", r"\b10\b.*28\.6%", r"Median 3\.75")
        self.keys("Enter", "Enter")
        self.see("float", "2 records", absent=("ERROR", "12.5"))
        self.compare_exports(chain=False)
        for i in range(len(rows)):
            self.keys("u")
            self.see("undo", "7 records", "empty pipeline")
            self.keys("Tab", *(["j"] * i), "l", "l", "g", "Enter")
            ids = [0, 2] if i in (0, 2) else [i]
            self.see(f"exact-{i}", f"{len(ids)} record", f"{len(ids)} cached")
            saved = self.active()
            token = self.tokens()[self.active_stages()[-1]["id"]]
            matched = (self.sessions / saved["sessionId"] / "cache" / token).read_text()
            self.assertEqual(matched, jsonlines([rows[n] for n in ids]))
            if i in (5, 6):
                self.compare_exports(chain=False)

    def test_spotlight_typed_values_and_median(self):
        values = [5, 5.0, 9, 11, None, "01", True, ""]
        rows = [{"v": v, "id": i} for i, v in enumerate(values)] + [{"id": 8}, {"id": 9}]
        (self.d / "typed.jsonl").write_text(jsonlines(rows))
        self.start("typed.jsonl", env=dict(PATH=str(self.d)))
        self.see("input", "10 records", "01")
        self.keys("Tab", "l", "F")
        self.see("distribution", "8 unique", "1 null", "2 missing", "Median 7", r"Mean 7\.500",
                 r"5 +2 +20\.0%", r"<missing> +2 +20\.0%", r'"01" +1', r"true +1")
        self.keys("Home")
        screen = self.see("start", r"›.*20\.0%")
        if not re.search(r"›.*<missing>", screen):
            self.keys("Down")
        self.keys("Enter", "Enter")
        self.see("missing", "2 records", "--match-missing")
        token = self.tokens()[self.active_stages()[-1]["id"]]
        matched = (self.sessions / self.active()["sessionId"] / "cache" / token).read_text()
        self.assertEqual(matched, jsonlines(rows[-2:]))
        self.compare_exports(chain=False)

    def test_spotlight_wide_integers(self):
        numbers = [9007199254740992, 9007199254740993, 9007199254740992]
        (self.d / "ids.jsonl").write_text(jsonlines([{"id": n} for n in numbers]))
        self.start("ids.jsonl", env=dict(PATH=str(self.d)))
        self.see("input", "3 records")
        self.keys("Tab", "l", "F")
        self.see("stats", "2 unique", "Max 9007199254740993", "Median 9007199254740992")
        self.keys("End", "Enter", "Enter")
        self.see("exact", "1 cached", "9007199254740993", absent=("9007199254740992",))
        self.compare_exports(chain=False)

    def test_quick_filter_types_survive_input_switch(self):
        for label, value, other in [
            ("null", None, 0), ("empty", "", "ok"), ("boolean", True, False), ("digits", "1", "2")
        ]:
            with self.subTest(label=label):
                first = label + ".jsonl"
                (self.d / first).write_text(jsonlines([{"v": value}, {"v": other}]))
                target = {"v": value, "id": "target"}
                different = {"null": "", "empty": None, "boolean": "true", "digits": 1}[label]
                mixed = [target, {"v": different, "id": "wrong"}, {"id": "absent"}]
                (self.d / "mixed.jsonl").write_text(jsonlines(mixed))
                self.start(first, env=dict(PATH=str(self.d)))
                self.see(label + "-input", "2 records")
                self.keys("Tab", "l", "g", "Enter")
                self.see(label + "-selected", "1 cached")
                self.keys("i", "a", "mixed.jsonl", "Enter")
                self.see(label + "-switched", "mixed.jsonl", "target", "cached")
                token = self.tokens()[self.active_stages()[-1]["id"]]
                data = (self.sessions / self.active()["sessionId"] / "cache" / token).read_text()
                self.assertEqual(data, jsonlines([target]))
                self.compare_exports(chain=False)

    def test_timestamp_spread_across_inputs(self):
        offsets = [1, 2, 4]
        (self.d / "offset.jsonl").write_text(jsonlines([{"t": x} for x in offsets]))
        for name, base in (("epoch", 1_700_000_000), ("ticks", 10**18)):
            (self.d / f"{name}.jsonl").write_text(jsonlines([{"t": base + x} for x in reversed(offsets)]))
        self.start("-p", "collate -a var,t -a stddev,t", "offset.jsonl", env=dict(PATH=str(self.d)))
        for name in ("offset", "epoch", "ticks"):
            if name != "offset":
                self.keys("i", "a", f"{name}.jsonl", "Enter")
            self.see(name, name + r"\.jsonl", "collate.*1 cached", "var_t", "stddev_t")
            token = self.tokens()[self.active_stages()[0]["id"]]
            row = json.loads((self.sessions / self.active()["sessionId"] / "cache" / token).read_text())
            self.assertAlmostEqual(row["var_t"], statistics.pvariance(offsets))
            self.assertAlmostEqual(row["stddev_t"], statistics.pstdev(offsets))
            self.compare_exports()

    def test_statistics_across_origins(self):
        # Small fractional changes should remain visible at either origin.
        x = [0, .125, .375, .875, .875, 2.5, 6.25]
        y = [3.25, 7.5, .5, 4.5, 1.75, 6.5, 5.25]
        mx, my = statistics.mean(x), statistics.mean(y)
        cov = sum((a - mx) * (b - my) for a, b in zip(x, y)) / len(x)
        for name, base in (("centered", 0.), ("offset", 60_000_000.)):
            rows = [{"t": base + a, "u": base + b} for a, b in zip(x, y)]
            (self.d / f"{name}.jsonl").write_text(jsonlines(rows))
        self.start("-p", "collate -a var,t -a stddev,t -a cov,t,u -a corr,t,u -a linreg,t,u",
                   "centered.jsonl", env=dict(PATH=str(self.d)), size=(158, 30))
        for name in ("centered", "offset"):
            if name == "offset":
                self.keys("i", "a", "offset.jsonl", "Enter")
            self.see(name, name + r"\.jsonl", "collate.*1 cached", "var_t", "stddev_t")
            token = self.tokens()[self.active_stages()[0]["id"]]
            row = json.loads((self.sessions / self.active()["sessionId"] / "cache" / token).read_text())
            self.compare_exports()
            with self.subTest(input=name):
                self.assertAlmostEqual(row["var_t"], statistics.pvariance(x))
                self.assertAlmostEqual(row["stddev_t"], statistics.pstdev(x))
                self.assertAlmostEqual(row["cov_t_u"], cov)
                self.assertAlmostEqual(row["corr_t_u"], cov / (statistics.pstdev(x) * statistics.pstdev(y)))
                self.assertAlmostEqual(row["linreg_t_u"]["beta"], cov / statistics.pvariance(x))

    def test_review_none_navigation(self):
        self.make_counter()
        self.start("-p", "fromcsv --header | !observe | totable", "orders.csv")
        self.see("ready", "totable.*5L cached")
        self.quit()
        saved = self.active()
        saved["cacheConfig"]["cachePolicy"] = "none"
        saved["cacheManifest"] = []
        (self.sessions / saved["sessionId"] / "session.json").write_text(json.dumps(saved))
        self.start("-s", saved["sessionId"])
        self.see("paused", "observe.*stale", "press r")
        self.keys("r")
        self.see("ran", "totable.*5L ready")
        for _ in range(2):
            self.keys("Home")
            self.see("reader", "1/3", "3 records", "東京", absent=("running",))
            self.keys("Down")
            self.see("program", "2/3", "3 records", "Paris", absent=("running",))
            self.keys("End")
            self.see("end", "3/3", "5 lines", absent=("running",))
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 2)
        self.quit()
        self.assertEqual(self.tokens(), {})

    def paste(self, value):
        self.log("paste", repr(value))
        self.tmux("set-buffer", "--", value)
        self.tmux("paste-buffer", "-pt", "ui")

    def test_review_paste_program(self):
        self.csv()
        self.keys("a")
        self.see("picker", "Search")
        self.paste("recs sort -k name | recs totable")
        self.see("draft", "Edit: sort", "totable", absent=("fromatomfeed",))
        self.keys("Enter")
        self.see("batch", "sort.*3 cached", "totable.*5L cached", "undo 1")
        self.assertEqual([s["config"]["operationName"] for s in self.active_stages()],
                         ["fromcsv", "sort", "totable"])
        self.keys("u")
        self.see("undo", "1/1", "3 records", absent=("sort", "totable"))
        self.keys("C-r")
        self.see("redo", "totable.*5L cached", "Paris")

    def test_review_paste_arguments(self):
        self.csv()
        self.keys("a", "sort", "Enter")
        self.see("edit", "Edit: sort")
        self.paste("-k name | bogus-operation | totable")
        self.keys("Enter")
        self.see("invalid", "Stage 3", "bogus-operation", "Edit: sort")
        self.assertEqual(len(self.active_stages()), 1)
        self.keys("C-u")
        self.paste("-k name | tocsv -k name,price")
        self.keys("Enter")
        self.see("batch", "sort.*3 cached", "tocsv.*4L cached", "Paris,3")
        self.compare_exports()
        self.keys("e", "C-u")
        self.paste("recs grep --lang fast '.price >= 7' | recs totable")
        self.keys("Enter")
        self.see("replace", "grep.*2 cached", "totable.*4L cached", absent=("tocsv",))

    def test_review_literal_sort_group(self):
        rows = [{"a/b": n, "last, first": "Q"} for n in [3, 1, 2]]
        (self.d / "literal.jsonl").write_text(jsonlines(rows))
        self.start("literal.jsonl")
        self.see("input", "3 records", "a/b")
        for key in ("s", "c"):
            self.keys("Tab", "l", key, "Enter")
            # The input pane also has three rows and this field. Require
            # the requested stage to finish before reading its manifest.
            op = "sort" if key == "s" else "collate"
            self.see("literal-" + key, rf"1 {op}.*3 cached", "3 records", "a/b",
                     absent=("null", "ERROR"))
            saved = self.active()
            token = self.tokens()[self.active_stages()[-1]["id"]]
            content = (self.sessions / saved["sessionId"] / "cache" / token).read_text()
            records = [json.loads(line) for line in content.splitlines()]
            self.assertEqual(len(records), 3)
            if key == "s":
                self.assertEqual([r["a/b"] for r in records], [1, 2, 3])
            else:
                self.assertEqual(sorted(r["a/b"] for r in records), [1, 2, 3])
                self.assertTrue(all(r["count"] == 1 for r in records))
            self.compare_exports()
            self.keys("u")
            self.see("undo", "empty pipeline", "3 records")
        self.keys("Tab")
        for key in ("s", "c"):
            self.keys("h")
            self.see("column-" + key, "Column last, first", absent=("Rename",))
            self.keys(key)
            self.see("comma-" + key, "Rename", "comma", absent=("Edit:",))
            self.assertEqual(self.active_stages(), [])
            self.keys("Escape")

    def test_review_edit_below_running(self):
        self.make_counter(wait=True)
        self.start("-p", "!observe", "orders.csv")
        self.see("slow", "observe.*running")
        self.wait_file("calls")
        self.keys("a", "topn", "Enter", "-n 1", "Enter")
        self.see("added", "observe.*running", "topn.*stale")
        self.keys("e", "C-u", "-n 2", "Enter")
        self.see("updated", "observe.*running", "topn.*stale", "-n 2")
        self.keys("a", "totable", "Enter", "Enter")
        self.see("tail", "observe.*running", "totable.*stale")
        (self.d / "ready").touch()
        self.see("done", "observe.*3 cached", "topn.*2 cached", "totable.*4L cached", "Paris")
        self.assertEqual((self.d / "calls").read_text(), "started\n")

    def test_review_missing_source(self):
        self.csv()
        self.quit()
        original = self.tokens()
        (self.d / "orders.csv").rename(self.d / "moved.csv")
        self.start("-s", self.active()["sessionId"])
        self.see("offline", "Source unavailable", "3 records", "東京")
        self.keys("f")
        self.see("branch", "fork-1", "3 records", "東京", absent=("ERROR",))
        self.keys("a", "sort", "Enter", "-k name", "Enter")
        self.see("new-stage", "sort.*3 cached", "Paris", absent=("ERROR",))
        self.keys("Home", "r")
        self.see("cannot-reload", "unavailable.*keeping saved output", "3 records", absent=("ERROR",))
        self.keys("b", "Up", "Enter")
        self.see("main", "1/1", "3 records", "東京")
        self.assertEqual({k: self.tokens()[k] for k in original}, original)
        (self.d / "moved.csv").rename(self.d / "orders.csv")
        self.keys("r")
        self.see("back-online", "fromcsv.*3 cached", "Paris", absent=("unavailable",))

    def test_review_end_context(self):
        rows = [{"city": f"store-{n:03}"} for n in range(300)]
        (self.d / "stores.jsonl").write_text(jsonlines(rows))
        self.start("stores.jsonl")
        self.see("start", "300 records", "store-000")
        self.keys("Tab", "End")
        self.see("bottom", "row 300/300", "store-295", r"›\s*300\s+store-299")
        self.keys("Enter")
        self.see("detail", "Record #300", "store-299")
        self.keys("q", "t", "t", "End")
        self.see("json", "row 300/300", "store-295", "store-299")
        self.keys("Tab", "a", "tocsv", "Enter", "-k city", "Enter")
        self.see("render", "301 lines")
        self.keys("Tab", "End")
        self.see("last-lines", "line 301/301", "store-295", "store-299")

    def test_review_bad_option(self):
        self.start("-p", "sort --not-a-sort-flag | totable", "orders.csv")
        self.see("broken", "ERROR at stage 2", "blocked", r"│.*--not-a-sort-flag")

    def test_option_as_file(self):
        # Native option compatibility can turn an unknown switch into a
        # filename, even when stdin is a valid upstream result.
        (self.d / "--actual").write_text('{"name":"Different file"}\n')
        self.start("-p", "sort --actual | totable", "orders.csv")
        self.see("typo", "2 sort.*ERROR", "3 totable.*blocked", "--actual",
                 absent=("Different file",))
        self.keys("X")
        self.see("no-script", "Copy pipe script", "invalid arguments for sort", absent=("#!/usr",))
        self.keys("Escape", "k", "e")
        self.see("preview", "Edit: sort", "invalid arguments", "Input · 3 rows",
                 absent=("Different file",))
        self.keys("C-u", "-k --actual", "Enter", "End")
        self.see("field-name", "sort.*3 cached", "5 lines", "Paris", absent=("Different file",))
        self.keys("k", "e", "C-u", "-- --actual", "Enter", "End")
        self.see("file-name", "sort.*1 cached", "3 lines", "Different file", absent=("Paris",))
        self.assertIn("> /dev/null", self.compare_exports(chain=False))
        self.keys("k", "e", "C-u", "-- - --actual", "Enter", "End")
        self.see("both", "sort.*4 cached", "6 lines", "Different file", "Paris")
        self.assertNotIn("> /dev/null", self.compare_exports(chain=False))

    def test_malformed_option_operands(self):
        self.start("-p", "topn --topn=oops | totable", "events.jsonl")
        self.see("invalid-count", "1 topn.*ERROR", "2 totable.*blocked", "--topn=oops")
        self.keys("k", "e", "C-u", "--topn", "Enter")
        self.see("missing-count", "1 topn.*ERROR", "blocked", "topn --topn",
                 absent=("oops",))
        self.keys("e", "C-u", "--topn=2", "Enter", "End")
        self.see("valid-count", "topn.*2 cached", "4 lines", absent=("ERROR", "blocked"))

    def test_csv_option_as_file(self):
        (self.d / "--extra").write_text("name,price\nMargate,8\n")
        self.csv()
        self.keys("e", "C-u", "--header --extra")
        self.see("preview-error", "invalid arguments for fromcsv", absent=("Margate",))
        self.keys("Enter")
        self.see("stage-error", "ERROR at stage 1", "--extra", absent=("Margate",))
        self.keys("e", "C-u", "--header ./--extra", "Enter")
        self.see("explicit-file", "1 record", "Margate", absent=("Paris",))
        self.compare_exports(chain=False)

    def test_named_input_after_empty_filter(self):
        self.start("-p", "grep --lang fast '{{price}} > 99' | sort -k city events.jsonl | totable",
                   "orders.csv")
        self.see("other-file", "grep.*0 cached", "sort.*3 cached", "5 lines", "東京")
        self.compare_exports(chain=False)

    def test_follow_preview_status(self):
        self.csv()
        self.keys("a")
        self.see("add", "Search")
        self.paste("recs sort -k name | recs totable")
        self.see("batch", "Input · 3 rows", "Enter applies 2 stages", "東京",
                 absent=("Output preview · 0 rows",))
        self.keys("Tab", "End", "Enter")
        self.see("input-detail", "Record #3", "Paris", "7")
        self.keys("Escape", "Escape", "C-u", "-k 'name")
        self.see("quote", "Input · 3 rows", "Unclosed quote", "東京",
                 absent=("Output preview · 0 rows",))
        self.keys("C-u", "--not-valid")
        self.see("flag", "Input · 3 rows", "invalid arguments", absent=("Output preview · 0 rows",))
        self.keys("C-c", "a", "grep", "Enter")
        self.type("""'r.get("price") > 90'""")
        self.see("manual", "Input · 3 rows", r"Ctrl\+E to run", absent=("Output preview · 0 rows",))
        self.keys("C-e")
        self.see("empty", "Output preview · 0 rows", absent=("Ctrl+E to run", "invalid", "exited"))
        self.keys("C-c")
        self.see("unchanged", "fromcsv.*3 cached", "1/1")

    def test_follow_resize_last_page(self):
        (self.d / "index.jsonl").write_text(jsonlines({"item": f"unit-{i:04}"} for i in range(300)))
        self.start("index.jsonl")
        self.see("head", "300 records", "unit-0000")
        self.keys("Tab", "End")
        self.see("bottom", "row 300/300", "unit-0299", "unit-0282")
        self.resize(130, 52)
        self.see("room", "row 300/300", "unit-0299", "unit-0254")
        self.resize(80, 24)
        self.see("small", "row 300/300", "unit-0299", "unit-0282", absent=("unit-0254",))
        self.keys("Enter")
        self.see("correct", "Record #300", "unit-0299")

    def test_follow_paste_trailing_separator(self):
        self.csv()
        self.keys("a", "sort", "Enter")
        self.see("editor", "Edit: sort")
        self.paste("-k name |")
        self.see("pasted", "Edit: sort", "Empty stage in pipeline")
        self.keys("Enter")
        self.see("invalid", "Edit: sort", r"^ Stage 3 · Empty stage")
        self.assertEqual(len(self.active_stages()), 1)
        self.keys("Space", "totable", "Enter")
        self.see("appended", "sort.*3 cached", "totable.*5L cached", "Paris")

    def test_follow_error_belongs_to_input(self):
        (self.d / "bad.jsonl").write_text('{"state":bad}\n')
        self.start("bad.jsonl")
        self.see("bad", "ERROR at input", "Invalid JSON")
        self.quit()
        saved = self.active()
        self.start("-s", saved["sessionId"], "events.jsonl")
        self.see("valid", "3 records", "東京", "Paris", absent=("ERROR", "Invalid JSON"))
        self.keys("i", "Up", "Enter")
        self.see("invalid", "ERROR at input", "Invalid JSON", "bad.jsonl")
        self.keys("i", "Down", "Enter")
        self.see("valid-again", "events.jsonl", "東京", "Paris", absent=("ERROR",))

    def test_follow_error_belongs_to_stage(self):
        stage = self.d / "failed"
        stage.write_text('#!/bin/sh\necho attempt >> calls\necho "Could not price goods" >&2\nexit 4\n')
        stage.chmod(0o700)
        self.start("-p", "!failed", "orders.csv")
        self.see("failed", "ERROR at stage 2", "Could not price goods")
        self.keys("a", "sort", "Enter", "-k name", "Enter")
        self.see("blocked", "ERROR at stage 2", "sort.*blocked")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n")
        self.keys("e", "C-u", "-k price", "Enter")
        self.see("still-blocked", "-k price", "ERROR at stage 2", "blocked")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n")
        self.keys("k", "r")
        self.wait_file("calls", "attempt\n" * 2)
        self.see("retry", "2/3", "ERROR at stage 2", "Could not price goods")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 2)
        self.keys("Space", "j")
        self.see("bypassed", "3 records", "sort.*3 cached", "Paris", absent=("ERROR",))

    def test_filename_key_in_middle_and_at_source(self):
        # Reading a working file is an implementation detail. A command
        # downstream of a pipe must see "-" exactly as the shell reports it.
        self.start("-p", "sort -k name --filename-key origin | tocsv -k name,price,origin", "orders.csv")
        self.see("pipeline", "4 lines", "Paris,3,-", "東京", absent=("cache/", "data-worker",))
        self.compare_exports(chain=False)
        self.keys("k", "e")
        self.see("preview", "Output preview · 3 rows", "origin=-", absent=("data-worker",))
        self.keys("C-c", "Home", "e", "Space", "--filename-key source", "Enter", "End",
                  "e", "C-u", "-k name,origin,source", "Enter")
        self.see("input", "4 lines", "Paris,-,/", "orders.csv")
        script = self.compare_exports(chain=False)
        self.assertNotIn("data-worker", script)

    def test_saved_missing_enabled_flag(self):
        self.make_counter()
        self.start("-p", "!observe | totable", "orders.csv")
        self.see("original", "5 lines", "observe.*3 cached")
        self.quit()
        saved = self.active()
        stage = self.active_stages()[1]["id"]
        dict(saved["pipeline"]["stages"])[stage]["config"].pop("enabled")
        saved["cacheManifest"] = []
        (self.sessions / saved["sessionId"] / "session.json").write_text(json.dumps(saved))
        self.start("-s", saved["sessionId"])
        self.see("paused", "fromcsv.*3 cached", "observe.*stale", "press r")
        self.assertEqual((self.d / "calls").read_text(), "started\n")
        self.keys("r")
        self.see("approved", "observe.*3 cached", "totable.*5L cached")
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 2)

    def test_active_file_in_session_picker(self):
        (self.d / "later.csv").write_text("name,price\nLondon,12\n")
        self.csv()
        self.keys("i", "a", "later.csv", "Enter")
        self.see("other", "later.csv", "London")
        self.keys("S", "sales", "Enter")
        self.see("named", "Saved session sales")
        self.quit()
        self.start()
        self.see("recent", "sales.*later.csv")
        self.quit()
        self.start("orders.csv")
        self.see("matches", "Resume", "sales.*later.csv", "fresh")
        self.keys("Enter")
        self.see("resumed", "later.csv", "London")
        self.keys("i", "Up", "Enter")
        self.see("first", "orders.csv", "Paris", "東京")

    def test_tiny_percentage(self):
        (self.d / "units.csv").write_text("name,n\n" + "".join(f"crate,{i}\n" for i in range(675)))
        self.start("-p", "collate -k name -a count", "units.csv")
        self.see("nonzero", "1/675 \\(<1%\\)", "crate", "675")
        self.keys("e", "C-u")
        self.type("recs grep --lang fast '.n > 900'")
        self.keys("Enter")
        self.see("zero", "0/675 \\(0%\\)", "grep.*0 cached", "No records")

    def test_catalog_search_and_edit(self):
        # Open each supported stage exactly as a user would. Don't execute
        # stages with side effects. A native chain is a whole pipeline.
        import zlib
        docs = json.loads(zlib.decompress((ROOT / "native/ts-docs.json.z").read_bytes()))
        self.csv()
        for doc in docs:
            name = doc["name"]
            if name == "chain":
                continue
            with self.subTest(name=name):
                self.keys("a")
                self.type(name)
                self.see(name + "-picker", rf"›\s+(?:in|op|out)\s+{name}\s+│ recs {name}\b")
                self.keys("Enter")
                self.see(name + "-args", rf"Edit: {name} · stage 2", rf"recs {name}\b")
                self.keys("C-c")
                self.see(name + "-abort", "1/1", "3 records", "undo 0", "東京")
        self.assertEqual(len(self.active_stages()), 1)

    def test_repeat_failed_program(self):
        program = self.d / "fail-once"
        program.write_text('#!/bin/sh\necho attempt >> calls\necho "bad delivery" >&2\nexit 3\n')
        program.chmod(0o700)
        (self.d / "other.csv").write_text("name,price\nLisbon,9\n")
        self.start("-p", "!fail-once | totable", "orders.csv")
        self.see("initial", "ERROR at stage 2", "bad delivery", "blocked")
        self.keys("b", "n", "second", "Enter")
        self.see("fork", "second", "ERROR at stage 2", "bad delivery", "blocked")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n")
        for index in range(2):
            self.keys("b", "Up", "Enter")
            self.see(f"main-{index}", r"\[main\]", "bad delivery", "blocked")
            self.keys("b", "Down", "Enter")
            self.see(f"branch-{index}", r"\[second\]", "bad delivery", "blocked")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n")
        self.keys("i", "a", "other.csv", "Enter")
        self.see("new-file", "other.csv", "fromcsv.*1 cached", "press r", "fail-once.*stale")
        self.keys("k", "r")
        self.see("other-fails", "other.csv", "bad delivery", "blocked")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 2)
        self.keys("i", "Up", "Enter")
        self.see("back", "orders.csv", "bad delivery", "blocked")
        self.keys("i", "Down", "Enter")
        self.see("again", "other.csv", "bad delivery", "blocked")
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("resumed", "other.csv", "bad delivery", "blocked")
        self.keys("b", "Up", "Enter", "i", "Up", "Enter")
        self.see("original", "orders.csv", r"\[main\]", "bad delivery", "blocked")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 2)
        self.keys("Home", "j", "r")
        self.wait_file("calls", "attempt\n" * 3)
        self.see("intentional", "2/3", "bad delivery", "blocked")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 3)

    def test_repeat_cancelled_program(self):
        self.make_counter(wait=True)
        self.start("-p", "!observe", "orders.csv")
        self.see("running", "observe.*running")
        self.wait_file("calls")
        self.keys("Escape")
        self.see("cancelled", "Cancelled", "press r")
        self.keys("a", "topn", "Enter", "-n 1", "Enter")
        self.see("after-insert", "observe.*stale", "Cancelled", "topn.*blocked", absent=("running",))
        self.keys("f")
        self.see("after-fork", "fork-1", "Cancelled", "topn.*blocked")
        self.keys("b", "Up", "Enter")
        self.see("after-return", r"\[main\]", "Cancelled", "topn.*blocked")
        self.assertEqual((self.d / "calls").read_text(), "started\n")
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("resumed", "Cancelled", "topn.*blocked", absent=("running",))
        (self.d / "ready").touch()
        self.keys("r")
        self.see("restart", "observe.*3 cached", "topn.*1 cached", absent=("Cancelled", "blocked"))
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 2)

    def test_repeat_offline_edits(self):
        self.start("-p", "sort -k name", "orders.csv")
        self.see("online", "2/2", "Paris", "東京")
        self.quit()
        original = self.tokens()
        key = self.active()["sessionId"]
        (self.d / "orders.csv").rename(self.d / "away.csv")
        self.start("-s", key)
        self.see("offline", "Source unavailable", "3 records", "Paris")
        self.keys("K")
        self.see("blocked-move", "Source unavailable.*restore the file", "1 fromcsv.*3 cached", "2 sort.*3 cached", "Paris")
        self.keys("u")
        self.see("undo", "Nothing to undo", "Paris", "東京")
        self.keys("Home", "e", "C-u", "--header -d '|'", "Enter")
        self.see("blocked-edit", "Source unavailable", "Edit: fromcsv", "--header")
        self.keys("C-c", "Space")
        self.see("blocked-toggle", "Source unavailable", "1 fromcsv.*3 cached", "東京")
        self.keys("d")
        self.see("ask-delete", r"Delete stage 1 \(fromcsv\)")
        self.keys("y")
        self.see("blocked-delete", "Source unavailable.*restore the file", "1 fromcsv.*3 cached", "2 sort.*3 cached")
        self.assertEqual(self.tokens(), original)
        self.quit()
        self.start("-s", key)
        self.see("kept", "fromcsv.*3 cached", "sort.*3 cached", "Paris", "東京")
        self.keys("End", "e", "C-u", "-k price=n", "Enter")
        self.see("safe-edit", "sort.*3 cached", "price=n", "Paris", absent=("ERROR",))
        self.assertEqual(self.tokens()[self.active_stages()[0]["id"]], original[self.active_stages()[0]["id"]])
        (self.d / "away.csv").rename(self.d / "orders.csv")
        self.keys("K")
        self.see("restored", "1 sort", "2 fromcsv")

    def test_repeat_multiline_paste(self):
        for i, newline in enumerate(("\n", "\r", "\r\n")):
            with self.subTest(newline=newline):
                self.start("-p", "fromcsv --header", "orders.csv")
                self.see(f"reader-{i}", "1/1", "東京", "Paris")
                self.keys("a")
                self.see(f"picker-{i}", "Search")
                self.paste("recs sort -k name \\" + newline + "  | recs topn -n 2")
                self.see(f"draft-{i}", "Edit: sort", "Enter applies 2 stages", "Input · 3 rows")
                self.keys("Enter")
                self.see(f"done-{i}", "sort.*3 cached", "topn.*2 cached", "Paris", absent=("東京",))
                self.keys("u")
                self.see(f"undo-{i}", "1/1", "東京", "fromcsv", absent=("topn",))
                self.quit()

    def test_repeat_adjacent_paste(self):
        self.csv()
        self.keys("a")
        self.see("picker", "Search")
        self.paste("sort|totable")
        self.see("draft", "Edit: sort", "Enter applies 2 stages")
        self.keys("Enter")
        self.see("committed", "sort.*3 cached", "totable.*5L cached", "undo 1")

    def test_repeat_redirect(self):
        pipeline = "recs fromcsv --header < orders.csv | recs sort -k name"
        self.csv()
        self.keys("a")
        self.see("picker", "Search")
        self.paste(pipeline)
        self.keys("Enter")
        self.see("explain", "redirection", "Edit: fromcsv", "Stage 2")
        self.assertEqual(len(self.active_stages()), 1)
        result = subprocess.run(["./recs", "explorer", "-p", pipeline], cwd=self.d, env=self.env,
                                text=True, capture_output=True, timeout=5)
        self.capture("cli", result.stderr)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("redirection", result.stderr)

    def test_repeat_binary_preview(self):
        shutil.copyfile(ROOT / "tests/fixtures/test-capture1.pcap", self.d / "capture.pcap")
        self.start("-p", "fromtcpdump", "capture.pcap")
        self.see("read", "fromtcpdump.*2 cached", "2 records")
        self.keys("e")
        self.see("info", "Binary input", r"Ctrl\+E to run", absent=("valid UTF-8",))
        self.keys("C-e")
        self.see("preview", "Output preview · 2 rows", absent=("valid UTF-8",))
        self.keys("Enter")
        self.see("same", "2 records", "fromtcpdump.*2 cached")
        self.compare_exports(chain=False)

    def test_repeat_filename_preview(self):
        self.csv()
        self.keys("e", "Space", "--filename-key src")
        self.see("preview", "Output preview · 3 rows", absent=("src=-",))
        self.keys("Tab", "Tab", "Enter", "End")
        self.see("filename", "Record #1", "src", "orders.csv", absent=("data-worker",))

    def test_switch_while_program_runs(self):
        self.make_counter(wait=True)
        (self.d / "stores.csv").write_text("name,price\nLisbon,9\n")
        self.start("-p", "!observe", "orders.csv")
        self.see("starting", "observe.*running")
        self.wait_file("calls")
        self.keys("f")
        self.see("branch", "fork-1", "observe.*stale", "press r", absent=("running",))
        self.keys("b", "Up", "Enter")
        self.see("parent", r"\[main\]", "observe.*stale", "press r")
        self.assertEqual((self.d / "calls").read_text(), "started\n")
        self.keys("r")
        self.see("resumed", "observe.*running")
        self.wait_file("calls", "started\n" * 2)
        self.keys("i", "a", "stores.csv", "Enter")
        self.see("switched", "stores.csv", "fromcsv.*1 cached", "observe.*stale", "press r")
        self.keys("i", "Up", "Enter")
        self.see("previous", "orders.csv", "observe.*stale", "press r")
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 2)
        (self.d / "ready").touch()
        self.keys("r")
        self.see("end", "3 records", "observe.*3 cached")
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 3)

    def test_preview_budget_and_filename(self):
        (self.d / "big.csv").write_text(ORDERS * 50)
        self.start("-p", "fromcsv --header --filename-key src", "big.csv")
        self.see("reader", "199 records", "big.csv")
        self.keys("e")
        self.see("sample", "Input · 32 rows", "Sample uses -", "Output preview · 31 rows")
        self.keys("C-c")
        self.quit()

    def test_inspect_while_waiting(self):
        self.make_counter(wait=True)
        self.start("-p", "!observe | sort -k name", "orders.csv")
        self.see("start", "observe.*running", "sort.*stale")
        self.wait_file("calls")
        self.keys("Tab", "h", "c")
        self.see("pending", "Waiting for output", absent=("copy request",))
        (self.d / "ready").touch()
        self.see("group", "Edit: collate", "Args.*-k price -a count", "Input · 3 rows")
        self.keys("C-c")
        self.see("back", "sort.*3 cached", "Column price")
        self.keys("Tab", "k")
        self.see("program", "2/3")
        (self.d / "ready").unlink()
        self.keys("r", "Tab", "End", "Enter")
        self.wait_file("calls", "started\n" * 2)
        self.see("navigate", "Waiting for output")
        (self.d / "ready").touch()
        self.see("detail", "Record #3", "Paris", "7")
        self.keys("Escape", "Tab")
        self.see("back-again", "observe.*3 cached")
        (self.d / "ready").unlink()
        self.keys("r", "Tab", "j", "l")
        self.wait_file("calls", "started\n" * 3)
        self.see("cancel-navigation", "Waiting for output")
        self.keys("Escape", "Home", "Tab")
        self.see("earlier", "1/3", "row 1/3")
        (self.d / "ready").touch()
        self.see("complete", "1/3", "sort.*3 cached", "row 1/3", absent=("Column name", "Waiting for output"))

    def test_inspect_waiting_error(self):
        self.make_counter(wait=True)
        self.start("-p", "!observe | mistake", "orders.csv")
        self.see("start", "observe.*running", "mistake.*stale")
        self.keys("Tab", "j", "Enter")
        self.see("pending", "Waiting for output")
        (self.d / "ready").touch()
        self.see("failed", "ERROR at stage 3", "Unknown operation", absent=("Waiting for output", "Record #"))
        self.keys("e", "C-o", "topn", "Enter", "-n 2", "Enter")
        self.see("fixed", "topn.*2 cached", "2 records", absent=("Record #", "Waiting for output"))

    def test_save_under_long_tmpdir(self):
        target = self.d / ("reports  and receipts—" * 5)
        target.mkdir()
        self.start("orders.csv", env=dict(TMPDIR=str(target)))
        self.see("reader", "fromcsv", "東京")
        self.keys("X", "End", "Enter")
        s = self.see("saved-name", "Saved to", r"recs-pipeline-\S+\.sh", "fromcsv")
        file, = target.glob("recs-pipeline-*.sh")
        self.assertIn(file.name, s)
        self.assertIn(str(file), s.replace("\n ", ""))
        self.resize(211, 24)
        self.see("whole-path", re.escape("Saved to " + str(file)))
        self.keys("Tab")
        self.see("back", "row 1/3", absent=("Saved to",))

    def test_unquoted_field_is_missing_input(self):
        (self.d / "people.jsonl").write_text(jsonlines([{"last name": "Lee"}, {"last name": "Chang"}]))
        self.start("-p", "totable", "people.jsonl")
        self.see("source", "last name", "Lee", "4 lines")
        self.keys("A", "sort -k last name")
        self.see("preview", "Cannot open.*name", "Lee", absent=("Output preview · 0 rows",))
        self.keys("Enter")
        self.see("error", "sort.*ERROR", "Cannot open.*name", "totable.*blocked")
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("resume", "sort.*ERROR", "Cannot open.*name", "totable.*blocked")
        self.keys("e", "C-u", "-k 'last name'")
        self.see("repair", "Output preview · 2 rows", "Chang", absent=("Warning",))
        self.keys("Enter", "End")
        s = self.see("fixed", "totable.*4L cached", "Lee", "Chang", absent=("Warning", "cached !"))
        self.assertLess(s.index("Chang"), s.index("Lee"))
        self.compare_exports()

    def test_changed_stage_input_on_resume(self):
        extra = self.d / "added.jsonl"
        extra.write_text('{"name":"Suva","price":8}\n')
        self.start("-p", "sort -k name - added.jsonl | totable", "orders.csv")
        self.see("both", "sort.*4 cached", "6 lines", "Suva", "Paris")
        first, second, last = [s["id"] for s in self.active_stages()]
        before = self.tokens()
        self.quit()
        extra.write_text('{"name":"Lille","price":8}\n{"name":"Seoul","price":9}\n')
        self.start("-s", self.active()["sessionId"])
        self.see("changed", "sort.*5 cached", "7 lines", "Seoul", "Paris",
                 "Stage input changed.*7L cached", absent=("Suva", "rebuilding"))
        after = self.tokens()
        self.assertEqual(before[first], after[first])
        for stage in (second, last):
            self.assertNotEqual(before[stage], after[stage])
        self.compare_exports(chain=False)
        extra.write_text('{"name":"Fargo","price":2}\n')
        self.keys("X")
        self.see("warn", "Stage input changed", "press r")
        self.keys("Escape", "r")
        self.see("reloaded", "6 lines", "Fargo", absent=("Seoul",))
        self.assertEqual(before[first], self.tokens()[first])
        self.compare_exports(chain=False)
        # A saved table can outlive its upstream cache. It must remember
        # the other file even if the sort is no longer on disk.
        self.quit()
        saved = self.active()["sessionId"]
        (self.sessions / saved / "cache" / self.tokens()[second]).unlink()
        extra.write_text('{"name":"Portland","price":13}\n')
        self.start("-s", saved)
        self.see("cache-gap", "6 lines", "Portland", absent=("Fargo",))
        self.assertEqual(before[first], self.tokens()[first])
        self.compare_exports(chain=False)

    def test_stage_input_offline(self):
        extra = self.d / "week 2.jsonl"
        extra.write_text('{"name":"Sofia","price":8}\n')
        self.start("-p", "sort -k name - 'week 2.jsonl' | totable", "orders.csv")
        self.see("both", "sort.*4 cached", "6 lines", "Sofia")
        script = self.compare_exports(chain=False)
        one = self.copied("inline", "c")
        old = self.tokens()
        self.quit()
        extra.unlink()
        self.start("-s", self.active()["sessionId"])
        self.see("offline", "Stage input unavailable", "saved output", "6 lines", "Sofia")
        self.keys("X")
        self.see("warn", "Stage input unavailable", "restore")
        self.keys("Escape", "k", "r")
        self.see("protected", "unavailable.*keeping saved output", "Sofia")
        self.assertEqual(self.tokens(), old)
        for command in (script, one):
            checked = subprocess.run(["bash", "-c", command + '\necho "return=$?"'], cwd=self.d,
                                     env=self.env, text=True, capture_output=True, timeout=5)
            self.assertEqual(checked.stdout, "return=1\n")
            self.assertIn("week 2.jsonl", checked.stderr)
        self.keys("e", "C-u", "-k name", "Enter", "End")
        self.see("remove-file", "sort.*3 cached", "5 lines", "Paris", absent=("Sofia", "ERROR"))
        self.compare_exports()

    def test_stage_input_without_main_file(self):
        self.start("-p", "sort -k city events.jsonl | tocsv -k city")
        self.see("events", "3 cached", "4 lines", "Paris", "東京", absent=("No input",))
        self.compare_exports(chain=False)
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("resumed", "4 lines", "Paris", "東京")

    def assert_export_stops(self, script, file):
        # Run without pipefail too. A successful downstream collate would
        # otherwise obscure the reader's failure in an ordinary shell.
        run = subprocess.run(["bash", "-c", script + '\necho "return=$?"'], cwd=self.d, env=self.env,
                             stdin=subprocess.DEVNULL, text=True, capture_output=True, timeout=10)
        self.assertEqual(run.stdout, "return=1\n")
        self.assertIn(file, run.stderr)

    def test_join_lookup_change_and_offline(self):
        table = self.d / "city sizes.jsonl"
        table.write_text(jsonlines([dict(name="Paris", pop=1), dict(name="東京", pop=2)]))
        self.start("-p", "join name name 'city sizes.jsonl' | collate -a residents=sum,pop", "orders.csv")
        self.see("joined", "join.*3 cached", "collate.*1 cached", "residents", r"› 1 +4")
        before = self.tokens()
        reader, join, last = [s["id"] for s in self.active_stages()]
        self.quit()
        table.write_text(jsonlines([dict(name="Paris", pop=5000), dict(name="東京", pop=2)]))
        self.start("-s", self.active()["sessionId"])
        self.see("changed", "Stage input changed", "join.*3 cached", "residents", "10002")
        changed = self.tokens()
        self.assertEqual(before[reader], changed[reader])
        for stage in (join, last):
            self.assertNotEqual(before[stage], changed[stage])
        script = self.compare_exports(chain=False)
        table.write_text(jsonlines([dict(name="Paris", pop=90), dict(name="東京", pop=3)]))
        self.keys("X")
        self.see("notice", "Stage input changed", "press r")
        self.keys("Escape", "k", "r", "End")
        self.see("rebuilt", "183", "residents", absent=("10002",))
        self.quit()
        old = self.tokens()
        table.unlink()
        self.start("-s", self.active()["sessionId"])
        self.see("protected", "Stage input unavailable", "saved output", "183")
        self.keys("k", "r")
        self.see("held", "keeping saved output", "90", absent=("ERROR",))
        self.assertEqual(old, self.tokens())
        self.assert_export_stops(script, table.name)

    def test_join_missing_extra_blocks_partial_total(self):
        (self.d / "db.jsonl").write_text(jsonlines([dict(city="Paris", population=2), dict(city="東京", population=3)]))
        self.start("-p", "join --left city city db.jsonl - missing.jsonl | collate -a count", "events.jsonl")
        self.see("blocked", "join.*ERROR", "collate.*blocked", "Cannot open.*missing.jsonl")
        for key in ("x", "c"):
            self.assert_export_stops(self.copied("blocked-" + key, key), "missing.jsonl")
        (self.d / "missing.jsonl").write_text(jsonlines([dict(city="Paris")]))
        self.keys("Home", "r", "End")
        self.see("fixed", "join.*4 cached", "collate.*1 cached", "count", r"› 1 +4")
        self.compare_exports(chain=False)

    def test_join_needs_main_input_and_lookup(self):
        (self.d / "db.jsonl").write_text(jsonlines([dict(city="Paris", code=55)]))
        self.start("-p", "join city city db.jsonl | tocsv -k city,code", "events.jsonl")
        self.see("main", "join.*2 cached", "3 lines", "Paris,55")
        script = self.compare_exports(chain=False)
        self.assertIn("events.jsonl", script)
        (self.d / "db.jsonl").unlink()
        self.assert_export_stops(script, "db.jsonl")

    def test_explicit_reader_files_and_chart(self):
        for name, cmd, first, more, initial, changed in [
            ("array", "fromjsonarray extra.json | sort -k city",
             '[{"city":"Madrid"}]', '[{"city":"Madrid"},{"city":"Athens"}]', "1 record", "2 records"),
            ("expand", "expandjson -k info - extra.json | collate -a count",
             '{"info":"{}"}\n', '{"info":"{}"}\n'*2, r"› 1 +4", r"› 1 +5"),
            ("chart", "tochart --key=price --label-key city --width 30 --no-color extra.json",
             '{"city":"Madrid","price":1}\n', '{"city":"Athens","price":7}\n', "Madrid", "Athens"),
            ("dates", "parsedate --key=when --epoch --output=day --output-format=%Y extra.json",
             '{"when":0}\n', '{"when":1735689600}\n', "1970", "2025"),
        ]:
            with self.subTest(op=name):
                extra = self.d / "extra.json"
                extra.write_text(first)
                self.start("-p", cmd, "events.jsonl")
                self.see(name + "-before", initial, "cached")
                self.quit()
                extra.write_text(more)
                self.start("-s", self.active()["sessionId"])
                self.see(name + "-new", "Stage input changed", changed, "cached", absent=("rebuilding",))
                script = self.compare_exports(chain=False)
                extra.unlink()
                self.assert_export_stops(script, extra.name)
                self.quit()

    def test_substream_input_offline(self):
        extra = self.d / "tail.jsonl"
        extra.write_text('{"city":"London"}\n')
        self.start("-p", "substream - tail.jsonl | collate -a count", "events.jsonl")
        self.see("ready", "substream.*4 cached", "count", r"› 1 +4")
        script = self.copied("script", "x")
        extra.unlink()
        self.assert_export_stops(script, extra.name)
        self.keys("Home", "r")
        self.see("offline", "keeping saved output", "London")

    def test_missing_primary_input_stops_export(self):
        self.start("-p", "sort -k city | collate -a count", "events.jsonl")
        self.see("ok", "sort.*3 cached", "count", r"› 1 +3")
        script = self.copied("script", "x")
        one = self.copied("one", "c")
        (self.d / "events.jsonl").unlink()
        for export in (script, one):
            self.assert_export_stops(export, "events.jsonl")

    def test_xml_file_uri_changes(self):
        source = self.d / "details.xml"
        source.write_text('<cities><item><name>Madrid</name></item></cities>')
        self.start("-p", "fromxml --element item file:details.xml | totable", "events.jsonl")
        self.see("before", "Madrid", "3 lines")
        self.quit()
        source.write_text('<cities><item><name>New York</name></item></cities>')
        self.start("-s", self.active()["sessionId"])
        self.see("noticed", "press r", "stale", absent=("Madrid",))
        self.keys("Home", "r", "End")
        self.see("changed", "New York", "3 lines")
        script = self.compare_exports(chain=False)
        source.unlink()
        self.assert_export_stops(script, source.name)

    def test_snippet_program_file_changes(self):
        program = self.d / "selection.js"
        program.write_text('r.get("price") > 4')
        self.start("-p", "grep -E selection.js | collate -a count", "events.jsonl")
        self.see("first", "grep.*2 cached", r"› 1 +2")
        self.quit()
        program.write_text('r.get("price") >= 9')
        self.start("-s", self.active()["sessionId"])
        self.see("changed", "press r", "stale", absent=("2 cached",))
        self.keys("Home", "r", "End")
        self.see("applied", "grep.*1 cached", r"› 1 +1")
        script = self.compare_exports(chain=False)
        program.unlink()
        self.assert_export_stops(script, program.name)

    def test_join_untracked_older_cache(self):
        lookup = self.d / "other.jsonl"
        lookup.write_text('{"city":"Paris","code":"old"}\n')
        self.start("-p", "join city city other.jsonl | tocsv -k code", "events.jsonl")
        self.see("old", "3 lines", "old")
        self.quit()
        saved = self.active()
        # Paged caches written before join acquired dependency stamps.
        for entry in saved["cacheManifest"]:
            entry.pop("stageInputs", None)
            entry.pop("checkedFiles", None)
        path = self.sessions / saved["sessionId"] / "session.json"
        path.write_text(json.dumps(saved))
        lookup.unlink()
        self.start("-s", saved["sessionId"])
        self.see("offline", "Stage input unavailable", "saved output", "old")
        self.keys("Home", "r")
        self.see("no-overwrite", "keeping saved output", "old")
        self.quit()
        lookup.write_text('{"city":"Paris","code":"corrected"}\n')
        self.start("-s", saved["sessionId"])
        # Home was the last navigation before the offline quit.
        self.see("refreshed", "Stage input changed", "join · 2 records", "corrected", absent=("old",))
        self.keys("End")
        self.see("csv", "3 lines", "corrected", absent=("old",))
        self.compare_exports(chain=False)

    def test_wide_ids_and_literal_field_names(self):
        # A valid user field can have the same spelling as a deserializer's
        # internal number tag. It must still be visible and filterable.
        key = "$serde_json::private::Number"
        high = 2**64 + 1
        rows = [{key: high, "nested": {key: high}}, {key: high - 1, "nested": {key: "1"}}]
        (self.d / "literal.jsonl").write_text(jsonlines(rows))
        self.start("literal.jsonl", size=(132, 32), env=dict(PATH=str(self.d)))
        self.see("input", "2 records", str(high), str(high - 1))
        self.keys("Tab", "l", "g")
        self.see("filter", re.escape(key), str(high), "Output preview · 1 row")
        self.keys("Enter")
        self.see("selected", r"1 cached", str(high))
        script = self.compare_exports(chain=False)
        self.assertEqual(self.run_export(script), jsonlines(rows[:1]).encode())
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("resume", "1 cached", str(high))
        self.keys("u", "Tab")
        self.see("undone", "2 records", str(high), str(high - 1))

    def test_wide_id_statistics_and_filter(self):
        # Above the signed 128-bit range, adjacent integers can have the
        # same floating-point encoding. The mean and median still differ
        # from either individual value by exactly one half.
        n = 2**128
        rows = [{"id": n}, {"id": n + 1}]
        (self.d / "numbers.jsonl").write_text(jsonlines(rows))
        self.start("numbers.jsonl", size=(154, 40))
        self.see("first", "2 records")
        self.keys("Tab", "l", "F")
        self.see("exact", "2 unique", f"Min {n}", f"Max {n+1}", f"Mean {n}\\.500", f"Median {n}\\.5")
        self.keys("End", "Enter", "Enter")
        self.see("selected", "1 cached")
        script = self.compare_exports(chain=False)
        self.assertEqual(self.run_export(script), jsonlines(rows[1:]).encode())

    def test_unchanged_id_through_expandjson(self):
        n = 2**64 + 1
        rows = [{"id": n, "item": '{"sku":"67"}'}]
        (self.d / "encoded.jsonl").write_text(jsonlines(rows))
        self.start("-p", "expandjson -k item | explorer --match-json id " + str(n), "encoded.jsonl")
        self.see("number", "expandjson.*1 cached", "explorer.*1 cached", "sku", str(n))
        script = self.compare_exports(chain=False)
        self.assertEqual(json.loads(self.run_export(script)), {"id": n, "item": {"sku": "67"}})

    def test_inferred_literal_column_names(self):
        # The field list is inferred from the input. It has not been
        # supplied as KeySpecs, so every name must be read literally.
        rows = [
            {"@station": "east", "station": "west", "a/b": "flat", "a": {"b":"deep"},
             "#0": "platform", "": "unnamed", "0": "gate"},
            {"@station": "south", "station": "north", "a/b": "street", "0": "arrival"},
        ]
        (self.d / "counters.jsonl").write_text(jsonlines(rows))
        for command in ["tocsv", "tohtml", "toprettyprint", "totable"]:
            with self.subTest(command=command):
                self.start("-p", command, "counters.jsonl", size=(152, 43))
                self.see(command, "flat", "east", "west", "platform", "unnamed", "gate",
                         "south", "street", "arrival", "north", absent=("ERROR",))
                script = self.compare_exports()
                if command == "tocsv":
                    first, second = csv.DictReader(self.run_export(script).decode().splitlines())
                    self.assertEqual(first["a/b"], "flat")
                    self.assertEqual(json.loads(first["a"]), rows[0]["a"])
                    self.assertEqual(second["@station"], "south")
                    self.assertEqual(second["#0"], "")
                self.quit()

    def test_inferred_column_path_and_alias(self):
        (self.d / "paths.jsonl").write_text(jsonlines([{"profile": {"team": "ops"},
                "profile/team": "catering", "@crew": "shift-b", "crew": "chief"}]))
        self.start("-p", "tocsv", "paths.jsonl", size=(143, 27))
        self.see("inferred", "shift-b", "chief", "ops", "catering")
        self.compare_exports()
        self.keys("e", "-k profile/team,crew", "Enter")
        self.see("explicit", "ops,chief", absent=("catering", "shift-b"))
        self.compare_exports()

    def test_inferred_sparse_table(self):
        rows = [{"flag":"first","0":"青","tags":["a","b"]},
                {"flag":"first","0":"青","tags":["b","c"],"@state":"new"},
                {"flag":"last","0":"青","tags":["b","c"],"@state":"done"}]
        (self.d / "sparse.jsonl").write_text(jsonlines(rows))
        self.start("-p", "totable --clear --spreadsheet --delim=';'", "sparse.jsonl", size=(133,30))
        self.see("all", "0;flag;tags;@state", "first", "青", "new", "done")
        script = self.compare_exports()
        self.assertEqual(self.run_export(script).decode().splitlines(),
                         ['0;flag;tags;@state', '青;first;["a","b"];', ';;["b","c"];new',
                          ';last;["b","c"];done'])
        self.keys("e","C-u", "-n","Enter")
        self.see("noheader", "3 lines", "new", "done", absent=("@state",))
        self.compare_exports()

    def test_nested_csv_cells(self):
        # A row may select a whole object, its array and an element of it.
        # They must be resolved before converting any selection into text.
        self.start("-p", "tocsv -d ';' -k who,who/tags,who/tags/#0", "events.jsonl", size=(126, 28))
        self.see("cells", "赤", "青", "4 lines", absent=("HASH\\(0x", "ARRAY\\(0x"))
        script = self.compare_exports()
        rows = list(csv.reader(self.run_export(script).decode().splitlines(), delimiter=";"))
        self.assertEqual(rows[0], ["who", "who/tags", "who/tags/#0"])
        self.assertEqual(json.loads(rows[1][0]), EVENTS[0]["who"])
        self.assertEqual(json.loads(rows[1][1]), ["赤", "青"])
        self.assertEqual(rows[1][2], "赤")
        self.assertEqual(rows[2][1:], ["", ""])

    def test_nested_chain_inline_options(self):
        self.start("-p", "tocsv --delim=';' --key=city,who", "events.jsonl", size=(115, 24))
        self.see("cells", "city;who", "Paris", "赤", "青")
        self.compare_exports()

    def test_nested_out_of_range_id(self):
        row = {"parcel": {"id": 2**64 + 1}, "flag": False}
        (self.d / "parcel.jsonl").write_text(jsonlines([row]))
        self.start("-p", "tocsv -k parcel,flag", "parcel.jsonl", size=(136, 24))
        self.see("cells", str(row["parcel"]["id"]), "false", "2 lines")
        script = self.compare_exports()
        cells = list(csv.reader(self.run_export(script).decode().splitlines()))[1]
        self.assertEqual(json.loads(cells[0]), row["parcel"])
        self.assertEqual(cells[1], "false")

    def test_nested_output_from_files(self):
        row = {"x": [3, 2, 1], "next": {"id": 1}}
        (self.d / "late.jsonl").write_text(jsonlines([row]))
        self.start("-p", "tocsv --nh -k x,next late.jsonl")
        self.see("cells", "3,2,1", "id", "1 line")
        script = self.compare_exports(chain=False)
        cells, = csv.reader(self.run_export(script).decode().splitlines())
        self.assertEqual([json.loads(cell) for cell in cells], list(row.values()))

    def test_nested_html_cells(self):
        (self.d / "data.jsonl").write_text(jsonlines([{"team": "A&B", "orders": [12, 1], "n": 0, "ok": False}]))
        self.start("-p", "tohtml -k team,orders,n,ok", "data.jsonl", size=(115, 33))
        self.see("cells", "A&amp;B", r"\[12,1\]", ">0</td>", ">false</td>")
        self.compare_exports()

    def test_pretty_array_indices(self):
        (self.d / "steps.jsonl").write_text(jsonlines([{"steps": ["start", "end"], "empty": []}]))
        self.start("-p", "toprettyprint", "steps.jsonl")
        self.see("indices", '0 = "start"', '1 = "end"', "EMPTY ARRAY")
        self.compare_exports()

    def test_group_nested_csv(self):
        self.start("-p", "multiplex -k city recs-tocsv -k who", "events.jsonl")
        self.see("groups", "赤", "青", "5 lines", absent=("HASH\\(0x", "ARRAY\\(0x"))
        self.compare_exports()

    def test_xml_reader_with_filename(self):
        (self.d / "cities.data").write_text('<towns><city><name>Seoul</name></city></towns>')
        self.start("-p", "fromxml --element city --fk file | tocsv -k name,file", "cities.data")
        # Use an explicit reader on a non-inferred extension.
        self.see("name", "Seoul", "cities.data", "2 lines")
        self.compare_exports(chain=False)

    def test_spotlight_beyond_u64(self):
        n = 2**64
        rows = [{"id": n}, {"id": n + 1}, {"id": n}]
        (self.d / "wide.jsonl").write_text(jsonlines(rows))
        self.start("wide.jsonl", env=dict(PATH=str(self.d)))
        self.see("input", "3 records", str(n), str(n + 1))
        self.keys("Tab", "l", "F")
        self.see("stats", "2 unique", "Max " + str(n + 1), "Median " + str(n))
        self.keys("End", "Enter", "Enter")
        self.see("selected", "1 cached", str(n + 1), absent=(str(n),))
        script = self.compare_exports(chain=False)
        self.assertEqual(self.run_export(script), jsonlines(rows[1:2]).encode())

    def test_repeated_stage_input(self):
        extra = self.d / "events2.jsonl"
        extra.write_text('{"name":"Pisa","price":5}\n')
        self.start("-p", "sort -k name - events2.jsonl | sort -k price events2.jsonl - | totable",
                   "orders.csv")
        self.see("twice", "sort.*4 cached", "sort.*5 cached", "7 lines", "Pisa")
        original = self.tokens()
        first = self.active_stages()[0]["id"]
        extra.unlink()
        self.keys("k", "r")
        self.see("offline", "keeping saved output", "5 records", absent=("ERROR",))
        self.assertEqual(self.tokens(), original)
        extra.write_text('{"name":"Seattle","price":9}\n')
        self.keys("End", "r")
        frame = self.see("restored", "7 lines", "Seattle", absent=("Pisa", "ERROR"))
        self.assertEqual(frame.count("Seattle"), 2)
        self.assertEqual(self.tokens()[first], original[first])
        self.compare_exports(chain=False)

    def test_stage_input_offline_with_cache_gap(self):
        extra = self.d / "added.jsonl"
        extra.write_text('{"name":"Accra","price":8}\n')
        self.start("-p", "sort -k name - added.jsonl | totable", "orders.csv")
        self.see("all", "6 lines", "Accra", "Paris")
        self.quit()
        first, middle, last = [s["id"] for s in self.active_stages()]
        old = self.tokens()
        saved = self.active()["sessionId"]
        (self.sessions / saved / "cache" / old[middle]).unlink()
        extra.unlink()
        self.start("-s", saved)
        self.see("offline", "Stage input unavailable", "sort.*stale", "6 lines", "Accra")
        self.keys("e", "C-u", "-k name", "Enter")
        self.see("edit", "restore", "Edit: totable", "name")
        self.keys("C-c")
        self.see("unchanged", "6 lines", "Accra", absent=("ERROR",))
        self.keys("r")
        self.see("only-copy", "keeping saved output", "6 lines", "Accra", absent=("ERROR",))
        self.keys("k", "r")
        self.see("keep", "keeping saved output", "stale", absent=("ERROR",))
        self.assertEqual(self.tokens(), {first: old[first], last: old[last]})
        extra.write_text('{"name":"Baghdad","price":10}\n')
        self.keys("r", "End")
        self.see("restored", "sort.*4 cached", "6 lines", "Baghdad", absent=("Accra",))
        self.compare_exports(chain=False)

    def test_fast_filter_as_only_stage_input(self):
        self.start("-p", "grep --lang fast '{{price}} > 5' events.jsonl | tocsv -k city,price")
        self.see("cities", "2 cached", "3 lines", "Paris", "東京")
        script = self.compare_exports(chain=False)
        rows = csv.reader(self.run_export(script).decode().splitlines())
        self.assertEqual(list(rows), [["city", "price"], ["東京", "10"], ["Paris", "7"]])

    def test_snippet_stage_inputs(self):
        self.start("-p", """grep --lang js 'r.get("price") > 5' - late.jsonl | tocsv -k city""",
                   "events.jsonl")
        self.see("missing", "grep.*ERROR", "blocked", "Cannot open.*late.jsonl",
                 absent=("grep.*2 cached", "Paris"))
        (self.d / "late.jsonl").write_text('{"city":"Seoul","price":6}\n')
        self.keys("Home", "r", "End")
        self.see("all", "grep.*3 cached", "4 lines", "Paris", "東京", "Seoul")
        self.compare_exports(chain=False)
        self.quit()
        (self.d / "late.jsonl").write_text('{"city":"London","price":9}\n')
        self.start("-s", self.active()["sessionId"])
        self.see("guard", "press r", "stale", absent=("Seoul", "London"))
        self.keys("Home", "r", "End")
        self.see("rerun", "4 lines", "London", absent=("Seoul",))
        self.compare_exports(chain=False)

    def test_missing_file_blocks_partial_totals(self):
        self.start("-p", "sort -k city - overflow.jsonl | collate -a count", "events.jsonl")
        self.see("blocked", "Cannot open.*overflow.jsonl", "sort.*ERROR", "collate.*blocked",
                 absent=("sort.*3 cached",))
        (self.d / "overflow.jsonl").write_text('{"city":"Minsk"}\n')
        self.keys("Home", "r", "End")
        self.see("complete", "4 cached", "1 cached", "count", r"› 1 +4")
        self.compare_exports(chain=False)

    def test_third_warning_with_records(self):
        prog = self.d / "annotated"
        prog.write_text("#!/bin/sh\nprintf '\\033[2Jpartial totals\\nsecond line\\n' >&2\ncat\n")
        prog.chmod(0o700)
        self.start("-p", "!annotated | topn -n 2", "orders.csv")
        self.see("downstream", "annotated.*3 cached.*!", "topn.*2 cached", "2 records")
        self.keys("k")
        self.see("warning", "Warning.*partial totals", "東京", "Paris", absent=("second line", r"\[2J"))
        self.keys("e", "C-e")
        self.see("preview", "Warning.*partial totals", "Output preview · 3 rows", "東京")
        self.keys("C-c", "Space")
        self.see("disabled", "annotated.*disabled", "3 records", absent=("Warning", "partial totals"))

    def test_third_redirect_attached(self):
        self.csv()
        self.keys("a")
        self.paste("recs sort -k name <orders.csv")
        self.keys("Enter")
        self.see("redirect", "redirection", "Edit: sort", "Stage 2")
        self.assertEqual(len(self.active_stages()), 1)
        cmd = "sort -k name <'orders.csv'"
        result = subprocess.run(["./recs", "explorer", "-p", cmd], cwd=self.d, env=self.env,
                                text=True, capture_output=True, timeout=5)
        self.capture("attached", result.stderr)
        self.assertIn("redirection", result.stderr)

    def test_third_grep_example(self):
        (self.d / "people.jsonl").write_text(jsonlines([{"name": "John"}, {"name": "Lee"}]))
        self.start("people.jsonl")
        self.see("source", "Lee", "John")
        self.keys("a", "grep", "Enter")
        screen = self.see("help", r'\$ recs grep.*John')
        example = re.search(r"\$ (recs grep.*John.*)", screen).group(1)
        self.type(example)
        self.keys("Enter")
        self.see("selected", "grep.*1 cached", "John", absent=("Lee", "ERROR"))
        self.compare_exports()

    def test_third_guard_scope(self):
        cmd = """grep --lang js 'r.get("price") >= 3' | grep --lang js 'r.get("price") <= 10' | grep --lang js 'broken.'"""
        self.start("-p", cmd, "events.jsonl")
        self.see("broken", "ERROR at stage 3", "1 grep.*3 cached", "2 grep.*3 cached")
        self.keys("e", "C-u", """--lang js 'r.get("price") >= 7'""", "Enter")
        self.see("repair", "2 records", "3 grep.*2 cached")
        self.keys("Home", "A", "topn -n 2", "Enter", "End")
        self.see("changes", "1 topn.*2 cached", "4 grep.*1 cached", "1 record", "東京",
                 absent=("press r", "saved pipeline", "ERROR", "Paris"))

    def test_chart_line_detail(self):
        self.start("-p", "tochart -k price --label-key name --width 35 --title Orders --color", "orders.csv")
        self.see("chart", "Orders", "東京", "Paris", "lines")
        self.keys("Tab", "End", "Enter")
        self.see("last", "Line #5 of 5", "Paris.*█.*7", absent=(r"\\u001b", "fold", "Record #"))
        self.keys("k")
        self.see("previous", "Line #4 of 5", "Paris.*█.*3")
        self.keys("Left")
        self.see("previous-again", "Line #3 of 5", "東京.*█.*10")
        copied = self.copied("text", "y")
        self.assertIn("東京", copied)
        self.assertNotIn("\033", copied)
        self.keys("Escape", "Tab", "e")
        self.see("preview", "Output preview · 5 rows")
        self.keys("Tab", "Tab", "End", "Enter")
        self.see("zoom", "Line #5 of 5", "Paris.*7", absent=(r"\\u001b", "Record #"))

    def test_picker_snippet_examples(self):
        rows = [{"name": "John", "price": 10, "id": 1, "old": "East"},
                {"name": "Lee", "price": 5, "id": 2, "old": "West"}]
        data = jsonlines(rows)
        (self.d / "people.jsonl").write_text(data)
        self.start("people.jsonl", size=(158, 46))
        self.see("input", "John", "Lee")
        for stage, count in (("grep", 2), ("xform", 2), ("eval", 1), ("generate", 1),
                             ("annotate", 1), ("assert", 1), ("substream", 1)):
            with self.subTest(stage=stage):
                self.keys("a", stage, "Enter")
                help_text = self.see(stage, rf"Edit: {stage} ", rf"\$ recs {stage}\b")
                examples = re.findall(rf"\$ (recs {stage} .+)", help_text)
                self.assertEqual(len(examples), count)
                for i, example in enumerate(examples):
                    cmd = shlex.split(example)
                    self.assertEqual(cmd[:3], ["recs", stage, "--lang"])
                    self.assertIn(cmd[3], ("js", "fast"))
                    run = subprocess.run(cmd, input=data, text=True, cwd=self.d, env=self.env,
                                         capture_output=True, timeout=12)
                    self.capture(f"{stage}-{i}", example + "\n" + run.stdout + run.stderr)
                    self.assertEqual(run.returncode, 0, (cmd, run.stderr))
                    if stage == "eval":
                        self.assertEqual(run.stdout.splitlines(), ["John", "Lee"])
                        continue
                    seen = [json.loads(line) for line in run.stdout.splitlines()]
                    if stage == "grep":
                        self.assertEqual(seen, rows[:1])
                    elif stage == "xform" and i == 1:
                        self.assertEqual([r["new"] for r in seen], ["East", "West"])
                    elif stage in ("annotate", "generate", "xform"):
                        self.assertEqual([r["buyer"] for r in seen], ["John", "Lee"])
                    else:
                        self.assertEqual(seen, rows)
                self.keys("C-c")
                self.see(stage + "-close", "2 records", "empty pipeline")

    def test_progress_large_reader(self):
        # The prompt only reads a prefix. The separate GiB test scans every byte.
        path = self.d / "big.ndjson"
        self.make_large(path, 1)
        with path.open("ab") as f:
            f.truncate(101 * 1024**2)
        self.start("big.ndjson")
        self.see("estimate", "About 25856 rows", "sample", "101.0 MiB")

    def test_progress_consuming_input(self):
        self.make_large(self.d / "two.ndjson", 2)
        reader = self.d / "pause-at-half"
        reader.write_text("#!/bin/sh\nset -eu\ndd bs=4096 count=256 of=/dev/null 2>/dev/null\n"
                          "while ! test -f resume; do sleep .02; done\ncat >/dev/null\n"
                          "printf '{\"done\":true}\\n'\n")
        reader.chmod(0o700)
        self.start("-p", "!pause-at-half | totable", "two.ndjson")
        self.see("half", "pause-at-half.*running", "read 50%", "totable.*stale")
        self.keys("?")
        self.see("help", "Keyboard Help")
        self.keys("Escape", "Tab", "End")
        self.see("pending", "Waiting for output", "read 50%")
        (self.d / "resume").touch()
        self.see("complete", "totable.*cached", "done", absent=("read 50%", "running", "Waiting for output"))

    def failed_delivery(self):
        program = self.d / "delivery"
        program.write_text('#!/bin/sh\necho attempt >> calls\necho "not delivered" >&2\nexit 3\n')
        program.chmod(0o700)
        self.start("-p", "sort -k name | !delivery", "orders.csv")
        self.see("first", "ERROR at stage 3", "not delivered")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n")

    def test_failed_after_file_change(self):
        self.failed_delivery()
        (self.d / "other.csv").write_text("name,price\nLondon,12\n")
        self.keys("i", "a", "other.csv", "Enter")
        self.see("new", "other.csv", "sort.*1 cached", "press r", "delivery.*stale")
        with (self.d / "orders.csv").open("a") as f:
            f.write("Brussels,8\n")
        self.keys("i", "Up", "Enter")
        self.see("changed", "orders.csv", "sort.*4 cached", "press r", "delivery.*stale")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n")
        self.keys("r")
        self.see("explicit", "ERROR at stage 3", "not delivered")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 2)

    def test_failed_after_history(self):
        self.failed_delivery()
        self.keys("k", "e", "C-u", "-k price", "Enter")
        self.see("direct", "sort.*3 cached", "-k price", "delivery.*ERROR")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 2)
        self.keys("u")
        self.see("undo", "sort.*3 cached", "-k name", "press r", "delivery.*stale")
        self.keys("C-r")
        self.see("redo", "sort.*3 cached", "-k price", "press r", "delivery.*stale")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 2)
        self.keys("j", "r")
        self.see("explicit", "ERROR at stage 3", "not delivered")
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 3)

    def test_notice_wrap_words(self):
        self.csv()
        self.keys("a")
        self.paste("recs sort -k name <orders.csv")
        self.keys("Enter")
        self.see("words", "Input redirection", "supply FILE", "^ +separately\\.$", "Stage 2")

    def test_spotlight_early_keys(self):
        self.csv()
        self.keys("Tab", "l", "F", "End", "Enter")
        self.see("last", "Edit: grep", "Args .*東京", "Output preview · 1 row")
        self.keys("C-c", "F", "Down", "Up", "Enter")
        self.see("first", "Edit: grep", "Args .*Paris", "Output preview · 2 rows")
        self.keys("C-c", "F", "c")
        self.see("group", "Edit: collate", "-k name")
        self.keys("C-c", "F", "s")
        self.see("sort", "Edit: sort", "-k name")
        self.keys("C-c", "F", "End", "Escape")
        self.see("cancel", "Column name", "3 records", absent=("Field Spotlight", "Waiting", "Edit:"))

    def test_preview_early_keys(self):
        self.csv()
        self.keys("e", "Tab", "Tab", "End", "Enter")
        self.see("final", "Record #3 of 3", "Paris", "price.*7", absent=("No sample", "Waiting for"))
        self.keys("C-c", "a", "Tab", "j", "Enter")
        self.see("middle", "Record #2 of 3", "Paris", "price.*3")
        self.keys("C-c", "e", "Tab", "End", "Tab", "Enter")
        self.see("changed-tab", "Record #1 of 3", "東京", absent=("No sample",))
        self.keys("C-c", "a", "Tab", "End", "Enter", "Escape")
        self.see("cancel", "Search", "Input sample · 3 rows", absent=("Record #", "Waiting", "No sample"))

    def test_preview_early_input_wait(self):
        self.make_counter(wait=True)
        self.start("-p", "!observe", "orders.csv")
        self.see("running", "observe.*running")
        self.keys("a", "topn -n 2", "Tab", "Tab", "End", "Enter")
        self.see("waiting", "Waiting for stage 2", absent=("No sample records",))
        (self.d / "ready").touch()
        self.see("arrived", "Record #2 of 2", "price.*3", absent=("Waiting", "No sample"))
        self.assertEqual((self.d / "calls").read_text(), "started\n")

    def test_retry_history_below_failure(self):
        self.failed_delivery()
        self.keys("a", "topn -n 1", "Enter")
        self.see("below", "delivery.*ERROR", "topn.*blocked")
        self.keys("u")
        self.see("removed", "ERROR at stage 3", "not delivered", absent=("topn",))
        self.keys("k", "e", "C-u", "-k price", "Enter")
        self.see("new-order", "-k price", "delivery.*ERROR", absent=("press r",))
        self.assertEqual((self.d / "calls").read_text(), "attempt\n" * 2)

    def test_retry_history_during_command(self):
        self.make_counter(wait=True)
        self.start("-p", "sort -k name | !observe", "orders.csv")
        self.see("first", "observe.*running")
        self.wait_file("calls")
        self.keys("Escape", "k", "e", "C-u", "-k price", "Enter")
        self.see("edited", "-k price", "observe.*stale", "press r")
        self.keys("j", "r")
        self.wait_file("calls", "started\n" * 2)
        self.see("second", "observe.*running")
        self.keys("u")
        self.see("undo", "-k name", "sort.*3 cached", "observe.*stale", "press r", absent=("running",))
        self.keys("C-r")
        self.see("redo", "-k price", "sort.*3 cached", "press r", absent=("running",))
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 2)
        (self.d / "ready").touch()
        self.keys("End", "r")
        self.see("finish", "3 records", "observe.*3 cached")
        self.assertEqual((self.d / "calls").read_text(), "started\n" * 3)

    def test_retry_edit_above_running(self):
        self.make_counter(wait=True)
        self.start("-p", "!observe", "orders.csv")
        self.see("first", "observe.*running")
        self.wait_file("calls")
        self.keys("A", "topn -n 2", "Enter")
        self.see("interrupted", "topn.*2 cached", "observe.*stale", "press r")
        self.assertEqual((self.d / "calls").read_text(), "started\n")
        self.keys("j", "e", "C-o", "!cat", "Enter", "Enter")
        self.see("replacement", "!cat.*2 cached", "2 records", absent=("observe", "press r"))

    def test_progress_narrow_path(self):
        self.make_large(self.d / "two.ndjson", 2)
        reader = self.d / "pause-halfway-through-the-file"
        reader.write_text("#!/bin/sh\nset -eu\ndd bs=4096 count=256 of=/dev/null 2>/dev/null\n"
                          "while ! test -f resume; do sleep .02; done\ncat\n")
        reader.chmod(0o700)
        self.start("-p", "!" + str(reader), "two.ndjson", size=(40, 15))
        self.see("half", "read 50%")
        self.resize(142, 40)
        self.see("wide", "pause-halfway-through-the-file.*read 50%")
        self.resize(80, 24)
        self.see("standard", "read 50%")
        (self.d / "resume").touch()
        self.see("done", "256 records", absent=("read 50%", "running"))

    def test_preview_waiting_then_paused(self):
        self.make_counter(wait=True)
        self.start("-p", "!cat | sort -k name", "orders.csv")
        self.see("done", "!cat.*3 cached", "sort.*3 cached")
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("resumed", "!cat.*3 cached", "sort.*3 cached")
        self.keys("k", "A", "!observe", "Enter", "Enter")
        self.see("inserted", "!observe.*running", "!cat.*stale")
        self.keys("End", "a", "topn -n 2", "Tab", "Tab", "End", "Enter")
        self.see("pending", "Waiting for stage 4", "Waiting for sample")
        (self.d / "ready").touch()
        self.see("stopped", "Upstream paused", "press r", absent=("Waiting for", "No sample records"))
        self.keys("C-c")
        self.see("back", "!observe.*3 cached", "!cat.*stale", "press r")
        self.keys("r")
        self.see("done-again", "!cat.*3 cached", "sort.*3 cached", absent=("Waiting for", "paused"))
        self.assertEqual((self.d / "calls").read_text(), "started\n")


    @staticmethod
    def make_requests(path):
        # Recreate the manual log exercise. Rotate through distinct records
        # with nested spans, multilingual names and a known error distribution.
        from collections import Counter
        from datetime import datetime, timedelta

        services = ["catalog", "baskets", "fulfillment", "indexer", "search", "payments", "tracking"]
        regions = ["Montréal", "Seattle", "東京", "Paris", "São Paulo", "서울"]
        templates = []
        for k in range(4096):
            status = 404 if k % 23 == 0 else 304 if k % 7 == 2 else 200
            if k % 97 == 0:
                status = (502, 503, 500)[k % 3]
            service = services[(k * 11 + k // 9) % len(services)]
            region = regions[(k // 3) % len(regions)]
            row = dict(
                service=service, status=status, region=region, at="TIMESTAMP", request=1234567890,
                millis=(k * 31) % 590 + 2 if status < 500 else (k * 17) % 4350 + 600,
                method=["GET", "GET", "POST", "GET", "GET", "PUT"][k % 6],
                referrer=f"https://example.org/{service}/shipment/{k}",
                url=f"/v2/{service}/receipt/{k}/detail?currency=EUR", user_agent=f"Desktop ({region})/4.{k % 11}",
                customer={"name": ["Kim", "池田", "Ri\u0301os", "Martin"][k % 4], "language": region, "account": k % 931},
                hops=[{"service": services[(k + n) % 7], "duration": ((k + n) * 23) % 500,
                       "span": f"req-{k:06d}-hop-{n:02d}"} for n in range(4 + k % 4)],
                tags=["staging", f"op-{k % 91}", service],
                detail="Retry later, gateway timed out" if status >= 500 else "response sent",
            )
            templates.append((service, status, jsonlines([row]).encode()))
        first = datetime(2026, 12, 26)
        count = 0
        failures = Counter()
        with path.open("xb") as out:
            while out.tell() < 1024**3:
                for service, status, row in templates:
                    if count % 32 == 0:
                        stamp = (first + timedelta(seconds=count // 32)).isoformat().encode()
                    if status >= 500:
                        failures[service] += 1
                    out.write(row.replace(b"TIMESTAMP", stamp).replace(b"1234567890", str(count).encode()))
                    count += 1
        return count, failures

    @unittest.skipUnless(ARGS.large, "use --large for the HTTP log exercise")
    def test_requests_dashboard(self):
        log = self.d / "December edge requests.jsonl"
        count, failures = self.make_requests(log)
        self.log(log.stat().st_size, "bytes", count, "requests", dict(failures))
        self.assertGreaterEqual(log.stat().st_size, 1024**3)
        self.start(log.name)
        self.see("warning", "Large file warning", "About .* rows")
        start = time.monotonic()
        self.keys("Enter", "Tab", "End", "Enter")
        self.see("last", f"Record #{count} of {count}", rf"request\s+{count - 1}", "user_agent",
                 "customer", "hops", timeout=420)
        self.log("seconds to last nested record", round(time.monotonic() - start, 3))
        self.keys("End")
        self.see("last-hop", "req-004095-hop-06", "tags", "›.*detail.*response sent")
        self.keys("Escape", "Tab", "a", "grep --lang fast '{{status}} >= 500'", "Enter")
        self.see("filtered", rf"grep.*{sum(failures.values())} cached", "records", timeout=420)
        self.keys("a", "collate -k service -a count", "Enter", "a", "sort -k count=-n,service", "Enter")
        self.see("ordered", "sort.*7 cached", "7 records", "payments", "fulfillment", timeout=60)
        self.keys("a", "tochart -k count --label-key service --width 43", "Enter")
        self.see("chart", "tochart.*7L cached", *(f"{key} .*{n}" for key, n in failures.items()))
        stages = self.active_stages()
        tokens = self.tokens()
        cache = self.sessions / self.active()["sessionId"] / "cache"
        rows = (cache / tokens[stages[2]["id"]]).read_text().splitlines()
        expected = sorted(failures.items(), key=lambda x: (-x[1], x[0]))
        self.assertEqual([(r["service"], r["count"]) for r in map(json.loads, rows)], expected)
        chart = (cache / tokens[stages[3]["id"]]).read_bytes()
        self.assertEqual(self.run_export(self.copied("script", "x"), timeout=420), chart)
        self.keys("S", "Gateway failures", "Enter")
        self.see("named", "Saved session Gateway failures")
        self.quit()
        self.start("-s", "Gateway failures")
        self.see("resumed", "4/4", "7 lines", "payments.*3096", "fulfillment.*1376")
        self.assertEqual(tokens, self.tokens())
        self.keys("Home", "f", "Tab", "h", "F", "End", "Enter")
        self.see("agent", "Edit: grep", r"Args .*Desktop \(서울\)/4.9")
        self.keys("Enter")
        self.see("subset", "2 grep.*344 cached", "344 records")
        self.keys("b", "Up", "Enter")
        self.see("original", r"\[main\]", "1/4", "14792 records")
        self.keys("End")
        self.see("back", "4/4", "7 lines", "payments.*3096")
        self.assertEqual(tokens[stages[-1]["id"]], self.tokens()[stages[-1]["id"]])

    def test_compact_session_heading(self):
        title = "December edge requests.jsonl"
        (self.d / title).write_text(jsonlines(EVENTS))
        self.start(title)
        self.see("source", "3 records", "東京")
        self.keys("S", "Gateway failures", "Enter")
        self.see("title", "^.*December edge requests.jsonl.*Gateway failures.*undo 0")
        self.resize(44, 15)
        self.see("compact", "^.*Dec.*Gate.*undo 0", "東京")
        self.resize(132, 41)
        self.see("expanded", "^.*December edge requests.jsonl.*Gateway failures.*undo 0")

    def test_long_branch_tab(self):
        branch = "Server errors per region " + "東京" * 23 + " last week"
        self.csv()
        self.keys("b", "n", branch, "Enter")
        self.see("active", r"\[Server errors per region.*…\]", "3 records")
        self.resize(42, 15)
        self.see("small", r"\[Server errors.*…\]", "1/1")
        self.resize(150, 40)
        self.see("wide", re.escape("[" + branch + "]"), "3 records")
        self.keys("b", "Home", "Enter")
        self.see("main", r"\[main\]", "Server errors", "3 records")

    def test_export_offline_source(self):
        self.csv()
        source = self.d / "orders.csv"
        source.rename(self.d / "moved")
        self.keys("X")
        self.see("offline", "Export pipeline", "Input unavailable", "restore", "recs fromcsv")
        self.keys("End", "Enter")
        self.see("saved", "Input unavailable", "Saved to", r"recs-pipeline-.*\.sh")
        script, = self.d.glob("recs-pipeline-*.sh")
        (self.d / "moved").rename(source)
        self.assertEqual(len(self.run_export(script.read_text()).splitlines()), 3)
        self.keys("X")
        self.see("restored", "Export pipeline", "recs fromcsv", absent=("Input unavailable", "Input changed"))

    def test_export_newer_source(self):
        self.csv()
        with (self.d / "orders.csv").open("a") as f:
            f.write("Bergen,99\n")
        script = self.copied("script", "x")
        self.see("warning", "Input changed", "press r", "3 cached")
        self.assertEqual(len(self.run_export(script).splitlines()), 4)
        self.keys("r")
        self.see("refresh", "4 cached", "Bergen")
        self.keys("X")
        self.see("new", "Export pipeline", "orders.csv", absent=("Input changed", "Input unavailable"))

    def external_path(self):
        folder = self.d / "bin 東京"
        folder.mkdir()
        path = folder / "read | orders"
        path.write_text('#!/bin/sh\nprintf "%s\\n" "$*" >> calls\ncat\n')
        path.chmod(0o700)
        return path

    def test_external_quoted_name(self):
        path = self.external_path()
        self.csv()
        self.keys("a")
        self.type("!" + shlex.quote(str(path)))
        self.see("word", "Search", "read \\| orders", absent=("Edit:", "Unclosed quote", "No match"))
        self.keys("Enter")
        self.see("draft", re.escape("Edit: !" + str(path)), r"Ctrl\+E to run", absent=("Unclosed quote",))
        self.assertFalse((self.d / "calls").exists())
        self.keys("Enter")
        self.see("result", r"!read \| orders.*3 cached", "3 records", "Paris")
        self.assertEqual((self.d / "calls").read_text(), "\n")
        script = self.compare_exports(chain=False)
        self.assertIn("read | orders", script)
        self.keys("e", "'hello world'", "Enter")
        self.see("arguments", "3 records", "hello world", "3 cached")
        self.assertEqual((self.d / "calls").read_text().splitlines()[-1], "hello world")

    def test_external_quoted_paste(self):
        path = self.external_path()
        self.csv()
        self.keys("a")
        self.paste("recs !" + shlex.quote(str(path)) + " 'two words'|recs topn -n 1")
        self.see("draft", "read \\| orders", "Enter applies 2 stages", "Args.*two words")
        self.assertFalse((self.d / "calls").exists())
        self.keys("Enter")
        self.see("result", "topn.*1 cached", "東京", "3/3", "undo 1")
        self.assertEqual((self.d / "calls").read_text(), "two words\n")
        self.compare_exports(chain=False)

    def test_external_escaped_name(self):
        path = self.external_path()
        self.csv()
        self.keys("a")
        self.type(r"!./bin\ 東京/read\ \|\ orders --verbose 'a b'")
        self.see("args", re.escape("Edit: !./bin 東京/read | orders"), "Args.*--verbose 'a b'")
        self.keys("Enter")
        self.see("result", "2/2", "3 records", "read \\| orders.*cached")
        self.assertEqual((self.d / "calls").read_text(), "--verbose a b\n")
        self.assertEqual(self.active_stages()[-1]["config"]["args"], ["--verbose", "a b"])

    def test_real_10k_js_group(self):
        path = self.d / "ten-thousand.jsonl"
        path.write_text(jsonlines([dict(group="g" + str(i % 5), value=i) for i in range(10000)]))
        start = time.monotonic()
        self.start("-p", "xform --lang js '{{doubled}} = {{value}} * 2' | collate --key group -a count", path.name)
        self.see("grouped", "xform.*10000 cached", "collate.*5 cached", "5 records", "2000", timeout=30)
        self.log("seconds including cold process launch and autosave", round(time.monotonic() - start, 3))
        self.keys("k", "Tab", "End", "Enter")
        self.see("transformed", "Record #10000 of 10000", "value.*9999", "doubled.*19998")
        self.keys("Escape", "Tab", "j")
        self.see("totals", *(rf"2000\s+g{i}\b" for i in range(5)))

    def test_growing_input_cancel(self):
        # The file was small when we opened it. Another writer appended to
        # it while we were looking at the second input.
        self.pipeline()
        (self.d / "archive.csv").write_text("name,price\nBergen,4\n")
        self.keys("i", "a", "archive.csv", "Enter")
        self.see("second", "archive.csv", "totable.*3L cached", "Bergen")
        original = self.active()
        with (self.d / "orders.csv").open("ab") as f:
            f.truncate(101 * 1024**2)
        for name, keys in [("switch", ("i", "Home", "Enter")), ("remove", ("i", "d")),
                           ("undo", ("u",))]:
            self.keys(*keys)
            self.see(name, "Large file", "orders.csv", "101.0 MiB")
            self.keys("Escape")
            if name != "undo":
                self.see(name + "-list", "Inputs", "orders.csv", "archive.csv")
                self.keys("Escape")
            self.see(name + "-back", "archive.csv", "3/3", "Bergen", "undo 1  redo 0")
            for key in ["pipeline", "cacheManifest", "undoStack"]:
                self.assertEqual(self.active()[key], original[key])
        (self.d / "orders.csv").write_text(ORDERS)
        self.keys("i", "Home", "Enter")
        self.see("available", "orders.csv", "totable.*5L cached", "東京")

    def test_growing_input_rerun_and_edit(self):
        self.start("-p", "!head -n 2 | totable", "events.jsonl")
        self.see("table", "events.jsonl", "totable.*4L cached", "Paris")
        before = self.tokens()
        with (self.d / "events.jsonl").open("w") as f:
            f.write(jsonlines([{"city": "Bergen"}, {"city": "Oslo"}]))
            f.truncate(101 * 1024**2)
        self.keys("r")
        self.see("rerun", "Large file", "events.jsonl")
        self.keys("C-c")
        self.see("retained", "events.jsonl", "totable.*4L cached", "Paris")
        self.assertEqual(self.tokens(), before)
        self.keys("A", "sort", "Enter", "-k city", "Enter")
        self.see("edit", "Large file", "events.jsonl")
        self.keys("Escape")
        self.see("returned-draft", "Edit: sort", "-k city")
        self.keys("C-c")
        self.see("unchanged", "2/2", "Paris", "undo 0", absent=("sort",))
        self.assertEqual(self.tokens(), before)
        self.keys("r", "Enter")
        self.see("rerun-confirmed", "Bergen", "Oslo", "totable.*4L cached", absent=("Paris",))
        self.assertNotEqual(self.tokens(), before)

    def test_large_vanishes_at_prompt(self):
        self.pipeline()
        before = self.active()
        big = self.d / "gone.csv"
        with big.open("wb") as f:
            f.truncate(101 * 1024**2)
        self.keys("i", "a", "gone.csv", "Enter")
        self.see("prompt", "Large file", "gone.csv")
        big.unlink()
        self.keys("Enter")
        self.see("missing", "gone.csv", "No such file")
        self.keys("Escape")
        self.see("list", "Inputs", "orders.csv", absent=("gone.csv",))
        self.keys("Escape")
        self.see("retained", "orders.csv", "totable.*5L cached", "Paris")
        self.assertEqual(self.active()["pipeline"], before["pipeline"])

    def test_growing_input_accept(self):
        self.start("-p", "!head -n 2 | totable", "events.jsonl")
        self.see("first", "totable.*4L cached", "Paris")
        (self.d / "may.jsonl").write_text(jsonlines([{"city": "Berlin"}]))
        self.keys("i", "a", "may.jsonl", "Enter")
        self.see("second", "may.jsonl", "totable.*3L cached", "Berlin")
        with (self.d / "events.jsonl").open("w") as f:
            f.write(jsonlines([{"city": "Newport"}, {"city": "Bristol"}]))
            f.truncate(101 * 1024**2)
        self.keys("u")
        self.see("history", "Large file", "events.jsonl", "selective")
        self.keys("Enter")
        self.see("applied", "events.jsonl", "Newport", "Bristol", "undo 0  redo 1",
                 "totable.*4L cached", absent=("Berlin", "Paris"))
        self.keys("A", "sort", "Enter", "-k city", "Enter")
        self.see("next-edit", "2 sort.*2 cached", "3 totable.*4L cached", "2/3",
                 "Bristol", "Newport", absent=("Large file",))
        self.keys("u")
        self.see("back", "2/2", "Newport", "Bristol", absent=("Large file",))

    def test_second_session_writer(self):
        self.pipeline()
        self.keys("S", "Monthly sales", "Enter")
        self.see("named", "Saved session Monthly sales")
        key = self.active()["sessionId"]
        self.log("open concurrent tmux window", key)
        self.tmux("new-session", "-ds", "second", "-x", "80", "-y", "24", "exec ./recs explorer")

        def second(label, *contains):
            end = time.monotonic() + ARGS.timeout
            while True:
                frame = self.tmux("capture-pane", "-p", "-t", "second")
                if all(re.search(p, frame, re.I) for p in contains):
                    return self.capture(label, frame)
                if time.monotonic() > end:
                    self.capture("failed-" + label, frame)
                    self.fail(frame)
                time.sleep(.035)

        second("second-welcome", "Welcome", "Monthly sales")
        self.tmux("send-keys", "-t", "second", "Enter")
        second("busy", "already open", "Welcome", "Monthly sales")
        result = subprocess.run(["./recs", "explorer", "-s", key], cwd=self.d, env=self.env,
                                capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn("already open", self.capture("busy-cli", result.stderr))
        self.keys("k", "f", "a", "tocsv", "Enter", "Enter")
        self.see("fork", "fork-1", "tocsv.*4L cached", "Paris")
        before = self.tokens()
        self.quit()
        self.tmux("send-keys", "-t", "second", "Enter")
        second("acquired", "fork-1", "tocsv.*4L cached", "Paris")
        self.assertEqual(self.tokens(), before)
        # Kill the second terminal. The lock should be released by the OS.
        pid = int(self.tmux("display-message", "-p", "-t", "second", "#{pane_pid}"))
        os.kill(pid, signal.SIGKILL)
        deadline = time.monotonic() + ARGS.timeout
        while "second" in self.tmux(
                "list-sessions", "-F", "#{session_name}").splitlines():
            self.assertLess(time.monotonic(), deadline)
            time.sleep(.04)
        self.start("-s", "Monthly sales")
        self.see("after-kill", "fork-1", "tocsv.*4L cached", "Paris")
        self.assertEqual(self.tokens(), before)

    def test_clean_skips_open_session(self):
        self.pipeline()
        before = self.tokens()
        path = self.sessions / self.active()["sessionId"]
        meta = json.loads((path / "meta.json").read_text())
        meta["lastAccessedAt"] = 1
        (path / "meta.json").write_text(json.dumps(meta))
        cleaned = subprocess.check_output(["./recs", "explorer", "--clean"], cwd=self.d, env=self.env, text=True)
        self.capture("clean", cleaned)
        self.assertTrue(path.exists())
        self.assertEqual(self.tokens(), before)
        self.keys("k")
        self.see("safe", "sort.*cached", "2/3", "Paris")

    def test_large_prompt_long_path(self):
        folder = self.d / ("東京 archive " * 8 + "west")
        folder.mkdir()
        name = folder / "final  日誌.jsonl"
        with name.open("wb") as f:
            f.truncate(101 * 1024**2)
        self.start(str(name))
        self.see("suffix", "Large file", r"west/final  日誌.jsonl", r"› Cache all")
        self.keys("[", "[", "[", "[", "[", "[", "[", "[", "[", "[", "j")
        self.see("prefix", re.escape(str(self.d)), r"› Cache selectively")
        self.keys("]", "]", "]", "]", "]", "]", "]", "]", "]", "]", "j")
        self.see("end", r"west/final  日誌.jsonl", "› No caching")
        self.resize(68, 11)
        self.see("short", "› No caching", "Enter")
        self.resize(190, 40)
        self.see("expanded", re.escape(str(name)), "› No caching")

    def test_large_resume_declined_then_reopened(self):
        self.start("-p", "!head -n 2 | totable", "events.jsonl")
        self.see("initial", "events.jsonl", "Paris", "totable.*4L cached")
        self.quit()
        key = self.active()["sessionId"]
        with (self.d / "events.jsonl").open("a") as f:
            f.truncate(101 * 1024**2)
        self.start("-s", key)
        self.see("first", "Large file", "101.0 MiB")
        self.keys("Escape")
        self.see("cancel", "Welcome", "events.jsonl")
        self.keys("Enter")
        self.see("second", "Large file", "101.0 MiB", absent=("already open",))
        self.keys("Enter")
        self.see("guard", "head.*stale", "press r")
        self.keys("r")
        self.see("ran", "events.jsonl", "totable.*4L cached", "Paris")

    def test_schema_alignment_and_spotlight(self):
        # Three different percentage widths, a wide field name and a key
        # longer than the space available at 80x24.
        rare = "probe_operator_label_0"
        long_key = "outlet_primary_inlet_voltage_reading_2026"
        rows = [{"区": i % 4, "location": None, "plug": i if i < 10 else None,
                 long_key: "high" if i < 3 else "low"}
                for i in range(20)]
        rows[1][rare] = 42
        (self.d / "readings.jsonl").write_text(jsonlines(rows))
        self.start("readings.jsonl")
        self.see("loaded", "20 records")
        self.keys("Tab", "t", "t", "t")
        for cols in (80, 148):
            if cols != 80:
                self.resize(cols, 38)
            frame = self.see("schema-" + str(cols), "Filled", "100%", "50%", " 0%", " 5%", rare)
            columns = []
            for line in frame.splitlines():
                row = line.partition("│")[2]
                if "%" in row:
                    # Count cells up to and including the percent sign.
                    columns.append(len(row.split("%")[0]) + row.split("%")[0].count("区"))
            self.assertEqual(len(columns), 5)
            self.assertEqual(len(set(columns)), 1, frame)
        self.resize(80, 24)
        self.keys("End", "Enter")
        self.see("rare", "Field Spotlight", rare, "20 records", "42", "5.0%")
        self.keys("q", "k", "F")
        self.see("long", "Field Spotlight", long_key, "20 records", "2 unique", "85.0%")
        self.keys("j", "Enter")
        self.see("draft", "Edit: grep", "high", long_key)
        self.keys("Enter")
        self.see("subset", "grep.*3 cached", "3 records")
        self.keys("u", "Tab")
        self.see("undone", "20 records", "schema", "field 1/5")
        self.keys("Enter", "c", "Enter")
        self.see("groups", "collate.*4 cached", "4 records")

    def test_real_50k_js_filter(self):
        data = self.d / "readings.jsonl"
        data.write_text(jsonlines([{"x": i} for i in range(50000)]))
        start = time.monotonic()
        self.start("-p", "grep --lang js '{{x}} >= 25000'", data.name)
        self.see("start", "grep", "running|25000 cached")
        self.keys("?")
        self.see("responsive", "Help", "Move", "Esc")
        self.keys("q")
        self.see("first-value", "grep.*25000 cached", "25000 records", r"1\s+25000\b", timeout=45)
        self.log("seconds including help and autosave", round(time.monotonic() - start, 3))
        self.keys("Tab", "End", "Enter")
        self.see("last-value", "Record #25000 of 25000", "49999")

    def test_chart_label_cells(self):
        labels = ["中央駅", "Malmo", "서울역", "e\u0301te\u0301", "Montréal"]
        path = self.d / "trains.ndjson"
        path.write_text(jsonlines([dict(station=label, minutes=10 + i) for i, label in enumerate(labels)]))
        self.start("-p", "tochart -k minutes --label-key station --width 34 --color", path.name)

        def aligned(label, *patterns):
            pane = self.see(label, *patterns, *(re.escape(name) + " +█" for name in labels))
            starts = []
            for line in pane.splitlines():
                if "█" not in line:
                    continue
                lead = line.split("█", 1)[0].split("│")[-1]
                starts.append(len(lead) + sum(ch in "中央駅서울역" for ch in lead) - lead.count("\u0301"))
            self.assertEqual(len(starts), len(labels))
            self.assertEqual(len(set(starts)), 1, pane)

        aligned("result", "tochart.*5L cached")
        original = self.tokens()
        self.keys("e")
        self.resize(148, 40)
        aligned("draft", "Output preview · 5 rows")
        self.keys("C-c")
        self.resize(80, 24)
        aligned("returned", "5 lines")
        self.quit()
        self.start("-s", self.active()["sessionId"])
        aligned("restored", "5 lines")
        self.assertEqual(self.tokens(), original)
        # Changing the inspector's padding must not affect exported or downstream bytes.
        script = self.copied("script", "x")
        raw = subprocess.check_output(["bash", "-c", script], cwd=self.d, env=self.env)
        saved = self.active()
        token = original[saved["pipeline"]["cursorStageId"]]
        self.assertEqual(raw, (self.sessions / saved["sessionId"] / "cache" / token).read_bytes())
        self.keys("a", "!cat", "Enter", "Enter")
        self.see("after", "cat.*5L cached", "5 lines")
        self.assertEqual(raw, (self.sessions / saved["sessionId"] / "cache" /
                               self.tokens()[self.active()["pipeline"]["cursorStageId"]]).read_bytes())

    def test_remember_draft_at_size_prompt(self):
        self.start("-p", "!head -n 2 | sort -k city", "events.jsonl")
        self.see("original", "sort.*2 cached", "Paris", "東京")
        original = self.active()
        with (self.d / "events.jsonl").open("ab") as f:
            f.truncate(101 * 1024**2)
        self.keys("e", "C-u", "-k price=-s", "Left", "Enter")
        self.see("confirm", "Large file", "101.0 MiB")
        self.keys("Escape")
        self.see("draft", "Edit: sort", r"price=-▏s")
        self.assertEqual(self.active()["pipeline"], original["pipeline"])
        self.keys("C-d", "n")
        self.see("corrected", "price=-n")
        self.keys("Enter", "Enter")
        self.see("accepted", "sort.*2 cached", "price=-n", "undo 1", "Paris", "東京")
        with (self.d / "events.jsonl").open("ab") as f:
            f.truncate(103 * 1024**2)
        self.keys("a", "sort -k city|")
        self.see("pipe-prompt", "Large file", "103.0 MiB")
        self.keys("C-c")
        self.see("piped-draft", "Edit: sort", r"-k city▏")
        self.keys("|", "Enter")
        self.see("next", "Add Stage", "recs ")
        self.keys("totable", "Enter", "Enter")
        self.see("done", "4/4", "totable.*4L cached", "undo 3", "Paris")

    def test_draft_size_prompt_resets_preview_permission(self):
        program = self.d / "once"
        program.write_text('#!/bin/sh\necho "$1" >> started\nhead -n 2\n')
        program.chmod(0o700)
        self.start("events.jsonl")
        self.see("original", "3 records")
        self.keys("a", "!once 'typed once'", "C-e")
        self.see("sample", "Output preview · 2 rows", "Paris")
        self.assertEqual((self.d / "started").read_text(), "typed once\n")
        with (self.d / "events.jsonl").open("ab") as f:
            f.truncate(101 * 1024**2)
        self.keys("Enter")
        self.see("large", "Large file", "events.jsonl")
        self.keys("Escape")
        self.see("preserved", "Edit: !once", "'typed once'", "Ctrl\\+E to run a sample")
        self.assertEqual((self.d / "started").read_text(), "typed once\n")
        self.keys("Enter", "Enter")
        self.see("result", "once.*2 cached", "Paris", "東京")
        self.assertEqual((self.d / "started").read_text(), "typed once\n" * 2)

    def test_chart_label_outside_page(self):
        rows = [dict(station="大阪駅構内", changes=5)]
        rows.extend(dict(station=f"S{i:03}", changes=i % 8 + 1) for i in range(1, 410))
        (self.d / "counts.ndjson").write_text(jsonlines(rows))
        self.start("-p", "tochart -k changes --label-key station --no-color --width 34", "counts.ndjson")
        first = self.see("top", "大阪駅構内  █", "S001  █", "410 lines")
        bar = next(line.index("█") for line in first.splitlines() if "S001" in line)
        self.assertEqual(bar, next(line.index("█") + 5 for line in first.splitlines() if "大阪駅構内" in line))
        self.keys("Tab", "End")
        last = self.see("bottom", "S409  █", "410/410", absent=("大阪駅構内",))
        self.assertEqual(bar, next(line.index("█") for line in last.splitlines() if "S409" in line))

    @unittest.skipUnless(os.name == "posix", "Unix process groups")
    def test_cancel_stage_process_group(self):
        # Checking the grandchild's advisory lock works even before the OS
        # has reaped its PID. A failed build cannot leave the probe running.
        import fcntl
        child = self.d / "writer.py"
        child.write_text(
            "import os, fcntl, pathlib, time\n"
            "with open('working', 'w') as f:\n"
            "    fcntl.flock(f, fcntl.LOCK_EX)\n"
            "    pathlib.Path('owner').write_text(f'{os.getppid()} {os.getpgrp()}\\n')\n"
            "    until = time.monotonic() + 40\n"
            "    while time.monotonic() < until and pathlib.Path('writer.py').exists():\n"
            "        time.sleep(.04)\n")
        stage = self.d / "two-processes"
        stage.write_text("#!/bin/sh\npython3 writer.py &\nwait\n")
        stage.chmod(0o700)
        self.start("-p", "!two-processes | totable", "events.jsonl")
        self.see("running", "two-processes.*running", "totable.*stale")
        parent, group = map(int, self.wait_file("owner").split())
        self.log("parent and child process group", parent, group)
        self.assertEqual(parent, group)
        with (self.d / "working").open("r+") as lock:
            with self.assertRaises(BlockingIOError):
                fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
            self.keys("Escape")
            self.see("stopped", "Cancelled", "two-processes.*stale")
            until = time.monotonic() + 4
            while True:
                try:
                    fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
                    break
                except BlockingIOError:
                    self.assertLess(time.monotonic(), until, "child retained its open files")
                    time.sleep(.035)

    def test_chart_multi_series_padding(self):
        rows = [
            dict(stop="東京大阪名古屋", late=7, year=0),
            dict(stop="Oslo", late=0, year=-1),
            dict(stop="中央駅", late=-1, year=0),
            dict(stop="Bern", late=6, year=8),
        ]
        for row in rows:
            row["2025"] = row.pop("year")
        data = self.d / "trains.jsonl"
        data.write_text(jsonlines(rows))
        args = ["tochart", "-k", "late,2025", "--label-key", "stop", "--width", "40",
                "--title", "Report  2025", "--no-color"]
        raw = subprocess.check_output(["./recs", *args], cwd=self.d, env=self.env,
                                      input=data.read_bytes()).decode().splitlines()
        self.assertEqual(len(raw), 12)

        def verify(label, prompt, skip):
            pane = self.see(label, prompt, "東京大阪名古屋", "Oslo", "中央駅", "Bern", "Report  2025")
            body = [line.split("│")[-1][skip:] for line in pane.splitlines() if "│" in line]
            at = next(i for i, line in enumerate(body) if "Report  2025" in line)
            body = body[at:at + 12]
            self.assertEqual(body[:4], raw[:4], "Title and numeric legend must retain their exact padding")
            # First series labels use 7, 0, 3 or 0 extra display cells.
            wide = [7, 0, 0, 0, 3, 0, 0, 0]
            for i, extra in enumerate(wide, 4):
                self.assertEqual(body[i], " " * (7 - extra) + raw[i], f"line {i + 1}")

        self.start("-p", shlex.join(args), data.name)
        verify("chart", "tochart.*12L cached", 1)
        self.resize(156, 52)
        self.keys("e")
        verify("preview", "Output preview · 12 rows", 3)
        self.keys("C-c")
        self.quit()
        self.start("-s", self.active()["sessionId"])
        verify("again", "tochart.*12L cached", 1)

    def test_quick_count_column(self):
        (self.d / "counts.jsonl").write_text(jsonlines([{"count": v} for v in (7, 7, 9)]))
        self.start("counts.jsonl")
        self.see("source", "3 records", "count")
        self.keys("Tab", "l", "c", "Enter")
        self.see("groups", "collate.*2 cached", "group_size", "count", "7", "9")
        token = self.tokens()[self.active_stages()[0]["id"]]
        data = (self.sessions / self.active()["sessionId"] / "cache" / token).read_text()
        grouped = {r["count"]: r["group_size"] for r in map(json.loads, data.splitlines())}
        self.assertEqual(grouped, {7: 2, 9: 1})
        self.compare_exports()

    def test_quick_fuzzy_column(self):
        rows = [{"@name": v, "name": "other"} for v in ("north", "north", "south")]
        (self.d / "fuzzy.jsonl").write_text(jsonlines(rows))
        self.start("fuzzy.jsonl")
        self.see("source", "3 records", "@name")
        self.keys("Tab", "l")
        for key in ("s", "c"):
            self.keys(key)
            self.see("reserved-" + key, "Rename", "reserved", absent=("Edit:",))
            self.assertEqual(self.active_stages(), [])
        self.keys("g", "Enter")
        self.see("only-first", "2 cached", "north", absent=("south",))
        self.compare_exports(chain=False)

    def test_quick_array_like_column(self):
        rows = [{"#0": n, "#id": who} for n, who in [(2, "A"), (1, "B"), (2, "A")]]
        (self.d / "headers.jsonl").write_text(jsonlines(rows))
        self.start("headers.jsonl")
        self.see("headers", "3 records", "#0", "#id")
        self.keys("Tab", "l", "c")
        self.see("array", "Rename", "array index", absent=("Edit:",))
        self.assertEqual(self.active_stages(), [])
        self.keys("s", "Enter")
        self.see("sort", "sort.*3 cached", "#0", r"› 1 +1 +B")
        self.keys("u")
        self.see("original", "empty pipeline", "3 records")
        self.keys("Tab", "l", "l", "c", "Enter")
        self.see("grouped", "collate.*2 cached", "#id", "count", "A +2", "B +1")
        self.compare_exports()

    def group_input(self):
        rows = [{"thread": t, "host": h, "count": n, "city": c} for t, h, n, c in [
            ("A", "X", 2, "Paris"), ("A", "Y", 3, "Tokyo"),
            ("B", "X", 4, "Perth"), ("B", "Y", 5, "Rome")]]
        (self.d / "groups.jsonl").write_text(jsonlines(rows))
        return "groups.jsonl"

    def test_multiplex_example(self):
        self.start(self.group_input(), size=(136, 46))
        self.see("input", "4 records", "Paris")
        self.keys("a", "multiplex", "Enter")
        help_text = self.see("help", "Edit: multiplex", r"recs multiplex \[options\] recs-",
                             r"\$ recs multiplex -k thread recs-topn -n 1",
                             absent=(" -- recs", "--output-file-key", "--output-file-eval"))
        args = re.search(r"\$ recs multiplex (.+)", help_text)[1].strip()
        self.type(args)
        self.see("preview", "Output preview · 2 rows", absent=(r"Ctrl\+E to run",))
        self.keys("Enter")
        self.see("groups", "multiplex.*2 cached", "Paris", "Perth", absent=("Tokyo", "Rome"))
        self.compare_exports()

    def test_multiplex_old_sessions(self):
        self.start("-p", "multiplex -k thread -- recs topn -n 1", self.group_input())
        self.see("ts", "multiplex.*2 cached", "Paris", "Perth", absent=("Tokyo", "Rome"))
        script = self.compare_exports()
        self.assertIn("recs multiplex -k thread recs-topn -n 1", script)
        self.keys("e", "C-u", "-k host topn -n 1", "Enter")
        self.see("short", "multiplex.*2 cached", "Tokyo", absent=("Perth", "Rome"))
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("resumed", "multiplex.*2 cached", "Tokyo")
        self.rerun_cached()
        self.see("refreshed", "multiplex.*2 cached", "Tokyo", absent=("Perth", "Rome"))
        self.assertIn("recs multiplex -k host recs-topn -n 1", self.compare_exports())

    def test_multiplex_output_kind(self):
        self.start("-p", "multiplex -k thread recs-tocsv -k host,count", self.group_input())
        self.see("rendered", "multiplex.*6L cached", "6 lines · text", "host,count", "X,2", "Y,5")
        self.compare_exports()
        self.keys("e", "C-u", "-k thread -- recs grep --lang fast '{{count}} > 2'", "Enter")
        self.see("rows", "3 records · table", "Rome", "Tokyo", absent=("Paris",))
        self.compare_exports()

    def test_multiplex_language(self):
        program = """multiplex -k thread -- recs xform 'r.set("out",r.get("count")+1)'"""
        self.start("-p", program, self.group_input(), size=(142, 37))
        self.see("output", "multiplex.*4 cached", "out", "Rome", "5 +Y +6", absent=("ERROR",))
        self.assertIn("recs-xform --lang js", self.compare_exports())

    def test_toptable_output_kind(self):
        command = "-x thread -y host -v count"
        self.start("-p", "toptable " + command + " --records", self.group_input())
        self.see("records", "2 records · table", "host", "thread", '"A":2', '"B":5')
        self.compare_exports()
        self.keys("e", "C-u", command, "Enter")
        self.see("rendered", "lines · text", r"\|thread\|A\|B\|")
        self.compare_exports()
        self.keys("e", "C-u", command + " --recs", "Enter")
        self.see("alias", "2 records · table", "host", "thread")

    def test_picker_stream_examples(self):
        # Run the complete example read back from the popup. Do not let the
        # shell quietly handle redirects or supply a second copy of the input.
        from ts import books
        books(self.d)
        shutil.copyfile(ROOT / "tests/fixtures/test-capture1.pcap", self.d / "net.pcap")
        (self.d / "locations.jsonl").write_text('{"city":"Paris","region":"France"}\n')
        data = jsonlines([dict(name="Ada", host="X", city="Paris", price=5,
                               state="WA", priority="high", count=2)])
        log = '127.0.0.1 - - [10/Oct/2000:13:55:36 -0700] "GET /here HTTP/1.0" 200 2326 "-" "Agent"\n'
        xfer = 'Mon Oct  1 17:09:23 2001 0 127.0.0.1 2611 here.zip a _ o r local ftp 0 * c\n'
        self.start("events.jsonl", size=(152, 52))
        self.see("source", "3 records", "東京")
        cases = [
            ("fromapache", "apache.log", [log, log], "here"),
            ("fromxferlog", "server.log", [xfer], "17:09:23"),
            ("fromjsonarray", "array.txt", ['[{"name":"Ada","age":35}]'] * 2, "Ada"),
            ("fromkv", "stats.log", ["city Paris\nEND\n", "city=Paris\nEND\n"], "Paris"),
            ("fromxml", "items.txt", ["<items><item><id>23</id></item></items>"] * 2, "23"),
            ("fromtcpdump", "net.pcap", [None, None], "2 records"),
            ("fromxls", "data-sheets.xlsx", [None, None], "Alice"),
            ("join", "places.jsonl", [data], "France"),
            ("topn", "places.jsonl", [data, data], "Ada"),
            ("tocsv", "places.jsonl", [data, data], "Ada"),
            ("tojsonarray", "places.jsonl", [data], "Ada"),
            ("toprettyprint", "places.jsonl", [data, data], "Ada"),
            ("toptable", "places.jsonl", [data, data], "high"),
        ]
        examples = []
        for op, filename, inputs, marker in cases:
            with self.subTest(stage=op):
                self.keys("a", op, "Enter")
                help_text = self.see(op, rf"Edit: {op} ")
                commands = re.findall(r"^ +\$ (.+)", help_text, flags=re.M)
                self.keys("C-c")
                self.see("dismiss-" + op, "empty pipeline", "東京")
                self.assertEqual(len(inputs), len(commands), commands)
                examples.extend((op, filename, marker, source, command, i)
                                for i, (source, command) in enumerate(zip(inputs, commands)))
        for op, filename, marker, source, command, i in examples:
            with self.subTest(example=command):
                if source is not None:
                    (self.d / filename).write_text(source)
                self.assertEqual(shlex.split(command)[:2], ["recs", op])
                self.assertNotRegex(command, r"[<>|]|://|file:|/var/|\$\(|\.\.\.")
                self.start("-p", command, filename, size=(152, 36))
                self.see(f"{op}-{i}", rf"1 {op} .*cached", re.escape(marker),
                         absent=("ERROR", "Can't open", "cached!"))
                if op == "fromxferlog":
                    self.keys("Tab", "Enter")
                    self.see("transfer", "Record #1", "filename", r"here\.zip")

    def test_multiplex_filename(self):
        self.start("-p", "multiplex --filename-key src -k thread recs-topn -n 1", self.group_input(), size=(125, 30))
        self.see("pipe", "multiplex.*2 cached", "src", "Paris", "Perth", absent=("ERROR",))
        self.compare_exports()

    def test_multiplex_inline_flag(self):
        self.start("-p", "multiplex --key=thread recs-tocsv -k host,count", self.group_input())
        self.see("csv", "multiplex.*6L cached", "6 lines · text", "X,2", "Y,5")
        self.compare_exports()

    def test_group_example_options(self):
        (self.d / "items.jsonl").write_text('{"hosts":"X;Y","items":["A","B"]}\n')
        self.start("items.jsonl", size=(145, 68))
        self.see("input", "1 record")
        self.keys("a", "collate", "Enter")
        self.see("collate", "Edit: collate", "--clumper", absent=("--perfect",))
        self.keys("C-c", "a", "decollate", "Enter")
        doc = self.see("decollate", "Edit: decollate", "--dldeaggregator", absent=("--only",))
        self.assertNotIn("-D ", doc)
        commands = re.findall(r"^ +\$ (recs decollate .+)", doc, re.M)
        self.assertEqual(len(commands), 2)
        for index, (command, field, values) in enumerate(zip(commands, ["host", "item"], ["XY", "AB"])):
            self.start("-p", command, "items.jsonl")
            self.see(f"run-{index}", "decollate.*2 cached", "2 records", absent=("ERROR", "Can't open"))
            saved = self.active()
            token = self.tokens()[self.active_stages()[0]["id"]]
            result = (self.sessions / saved["sessionId"] / "cache" / token).read_text()
            self.assertEqual([r[field] for r in map(json.loads, result.splitlines())], list(values))

    def test_multiplex_key_language_text(self):
        prefix = "multiplex --lang js --dlkey 'odd={{count}}%2' "
        self.start("-p", prefix + "recs-tocsv -k count", self.group_input())
        self.see("csv", "multiplex.*6L cached", "6 lines · text", "count", absent=("Invalid JSON",))
        self.assertIn("recs-tocsv -k count", self.compare_exports())
        self.keys("e", "C-u", "--lang js -K 'odd={{count}}%2' -- recs collate -a count", "C-e")
        self.see("draft", "Output preview · 2 rows", "count", "odd")
        self.keys("Enter")
        self.see("legacy", "2 records · table", "odd")
        self.assertIn("recs-collate --lang js -a count", self.compare_exports())

    def test_multiplex_key_language_export(self):
        program = "multiplex --lang js --dlkey 'odd={{count}}%2' recs-collate -a count"
        self.start("-p", program, self.group_input())
        self.see("original", "multiplex.*2 cached", "odd")
        self.assertIn("recs-collate --lang js -a count", self.compare_exports())

    def test_multiplex_key_language_independent(self):
        program = "multiplex --lang=js -K 'odd={{count}}%2' -- recs grep --lang fast '{{count}} > 3'"
        self.start("-p", program, self.group_input(), size=(150, 35))
        self.see("filter", "multiplex.*2 cached", "odd", "Rome", "Perth", absent=("Tokyo",))
        export = self.compare_exports()
        self.assertIn("recs multiplex --lang js -K", export)
        self.assertIn("recs-grep --lang fast", export)
        self.keys("e", "C-u", "-k thread -l js recs-tocsv -k count", "Enter")
        self.see("alias", "multiplex.*6L cached", "6 lines · text")
        self.assertIn("multiplex --lang js -k thread recs-tocsv", self.compare_exports())

    def test_multiplex_key_language_defaults(self):
        program = "multiplex --dlkey='odd={{count}}%2' -- recs xform 'r.set(\"out\",r.get(\"count\")+1)'"
        self.start("-p", program, self.group_input(), size=(146, 40))
        self.see("both", "multiplex.*4 cached", "odd", "out", "Rome", absent=("ERROR",))
        export = self.compare_exports()
        self.assertIn("multiplex --lang js --dlkey ", export)
        self.assertIn("recs-xform --lang js", export)
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("reopened", "4 records · table", "odd", "out")
        self.keys("e", "C-u", "--ke=thread -- recs tocsv -k host", "Enter")
        self.see("alias", "6 lines · text", "host")
        self.assertIn("multiplex --key thread recs-tocsv -k host", self.compare_exports())

    def test_resume_plain_groups(self):
        command = ("grep --lang fast '{{count}} > 2' | multiplex -k thread recs-collate -a count | "
                   "sort -k thread | tocsv -k thread,count")
        self.start("-p", command, self.group_input(), env=dict(PATH=str(self.d)))
        self.see("grouped", "3 lines · text", "A,1", "B,2")
        self.quit()
        self.start("-s", self.active()["sessionId"], env=dict(PATH=str(self.d)))
        self.see("opened", "A,1", "B,2")
        self.keys("Home", "e", "C-u", "--lang fast '{{count}} > 3'", "Enter", "End")
        self.see("smaller", "2 lines · text", "B,2", absent=("A,1", "paused"))
        self.keys("u", "End")
        self.see("undo", "A,1", "B,2")
        self.keys("C-r", "End")
        self.see("redo", "2 lines · text", "B,2", absent=("A,1",))
        self.compare_exports()

    def test_resume_plain_pivot(self):
        command = ("grep --lang fast '{{count}} > 1' | "
                   "toptable -x thread -y host -v count --records")
        self.start("-p", command, self.group_input())
        self.see("pivot", "2 records · table", '"A":2', '"B":5')
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("opened", '"A":2', '"B":5')
        self.keys("Home", "e", "C-u", "--lang fast '{{count}} > 4'", "Enter", "End")
        self.see("smaller", "1 record", '"B":5', absent=('"A":2', "paused"))
        self.compare_exports()

    def test_runtime_missing_in_group(self):
        args = "--lang js --dlkey 'odd={{count}}%2' recs-tocsv -k count"
        self.start("-p", "multiplex " + args, self.group_input(), env=dict(PATH=str(self.d)))
        self.see("group", "ERROR at stage 1", "Node", "RECS_SNIPPET_NODE", "multiplex")
        self.keys("e", "C-e")
        self.see("preview", "Output preview", "Node")
        self.keys("C-u", "-k thread recs-tocsv -k count", "Enter")
        self.see("repaired", "6 lines · text", absent=("Node", "ERROR"))

    def test_runtime_missing_direct(self):
        self.start("-p", "grep --lang js 'r.get(\"count\")' | totable", self.group_input(),
                   env=dict(PATH=str(self.d)))
        self.see("js", "ERROR at stage 1", "Node", "RECS_SNIPPET_NODE", "totable")
        self.keys("Home", "e", "C-u", "--lang python 'True'", "Enter")
        self.see("python", "ERROR at stage 1", "Python", "RECS_SNIPPET_PYTHON3", absent=("Node",))
        self.keys("e", "C-u", "--lang fast '{{count}} > 3'", "Enter", "End")
        self.see("working", "4 lines · text", "Rome", "Perth", absent=("Node", "Python", "ERROR"))

    def test_multiplex_child_equals(self):
        self.start("-p", "multiplex -k thread recs-topn --topn=1", self.group_input())
        self.see("top", "2 records", "Paris", "Perth", absent=("Tokyo",))
        self.assertIn("recs-topn --topn 1", self.compare_exports())
        self.keys("e", "C-u", "-k thread -- recs collate --aggregator=count", "Enter")
        self.see("count", "2 records", "thread", "count", absent=("Tokyo", "Perth"))
        self.assertIn("recs-collate --lang js --aggregator count", self.compare_exports())
        self.keys("e", "C-u", "--key=thread recs-sort --key=count=-n", "Enter")
        pane = self.see("sorted", "4 records", "Tokyo", "Paris")
        self.assertLess(pane.index("Tokyo"), pane.index("Paris"))
        self.assertIn("recs-sort --key count=-n", self.compare_exports())

    def test_multiplex_script_confirmation(self):
        program = ("grep --lang fast '{{count}} > 1' | "
                   "multiplex -k thread recs-xform --lang js 'r.set(\"extra\",1)'")
        self.start("-p", program, self.group_input())
        self.see("all", "4 records", "extra")
        self.quit()
        self.start("-s", self.active()["sessionId"])
        self.see("opened", "4 records", "extra")
        self.keys("Home", "e", "C-u", "--lang fast '{{count}} > 3'", "Enter", "End")
        self.see("paused", "multiplex.*stale", "press r", absent=("extra +1",))
        self.keys("e")
        self.see("sample", r"Ctrl\+E to run")
        self.keys("C-c", "r")
        self.see("approved", "2 records", "extra", "Rome")


if __name__ == "__main__":
    tests = unittest.TestSuite(Explorer(n) for n in unittest.defaultTestLoader.getTestCaseNames(Explorer)
                               if re.search(ARGS.filter, n))
    if not tests.countTestCases():
        PARSER.error("no matching tests")
    result = unittest.TextTestRunner(verbosity=2).run(tests)
    raise SystemExit(not result.wasSuccessful())
