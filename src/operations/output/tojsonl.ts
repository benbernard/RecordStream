import { createHash } from "node:crypto";
import { closeSync, createWriteStream, lstatSync, mkdirSync, openSync, readFileSync, renameSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { PassThrough } from "node:stream";
import { pipeline } from "node:stream/promises";
import { createGzip } from "node:zlib";
import { once } from "node:events";
import { Operation } from "../../Operation.ts";
import type { CommandDoc } from "../../types/CommandDoc.ts";

interface Shard { name: string; rows: number }
interface Batch { id: string | null; sha256: string; shards: Shard[] }
interface Manifest { version: 1; batches: Batch[] }

const validID = (id: unknown): id is string => typeof id === "string" && /^[a-zA-Z0-9_.-]{1,128}$/.test(id);

function readManifest(dir: string): Manifest {
  const path = join(dir, "manifest.json");
  const file = lstatSync(path, { throwIfNoEntry: false });
  if (!file) return { version: 1, batches: [] };
  if (!file.isFile()) throw new Error("Expected a regular manifest");
  const manifest = JSON.parse(readFileSync(path, "utf8")) as Manifest;
  if (manifest.version !== 1 || !Array.isArray(manifest.batches)) throw new Error("Invalid manifest");
  const ids = new Set<string>();
  let index = 0;
  for (const batch of manifest.batches) {
    if (!/^[0-9a-f]{64}$/.test(batch.sha256) || !Array.isArray(batch.shards)) throw new Error("Invalid batch");
    if (batch.id !== null) {
      if (!validID(batch.id) || ids.has(batch.id)) throw new Error("Invalid batch ID");
      ids.add(batch.id);
    }
    for (const shard of batch.shards) {
      const name = String(++index).padStart(4, "0") + ".jsonl";
      if (![name, name + ".gz"].includes(shard.name) || !Number.isSafeInteger(shard.rows) || shard.rows < 1 ||
          !lstatSync(join(dir, shard.name)).isFile()) throw new Error("Invalid or missing shard");
    }
  }
  return manifest;
}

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

// JSON.parse verifies syntax but discards shadowed duplicate keys. Check
// every token in the original line for limits shared with the other CLIs.
function validate(text: string): void {
  const value: unknown = JSON.parse(text);
  if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("Expected a JSON object");
  let depth = 0;
  for (const match of text.matchAll(/"(?:[^"\\]|\\.)*"|[[\]{}]|-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?/g)) {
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
}

export class ToJsonl extends Operation {
  rows = 100000;
  gzip = false;
  id: string | null = null;
  dir = "";

  override doesRecordOutput(): boolean { return false; }
  override wantsInput(): boolean { return false; }
  acceptRecord(): boolean { throw new Error("tojsonl requires a direct input stream"); }

  init(args: string[]): void {
    const paths = this.parseOptions(args, [
      { long: "rows", type: "string", description: "Rows per file", handler: (v) => {
        if (!/^[0-9]+$/.test(String(v)) || Number(v) < 1 || Number(v) > 2147483647) throw new Error("Invalid row limit");
        this.rows = Number(v);
      } },
      { long: "gzip", type: "boolean", description: "Compress shards", handler: () => { this.gzip = true; } },
      { long: "batch-id", type: "string", description: "Unique batch ID", handler: (v) => {
        if (!validID(v)) throw new Error("Invalid batch ID");
        this.id = v;
      } },
    ]);
    if (paths.length !== 1 || !paths[0]) throw new Error("Expected one output directory");
    this.dir = paths[0].replace(/(?:\/\.?)+$/, "") || "/";
  }

  override async finish(): Promise<void> {
    const dir = this.dir;
    mkdirSync(dir, { recursive: true });
    if (!lstatSync(dir).isDirectory()) throw new Error("Expected a real directory");
    const lock = join(dir, ".recs-lock");
    closeSync(openSync(lock, "wx"));
    const pending: string[] = [];
    let writer: PassThrough | undefined;
    let done: Promise<void> | undefined;
    const close = async () => {
      writer?.end();
      await done;
      writer = undefined;
    };
    try {
      const manifest = readManifest(dir);
      const previous = this.id === null ? undefined : manifest.batches.find(b => b.id === this.id);
      let index = manifest.batches.reduce((n, b) => n + b.shards.length, 0);
      const shards: Shard[] = [];
      const hash = createHash("sha256");
      const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
      for await (const line of lines()) {
        validate(decoder.decode(line));
        hash.update(line).update("\n");
        if (previous) continue;
        if (!writer || shards.at(-1)!.rows === this.rows) {
          await close();
          const name = String(++index).padStart(4, "0") + (this.gzip ? ".jsonl.gz" : ".jsonl");
          const path = join(dir, name);
          const fd = openSync(path, "wx", 0o600);
          pending.push(path);
          shards.push({ name, rows: 0 });
          writer = new PassThrough();
          const file = createWriteStream(path, { fd });
          done = this.gzip ? pipeline(writer, createGzip(), file) : pipeline(writer, file);
          // Observe asynchronous errors while waiting on stdin. close() rethrows.
          void done.catch(() => {});
        }
        if (writer.destroyed) await done;
        if (!writer.write(line) && !writer.destroyed) await once(writer, "drain");
        if (!writer.write("\n") && !writer.destroyed) await once(writer, "drain");
        shards.at(-1)!.rows++;
      }
      await close();
      const sha256 = hash.digest("hex");
      if (previous) {
        if (previous.sha256 !== sha256) throw new Error("Batch ID reused with different data");
      } else if (shards.length || this.id !== null) {
        manifest.batches.push({ id: this.id, sha256, shards });
        const temp = join(dir, ".manifest.tmp");
        const fd = openSync(temp, "wx", 0o600);
        pending.push(temp);
        try { writeFileSync(fd, JSON.stringify(manifest) + "\n"); } finally { closeSync(fd); }
        renameSync(temp, join(dir, "manifest.json"));
        pending.length = 0;
      }
    } finally {
      writer?.destroy();
      await done?.catch(() => {});
      try { for (const path of pending) unlinkSync(path); } finally { unlinkSync(lock); }
    }
  }
}

export const documentation: CommandDoc = {
  name: "tojsonl",
  category: "output",
  synopsis: "recs tojsonl [options] DIRECTORY",
  description: "Write JSONL shards and commit the batch by replacing manifest.json.",
  options: [
    { flags: ["--rows"], argument: "<N>", description: "Rotate after N records (default 100000)." },
    { flags: ["--gzip"], description: "Write gzip-compressed .jsonl.gz files." },
    { flags: ["--batch-id"], argument: "<ID>", description: "Commit a named batch at most once. Reject changed data." },
  ],
  examples: [
    { description: "Rotate every two rows", command: "recs tojsonl --rows 2 events/" },
    { description: "Commit a compressed batch once", command: "recs tojsonl --batch-id day7 --gzip events/" },
  ],
  seeAlso: ["tojsonarray"],
};
