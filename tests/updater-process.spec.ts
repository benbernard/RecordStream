// The background update check exists only in the TypeScript program:
// the native executable never starts one. This file is a .spec so that
// the native replay of tests/**/*.test.ts does not look for it.
import { describe, test, expect, beforeEach, afterEach } from "bun:test";
import { mkdtempSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import {
  getConfigDir,
  shouldCheck,
  spawnUpdateCheck,
  isUpdateCheckInvocation,
  updateCheckDisabled,
  UPDATE_CHECK_CHILD,
} from "../src/updater.ts";

// ── Background check process (issue #110) ───────────────────────

describe("background update check", () => {
  let tmpDir: string;
  let originalXdg: string | undefined;

  beforeEach(() => {
    tmpDir = mkdtempSync(join(tmpdir(), "recs-updater-spawn-"));
    originalXdg = process.env["XDG_CONFIG_HOME"];
    process.env["XDG_CONFIG_HOME"] = tmpDir;
  });

  afterEach(() => {
    if (originalXdg === undefined) delete process.env["XDG_CONFIG_HOME"];
    else process.env["XDG_CONFIG_HOME"] = originalXdg;
    rmSync(tmpDir, { recursive: true, force: true });
  });

  test("a compiled binary's child is recognized behind its script path", () => {
    // bun build --compile passes the embedded entry point first.
    expect(isUpdateCheckInvocation(["/$bunfs/root/bin/recs.ts", "--check-update-internal"], {})).toBe(true);
    expect(isUpdateCheckInvocation(["--check-update-internal"], {})).toBe(true);
    expect(isUpdateCheckInvocation(["grep", "true"], { [UPDATE_CHECK_CHILD]: "1" })).toBe(true);
    expect(isUpdateCheckInvocation(["grep", "true"], {})).toBe(false);
  });

  test("the check is recorded before the child starts and the child is marked", () => {
    const calls: { args: string[]; env: Record<string, string | undefined>; detached: boolean }[] = [];
    const start = ((_command: string, args: string[], options: { env: Record<string, string | undefined>; detached: boolean }) => {
      // Whatever becomes of the child, the next invocation must not start another.
      expect(shouldCheck(getConfigDir())).toBe(false);
      calls.push({ args, env: options.env, detached: options.detached });
      return { unref() {} };
    }) as unknown as Parameters<typeof spawnUpdateCheck>[0];

    expect(shouldCheck(getConfigDir())).toBe(true);
    spawnUpdateCheck(start);

    expect(calls.length).toBe(1);
    expect(calls[0]!.args.at(-1)).toBe("--check-update-internal");
    expect(calls[0]!.env[UPDATE_CHECK_CHILD]).toBe("1");
    expect(isUpdateCheckInvocation(["anything"], calls[0]!.env)).toBe(true);
    expect(shouldCheck(getConfigDir())).toBe(false);
  });

  test("a child that fails to start still leaves the check recorded", () => {
    const start = (() => { throw new Error("spawn failed"); }) as unknown as Parameters<typeof spawnUpdateCheck>[0];
    spawnUpdateCheck(start);
    expect(shouldCheck(getConfigDir())).toBe(false);
  });

  test("the check can be turned off by flag or environment", () => {
    expect(updateCheckDisabled(["--no-update-check", "totable"], {})).toBe(true);
    expect(updateCheckDisabled(["totable", "--no-update-check"], {})).toBe(true);
    expect(updateCheckDisabled(["totable"], { RECS_NO_UPDATE_CHECK: "1" })).toBe(true);
    expect(updateCheckDisabled(["totable"], { RECS_RUNTIME: "/checkout" })).toBe(true);
    expect(updateCheckDisabled(["totable"], {})).toBe(false);
  });

  test("the entry point runs the check for a compiled child and nothing else", () => {
    // No network: the child marker alone selects the check, the junk
    // command is never dispatched, and no further process is started.
    const result = Bun.spawnSync(
      [process.execPath, join(import.meta.dir, "..", "bin", "recs.ts"), "/$bunfs/root/bin/recs.ts", "--check-update-internal"],
      {
        env: { ...process.env, XDG_CONFIG_HOME: tmpDir, HTTPS_PROXY: "http://127.0.0.1:9", https_proxy: "http://127.0.0.1:9" },
        stdout: "pipe", stderr: "pipe", timeout: 30000,
      },
    );
    expect(result.exitCode).toBe(0);
    expect(result.stderr.toString()).toBe("");
    expect(result.stdout.toString()).toBe("");
    expect(shouldCheck(join(tmpDir, "recs"))).toBe(false);
  });

  test("--no-update-check is not passed to the command", () => {
    const result = Bun.spawnSync(
      [process.execPath, join(import.meta.dir, "..", "bin", "recs.ts"), "--no-update-check", "--version"],
      { env: { ...process.env, XDG_CONFIG_HOME: tmpDir }, stdout: "pipe", stderr: "pipe", timeout: 30000 },
    );
    expect(result.exitCode).toBe(0);
    expect(result.stdout.toString()).toMatch(/^recs \d/);
    expect(shouldCheck(join(tmpDir, "recs"))).toBe(true);
  });
});
