import { Database } from "bun:sqlite";
import { randomUUID } from "node:crypto";
import { closeSync, linkSync, lstatSync, openSync, realpathSync, unlinkSync } from "node:fs";
import { basename, dirname, join, sep } from "node:path";
import { Operation } from "../../Operation.ts";
import { KeySpec } from "../../KeySpec.ts";
import type { JsonObject, JsonValue } from "../../types/json.ts";
import type { CommandDoc } from "../../types/CommandDoc.ts";

async function* lines(): AsyncGenerator<Buffer> {
  const pending: Buffer[] = [];
  for await (const chunk of Bun.stdin.stream()) {
    const bytes = Buffer.from(chunk);
    let start = 0;
    for (let end = bytes.indexOf(10); end !== -1; end = bytes.indexOf(10, start)) {
      const tail = bytes.subarray(start, end);
      const line = pending.length ? Buffer.concat([...pending, tail]) : tail;
      pending.length = 0;
      yield line.at(-1) === 13 ? line.subarray(0, -1) : line;
      start = end + 1;
    }
    if (start < bytes.length) pending.push(bytes.subarray(start));
  }
  if (pending.length) {
    const line = Buffer.concat(pending);
    yield line.at(-1) === 13 ? line.subarray(0, -1) : line;
  }
}

// Validate before SQLite normalizes lone surrogates or JS rounds a
// fractional token to a safe integer. Only the key is read from this
// decoded copy. The original input text always goes into the database.
function parseIndexRow(line: string): JsonValue {
  let depth = 0;
  for (const match of line.matchAll(/"(?:[^"\\]|\\.)*"|[[\]{}]|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g)) {
    const token = match[0];
    if (token.startsWith('"')) {
      if (token.includes("\\u") && /[\ud800-\udfff]/u.test(JSON.parse(token))) throw new Error("Invalid Unicode");
    } else if (token === "[" || token === "{") {
      if (++depth > 127) throw new Error("JSON record too deep");
    } else if (token === "]" || token === "}") {
      depth--;
    } else if (!Number.isFinite(Number(token))) {
      throw new Error("JSON number out of range");
    }
  }
  return JSON.parse(line, function (name: string, value: JsonValue, context?: { source?: string }) {
    if (!name.isWellFormed() || (typeof value === "string" && !value.isWellFormed())) {
      throw new Error("Invalid Unicode scalar");
    }
    if (typeof value === "number" && Number.isSafeInteger(value)) {
      if (!context?.source) throw new Error("Numeric keys require JSON.parse source support");
      const [mantissa, exp = "0"] = context.source.split(/[Ee]/);
      const digits = mantissa!.replace(/[-.]/g, "");
      const fraction = mantissa!.split(".")[1]?.length ?? 0;
      const zeros = digits.length - digits.replace(/0+$/, "").length;
      if (zeros !== digits.length && Number(exp) < fraction - zeros) return null;
    }
    return value;
  });
}

export class ToIndex extends Operation {
  key = "";
  upsert = false;
  path = "";

  override doesRecordOutput(): boolean { return false; }
  override wantsInput(): boolean { return false; }
  acceptRecord(): boolean { throw new Error("toindex requires a direct input stream"); }

