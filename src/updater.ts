/**
 * Auto-update system for recs.
 *
 * After each invocation, a detached background process checks for updates
 * (at most once per 24 hours). If a newer version is available, a notice
 * is printed on the next run.
 *
 * State is stored in ~/.config/recs/ (or $XDG_CONFIG_HOME/recs/).
 */

import { existsSync, mkdirSync, readFileSync, writeFileSync, renameSync, chmodSync, unlinkSync } from "node:fs";
import { join } from "node:path";
import { spawnSync, spawn } from "node:child_process";
import pkg from "../package.json";

const REPO = "benbernard/RecordStream";
const CHECK_INTERVAL_MS = 24 * 60 * 60 * 1000; // 24 hours

// ── Config directory ────────────────────────────────────────────

export function getConfigDir(): string {
  const xdg = process.env["XDG_CONFIG_HOME"];
  const home = process.env["HOME"] ?? process.env["USERPROFILE"] ?? "";
  const base = xdg || join(home, ".config");
  return join(base, "recs");
}

export function ensureConfigDir(): string {
  const dir = getConfigDir();
  if (!existsSync(dir)) {
    mkdirSync(dir, { recursive: true });
  }
  return dir;
}

// ── Version helpers ─────────────────────────────────────────────

export function getCurrentVersion(): string {
  return pkg.version;
}

/**
 * Compare two semver strings. Returns:
 *   -1 if a < b
 *    0 if a === b
 *    1 if a > b
 */
export function compareVersions(a: string, b: string): number {
  const pa = a.replace(/^v/, "").split(".").map(Number);
  const pb = b.replace(/^v/, "").split(".").map(Number);

  for (let i = 0; i < Math.max(pa.length, pb.length); i++) {
    const va = pa[i] ?? 0;
    const vb = pb[i] ?? 0;
    if (va < vb) return -1;
    if (va > vb) return 1;
  }
  return 0;
}

// ── Update check state ──────────────────────────────────────────

export function getLastCheckTime(configDir: string): number {
  const checkFile = join(configDir, "last-update-check");
  try {
    const content = readFileSync(checkFile, "utf-8").trim();
    return parseInt(content, 10) || 0;
  } catch {
    return 0;
  }
}

export function shouldCheck(configDir: string): boolean {
  const lastCheck = getLastCheckTime(configDir);
  return Date.now() - lastCheck > CHECK_INTERVAL_MS;
}

export function setLastCheckTime(configDir: string, time: number): void {
  const checkFile = join(configDir, "last-update-check");
  writeFileSync(checkFile, String(time), "utf-8");
}

export interface UpdateInfo {
  version: string;
  checkedAt: number;
}

export function getAvailableUpdate(configDir: string): UpdateInfo | null {
  const updateFile = join(configDir, "update-available");
  try {
    const content = readFileSync(updateFile, "utf-8");
    return JSON.parse(content) as UpdateInfo;
  } catch {
    return null;
  }
}

export function setAvailableUpdate(configDir: string, info: UpdateInfo | null): void {
  const updateFile = join(configDir, "update-available");
  if (info === null) {
    try {
      unlinkSync(updateFile);
    } catch {
      // File didn't exist
    }
  } else {
    writeFileSync(updateFile, JSON.stringify(info), "utf-8");
  }
}

export function clearAvailableUpdate(configDir: string): void {
  setAvailableUpdate(configDir, null);
}

// ── Network check ───────────────────────────────────────────────

export interface LatestReleaseInfo {
  tagName: string;
  version: string;
}

/**
 * Fetch the latest release version from GitHub.
 * Returns null on any network or parsing error (silent failure is intentional
 * for a background update check).
 */
export async function fetchLatestRelease(): Promise<LatestReleaseInfo | null> {
  try {
    const url = `https://api.github.com/repos/${REPO}/releases/latest`;
    const response = await fetch(url, {
      headers: { "Accept": "application/vnd.github.v3+json" },
      signal: AbortSignal.timeout(10000),
    });
    if (!response.ok) return null;

    const data = await response.json() as { tag_name?: string };
    const tagName = data.tag_name;
    if (!tagName) return null;

    return {
      tagName,
      version: tagName.replace(/^v/, ""),
    };
  } catch {
    return null;
  }
}

// ── Background check logic ──────────────────────────────────────

/**
 * Perform the background update check. Called in a detached subprocess.
 * Checks if enough time has passed, fetches latest release, writes state.
 */
export async function performUpdateCheck(): Promise<void> {
  const configDir = ensureConfigDir();
  const now = Date.now();

  // The process that started this one recorded the time of the check
  // already. Record it here as well for a check that was started by hand.
  setLastCheckTime(configDir, now);

  const latest = await fetchLatestRelease();
  if (!latest) return;

  const current = getCurrentVersion();
  if (compareVersions(latest.version, current) > 0) {
    setAvailableUpdate(configDir, {
      version: latest.version,
      checkedAt: now,
    });
  } else {
    // Current version is up to date; clear any stale notice
    clearAvailableUpdate(configDir);
  }
}

