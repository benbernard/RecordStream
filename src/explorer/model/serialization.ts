/**
 * Pipeline export: serialize the active pipeline as a shell pipe script
 * or a recs chain command. Also provides clipboard integration.
 */

import type { PipelineState, InputSource, Stage, StageConfig } from "./types.ts";
import { getEnabledStages } from "./selectors.ts";
import { allDocs } from "../../cli/operation-registry.ts";

/**
 * Check whether an operation name is a known recs operation
 * (as opposed to an arbitrary shell command like head, jq, etc.).
 */
function isKnownRecsOp(name: string): boolean {
  return allDocs.some((d) => d.name === name);
}

/**
 * Characters that need shell escaping (in addition to single quotes).
 */
const SHELL_SPECIAL = /[^a-zA-Z0-9_\-.,/:=@+%^~]/;

/**
 * Shell-escape a single argument. Uses single quotes for most strings,
 * falls back to $'...' for strings containing single quotes.
 */
export function shellEscape(arg: string): string {
  if (arg === "") return "''";
  if (!SHELL_SPECIAL.test(arg)) return arg;
  // If no single quotes, wrap in single quotes
  if (!arg.includes("'")) return `'${arg}'`;
  // Contains single quotes: use $'...' syntax with escaped single quotes
  return "$'" + arg.replace(/\\/g, "\\\\").replace(/'/g, "\\'") + "'";
}

/**
 * Export the pipeline as a multi-line shell pipe script.
 *
 * Example output:
 * ```
 * #!/usr/bin/env bash
 * recs fromcsv --header data.csv \
 *   | recs grep 'r.age > 25' \
 *   | recs sort --key age=n \
 *   | recs totable
 * ```
 */
export function exportAsPipeScript(
  state: PipelineState,
  inputSource?: InputSource,
): string {
  const stages = getEnabledStages(state);
  if (stages.length === 0) return "#!/usr/bin/env bash\n";

  const input = inputSource ?? state.inputs.get(state.activeInputId);

  const lines = stages.map((stage) => formatStageCommand(stage));

  // Include input file path: append to first stage for from* ops, or prepend cat for others
  if (input?.source.kind === "file") {
    const firstStageOp = stages[0]!.config.operationName;
    if (firstStageOp.startsWith("from")) {
      lines[0] = `${lines[0]} ${shellEscape(input.source.path)}`;
    } else {
      lines.unshift(`cat ${shellEscape(input.source.path)}`);
    }
  }

  const shebang = "#!/usr/bin/env bash";
  const body = lines.join(" \\\n  | ");
  return `${shebang}\n${body}\n`;
}

/**
 * Export the pipeline as a single-line `recs chain` command.
 *
 * Example output:
 * ```
 * recs chain fromcsv --header \| grep 'r.age > 25' \| sort --key age=n \| totable
 * ```
 */
export function exportAsChainCommand(
  state: PipelineState,
): string {
  const stages = getEnabledStages(state);
  if (stages.length === 0) return "recs chain";

  const parts = stages.map((stage) => formatChainPart(stage));
  return `recs chain ${parts.join(" \\| ")}`;
}

/**
 * Format a stage as a shell command fragment.
 * Known recs operations get the `recs` prefix; shell commands do not.
 */
function formatStageCommand(stage: Stage): string {
  const parts = isKnownRecsOp(stage.config.operationName)
    ? ["recs", stage.config.operationName]
    : [stage.config.operationName];
  for (const arg of stage.config.args) {
    parts.push(shellEscape(arg));
  }
  return parts.join(" ");
}

/**
 * Format a stage as `<op> <args...>` for chain command (no `recs` prefix).
 */
function formatChainPart(stage: Stage): string {
  const parts = [stage.config.operationName];
  for (const arg of stage.config.args) {
    parts.push(shellEscape(arg));
  }
  return parts.join(" ");
}

/**
 * Export the pipeline as a single-line shell pipe command.
 *
 * Example output:
 * ```
 * recs fromcsv data.csv | recs grep 'r.age > 25' | head -5 | recs totable
 * ```
 */
export function exportAsOneLiner(
  state: PipelineState,
  inputSource?: InputSource,
): string {
  const stages = getEnabledStages(state);
  if (stages.length === 0) return "";

  const input = inputSource ?? state.inputs.get(state.activeInputId);
  const parts = stages.map((stage) => formatStageCommand(stage));

  if (input?.source.kind === "file") {
    const firstStageOp = stages[0]!.config.operationName;
    if (firstStageOp.startsWith("from")) {
      parts[0] = `${parts[0]} ${shellEscape(input.source.path)}`;
    } else {
      parts.unshift(`cat ${shellEscape(input.source.path)}`);
    }
  }

  return parts.join(" | ");
}

/**
 * Split a string on `|` characters that are outside single/double quotes.
 */
function splitOnUnquotedPipe(str: string): string[] {
  const segments: string[] = [];
  let current = "";
  let inSingle = false;
  let inDouble = false;
  for (let i = 0; i < str.length; i++) {
    const ch = str[i]!;
    if (ch === "'" && !inDouble) {
      inSingle = !inSingle;
      current += ch;
    } else if (ch === '"' && !inSingle) {
      inDouble = !inDouble;
      current += ch;
    } else if (ch === "|" && !inSingle && !inDouble) {
      segments.push(current);
      current = "";
    } else {
      current += ch;
    }
  }
  segments.push(current);
  return segments;
}

/**
 * Split a string on whitespace outside single/double quotes, stripping quote
 * characters from the resulting tokens.
 */
function parseTokens(str: string): string[] {
  const tokens: string[] = [];
  let current = "";
  let inSingle = false;
  let inDouble = false;

  for (let i = 0; i < str.length; i++) {
    const ch = str[i]!;
    if (ch === "'" && !inDouble) {
      inSingle = !inSingle;
    } else if (ch === '"' && !inSingle) {
      inDouble = !inDouble;
    } else if (ch === " " && !inSingle && !inDouble) {
      if (current.length > 0) {
        tokens.push(current);
        current = "";
      }
    } else {
      current += ch;
    }
  }

  if (current.length > 0) {
    tokens.push(current);
  }

  return tokens;
}

/**
 * Parse a pipeline string into an array of StageConfig objects.
 * Splits on unquoted `|`, parses each segment into operation + args.
 *
 * Supports formats like:
 * - "recs fromcsv --header data.csv | recs xform '...' | recs collate --key Model"
 * - "fromcsv --header data.csv | xform '...' | collate --key Model"
 * - "cat data.json | recs grep 'x > 1' | recs sort --key y"
 */
export function parsePipelineString(pipeline: string): StageConfig[] {
  const segments = splitOnUnquotedPipe(pipeline);
  const stages: StageConfig[] = [];

  for (const segment of segments) {
    const trimmed = segment.trim();
    if (!trimmed) continue;

    const tokens = parseTokens(trimmed);
    if (tokens.length === 0) continue;

    let opIndex = 0;
    // Skip "recs" prefix
    if (tokens[0] === "recs" && tokens.length > 1) {
      opIndex = 1;
    }
    // Skip "cat" segments (input source, not a stage)
    if (tokens[0] === "cat") continue;

    const operationName = tokens[opIndex]!;
    const args = tokens.slice(opIndex + 1);

    stages.push({ operationName, args, enabled: true });
  }

  return stages;
}

/**
 * Copy text to the system clipboard.
 *
 * Strategy 1: Platform-specific CLI tool (pbcopy on macOS, xclip on Linux).
 * Strategy 2: Write to a temp file as fallback.
 */
export async function copyToClipboard(text: string): Promise<boolean> {
  try {
    const cmd =
      process.platform === "darwin"
        ? ["pbcopy"]
        : ["xclip", "-selection", "clipboard"];

    const proc = Bun.spawn(cmd, { stdin: "pipe" });
    proc.stdin.write(text);
    proc.stdin.end();
    const exitCode = await proc.exited;
    return exitCode === 0;
  } catch {
    return false;
  }
}