  init(args: string[]): void {
    // As in Perl, consume option operands before the single final path.
    let pos = 0;
    while (pos < args.length && args[pos]!.startsWith("-")) {
      const option = args[pos++]!;
      if (option === "-k" || option === "--key") pos++;
      if (option === "--" || option === "--no-upsert" || option.startsWith("--upsert=")) throw new Error("Expected -k KEY INDEX");
    }
    const last = pos === args.length - 1 ? args[pos] : undefined;
    const paths = this.parseOptions(args, [
      { long: "key", short: "k", type: "string", handler: v => { this.key = String(v); }, description: "Index key" },
      { long: "upsert", type: "boolean", handler: v => { this.upsert = Boolean(v); }, description: "Update an index" },
    ]);
    if (this.getWantsHelp()) return;
    if (paths.length !== 1 || !paths[0] || last !== paths[0] || !this.key || /^[!@#]|\\/.test(this.key) ||
        this.key.split("/").includes("")) throw new Error("Expected -k KEY INDEX");
    // Let the OS follow symlinks before resolving "..". Keep the last
    // component literal so lstat can still refuse a symlink to an index.
    const file = basename(paths[0]);
    if (!file || file === "." || file === ".." || paths[0].endsWith("/") ||
        paths[0].endsWith(sep) || paths[0].includes(";")) {
      throw new Error("Unsupported database path");
    }
    this.path = join(realpathSync.native(dirname(paths[0])), file);
    if (this.path.includes(";")) throw new Error("Unsupported database path");
  }

  override async finish(): Promise<void> {
    const parts = new KeySpec(this.key).parsedKeys;
    const path = this.upsert ? this.path : join(dirname(this.path), ".recs-index-" + randomUUID());
    const existing = lstatSync(this.path, { throwIfNoEntry: false });
    if (this.upsert) {
      if (!existing?.isFile() || existing.nlink !== 1) throw new Error("Expected a regular index");
    } else {
      if (existing) throw new Error("Index already exists");
      closeSync(openSync(path, "wx", 0o600));
    }
    try {
      const db = new Database(path, { readwrite: true });
      try {
        db.exec("PRAGMA trusted_schema=OFF; BEGIN IMMEDIATE");
        if (this.upsert) {
          const rows = db.query("SELECT version,key_spec FROM recs_index").values();
          if (rows.length !== 1 || rows[0]![0] !== 1 || rows[0]![1] !== this.key) throw new Error("Incompatible index");
        } else {
          db.exec("CREATE TABLE recs_index(version INTEGER NOT NULL,key_spec TEXT NOT NULL)");
          db.query("INSERT INTO recs_index VALUES(1,?)").run(this.key);
          db.exec("CREATE TABLE records(kind TEXT NOT NULL,key TEXT NOT NULL,record TEXT NOT NULL,PRIMARY KEY(kind,key)) WITHOUT ROWID");
        }
        const insert = db.query("INSERT INTO records(kind,key,record) VALUES(?,?,?)" +
          (this.upsert ? " ON CONFLICT(kind,key) DO UPDATE SET record=excluded.record" : ""));
        const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
        for await (const bytes of lines()) {
          const line = decoder.decode(bytes);
          let value: JsonValue = parseIndexRow(line);
          if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("Expected an object");
          for (const part of parts) {
            if (!value || typeof value !== "object" ||
                (Array.isArray(value) && !/^#[0-9]+$/.test(part))) throw new Error("Missing index key");
            const name: string = Array.isArray(value) ? String(Number(part.slice(1))) : part;
            if (!Object.hasOwn(value, name)) throw new Error("Missing index key");
            value = (value as JsonObject)[name]!;
          }
          if (typeof value === "string" ? !value || value.includes("\0") : !Number.isSafeInteger(value)) {
            throw new Error("Expected a nonempty string or safe integer");
          }
          insert.run(typeof value === "string" ? "string" : "integer", String(value), line);
        }
        db.exec("COMMIT");
      } finally {
        db.close();
      }
      if (!this.upsert) linkSync(path, this.path);
    } finally {
      if (!this.upsert) unlinkSync(path);
    }
  }
}

export const documentation: CommandDoc = {
  name: "toindex", category: "output", synopsis: "recs toindex -k <key> [--upsert] INDEX",
  description: "Store full JSON records in SQLite under unique string or safe integer keys. Commit once at EOF. By default require a new index and unique input keys.",
  options: [
    { flags: ["--key", "-k"], argument: "<key>", description: "Index by one concrete key spec." },
    { flags: ["--upsert"], description: "Update a matching index. Last input row wins." },
  ],
  examples: [
    { description: "Build an index", command: "recs toindex -k sku catalog.idx" },
    { description: "Replace matching rows", command: "recs toindex -k sku --upsert catalog.idx" },
  ], seeAlso: ["todb", "fromdb"],
};