// ── Startup notice ──────────────────────────────────────────────

/**
 * Check for a pending update notice and print to stderr if found.
 * Returns the update info if an update is available.
 */
export function printUpdateNotice(): UpdateInfo | null {
  try {
    const configDir = getConfigDir();
    const update = getAvailableUpdate(configDir);
    if (!update) return null;

    const current = getCurrentVersion();
    process.stderr.write(
      `recs v${update.version} available (current: v${current}). Run: recs --update\n`
    );
    return update;
  } catch {
    return null;
  }
}

// ── Self-update ─────────────────────────────────────────────────

function detectPlatform(): string {
  const os = process.platform === "darwin" ? "darwin" : "linux";
  const arch = process.arch === "arm64" ? "arm64" : "x64";
  return `${os}-${arch}`;
}

/**
 * Download and install the latest version.
 */
export async function selfUpdate(): Promise<void> {
  const latest = await fetchLatestRelease();
  if (!latest) {
    console.error("Error: Could not fetch latest release information.");
    process.exit(1);
  }

  const current = getCurrentVersion();
  if (compareVersions(latest.version, current) <= 0) {
    console.log(`Already up to date (v${current}).`);
    return;
  }

  const platform = detectPlatform();
  const assetName = `recs-${platform}`;
  const downloadUrl = `https://github.com/${REPO}/releases/download/${latest.tagName}/${assetName}`;

  console.log(`Updating recs v${current} -> v${latest.version}...`);

  try {
    const response = await fetch(downloadUrl, {
      signal: AbortSignal.timeout(60000),
    });
    if (!response.ok) {
      console.error(`Error: Download failed (HTTP ${response.status}).`);
      console.error(`URL: ${downloadUrl}`);
      process.exit(1);
    }

    const binary = new Uint8Array(await response.arrayBuffer());

    // Write to temp file, then atomic rename
    const currentPath = process.argv[0]!;
    const tmpPath = `${currentPath}.update-tmp`;

    writeFileSync(tmpPath, binary);
    chmodSync(tmpPath, 0o755);

    // Verify the new binary
    const check = spawnSync(tmpPath, ["--version"], { timeout: 5000 });
    if (check.status !== 0) {
      try { unlinkSync(tmpPath); } catch { /* best effort cleanup */ }
      console.error("Error: Downloaded binary failed verification.");
      process.exit(1);
    }

    // Atomic replace
    renameSync(tmpPath, currentPath);

    // Clear update notice
    const configDir = getConfigDir();
    clearAvailableUpdate(configDir);

    console.log(`Updated to v${latest.version}.`);
  } catch (e) {
    console.error(`Error: Update failed: ${e instanceof Error ? e.message : String(e)}`);
    process.exit(1);
  }
}

// ── Spawn background check ──────────────────────────────────────

/** Marks the detached process that performs the update check. */
export const UPDATE_CHECK_CHILD = "RECS_UPDATE_CHECK_CHILD";

/**
 * Whether this process was started to perform the background check.
 * A compiled binary receives its embedded script path as the first
 * argument, so the flag is not always the command. A process that missed
 * it ran as an ordinary command and started another check, without end.
 */
export function isUpdateCheckInvocation(
  args: string[],
  env: Record<string, string | undefined> = process.env,
): boolean {
  return Boolean(env[UPDATE_CHECK_CHILD]) || args.includes("--check-update-internal");
}

/** Whether the caller turned the update check and its notice off. */
export function updateCheckDisabled(
  args: string[],
  env: Record<string, string | undefined> = process.env,
): boolean {
  return Boolean(env["RECS_RUNTIME"]) || Boolean(env["RECS_NO_UPDATE_CHECK"])
    || args.includes("--no-update-check");
}

/**
 * Spawn a detached background process to check for updates.
 * The process is fully detached so it doesn't block the parent.
 *
 * The time of the check is recorded before the child starts. Whatever
 * happens to the child, no other check starts until the next interval.
 */
export function spawnUpdateCheck(start: typeof spawn = spawn): void {
  try {
    setLastCheckTime(ensureConfigDir(), Date.now());
    const child = start(
      process.execPath,
      [join(import.meta.dir, "..", "bin", "recs.ts"), "--check-update-internal"],
      {
        detached: true,
        stdio: "ignore",
        env: { ...process.env, [UPDATE_CHECK_CHILD]: "1" },
      },
    );
    child.unref();
  } catch {
    // Silently ignore spawn failures
  }
}
