import { describe, test, expect, beforeAll, afterAll } from "bun:test";
import { existsSync, readFileSync, rmSync, mkdtempSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { loadAllDocs } from "../../src/cli/help.ts";
import { generateManPages } from "../../scripts/generate-manpages.ts";

let MAN_DIR: string;

describe("man page generation", () => {
  beforeAll(async () => {
    MAN_DIR = mkdtempSync(join(tmpdir(), "recs-manpages-"));
    await generateManPages(MAN_DIR);
  });

  afterAll(() => {
    if (MAN_DIR && existsSync(MAN_DIR)) {
      rmSync(MAN_DIR, { recursive: true });
    }
  });

  test("generates recs.1 main man page", () => {
    expect(existsSync(join(MAN_DIR, "recs.1"))).toBe(true);
  });

  test("generates man page for every operation", () => {
    const expectedCommands = [
      "fromapache", "fromatomfeed", "fromcsv", "fromdb", "fromfixed", "fromjsonarray",
      "fromkv", "frommongo", "frommultire", "fromps", "fromre",
      "fromsplit", "fromtcpdump", "fromxferlog", "fromxls", "fromxml",
      "annotate", "assert", "chain", "collate", "decollate", "delta",
      "eval", "expandjson", "flatten", "generate", "grep", "join", "multiplex",
      "normalizetime", "parsedate", "sort", "stream2table", "substream", "topn", "xform",
      "tochart", "tocsv", "todb", "togdgraph", "tognuplot", "tohtml",
      "tojsonarray", "toprettyprint", "toptable", "totable",
    ];

    for (const cmd of expectedCommands) {
      const path = join(MAN_DIR, `recs-${cmd}.1`);
      expect(existsSync(path)).toBe(true);
    }
  });

  test("generates one man page per command plus recs.1", () => {
    const { readdirSync } = require("node:fs");
    const files = (readdirSync(MAN_DIR) as string[]).filter(
      (f: string) => f.endsWith(".1")
    );
    expect(files.length).toBe(loadAllDocs().length + 1);
  });

  test("recs.1 contains proper troff header", () => {
    const content = readFileSync(join(MAN_DIR, "recs.1"), "utf8");
    expect(content).toContain('.TH RECS 1');
    expect(content).toContain("RecordStream Manual");
  });

  test("recs.1 lists all three command categories", () => {
    const content = readFileSync(join(MAN_DIR, "recs.1"), "utf8");
    expect(content).toContain(".SH INPUT COMMANDS");
    expect(content).toContain(".SH TRANSFORM COMMANDS");
    expect(content).toContain(".SH OUTPUT COMMANDS");
  });

  test("command man pages have correct sections", () => {
    const content = readFileSync(join(MAN_DIR, "recs-grep.1"), "utf8");
    expect(content).toContain(".SH NAME");
    expect(content).toContain(".SH SYNOPSIS");
    expect(content).toContain(".SH DESCRIPTION");
    expect(content).toContain(".SH OPTIONS");
    expect(content).toContain(".SH EXAMPLES");
    expect(content).toContain(".SH SEE ALSO");
    expect(content).toContain(".SH AUTHOR");
  });

  test("command man pages use proper troff formatting", () => {
    const content = readFileSync(join(MAN_DIR, "recs-grep.1"), "utf8");
    // Bold flags with \fB...\fR
    expect(content).toContain("\\fB");
    expect(content).toContain("\\fR");
    // Option blocks use .TP macro
    expect(content).toContain(".TP");
    // Examples use .nf/.fi for no-fill
    expect(content).toContain(".nf");
    expect(content).toContain(".fi");
  });

  test("command man pages escape special characters", () => {
    const content = readFileSync(join(MAN_DIR, "recs-grep.1"), "utf8");
    // Dashes in description text should be escaped as \-
    expect(content).toContain("\\-");
  });
});
