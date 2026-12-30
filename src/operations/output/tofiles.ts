import { closeSync, constants, lstatSync, mkdirSync, openSync, renameSync, unlinkSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { randomUUID } from "node:crypto";
import { Operation } from "../../Operation.ts";
import { Record } from "../../Record.ts";
import { KeySpec } from "../../KeySpec.ts";
import type { JsonObject, JsonValue } from "../../types/json.ts";
import type { CommandDoc } from "../../types/CommandDoc.ts";

export class ToFiles extends Operation {
  dir = "";
  key = "";
  parts: string[] = [];
  limit = 32;
  replace = false;
  handles = new Map<string, number>();
  names = new Map<string, string | number>();

  override doesRecordOutput(): boolean { return false; }

  init(args: string[]): void {
    const paths = this.parseOptions(args, [
      { long: "by", type: "string", handler: v => { this.key = String(v); }, description: "Filename key spec" },
      { long: "key", short: "k", type: "string", handler: v => { this.key = String(v); }, description: "Filename key spec" },
      { long: "max-open", type: "string", handler: v => {
        if (!/^[0-9]+$/.test(String(v)) || Number(v) < 1 || Number(v) > 65536) throw new Error("Invalid handle limit");
        this.limit = Number(v);
      }, description: "Maximum open handles" },
      { long: "replace-document", type: "boolean", handler: () => { this.replace = true; }, description: "Replace documents" },
    ]);
    if (!this.key || /^[!@]/.test(this.key) || paths.length !== 1 || !paths[0]) throw new Error("Expected --by KEY and a directory");
    this.parts = new KeySpec(this.key).parsedKeys;
    this.dir = paths[0].replace(/(?:\/\.?)+$/, "") || "/";
    mkdirSync(this.dir, { recursive: true });
    if (!lstatSync(this.dir).isDirectory()) throw new Error("Expected a real directory");
  }

  override acceptLine(line: string): boolean {
    const value = JSON.parse(line);
    if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("Expected a JSON object");
    return this.acceptRecord(new Record(value));
  }

  acceptRecord(record: Record): boolean {
    let key: JsonValue | undefined = record.dataRef();
    for (const part of this.parts) {
      if (!key || typeof key !== "object" || (Array.isArray(key) && !/^#[0-9]+$/.test(part))) {
        throw new Error("Missing file key");
      }
      const name: string = Array.isArray(key) ? String(Number(part.slice(1))) : part;
      if (!Object.hasOwn(key, name)) throw new Error("Missing file key");
      key = (key as JsonObject)[name];
    }
    if (typeof key !== "string" && !(typeof key === "number" && Number.isSafeInteger(key))) throw new Error("Invalid file key");
    const stem = String(key);
    if (!/^[a-zA-Z0-9][a-zA-Z0-9_-]{0,119}$/.test(stem) || /^(CON|PRN|AUX|NUL|COM[1-9]|LPT[1-9])$/i.test(stem)) {
      throw new Error("Unsafe file key");
    }
    const lower = stem.toLowerCase();
    if (this.names.has(lower) && this.names.get(lower) !== key) throw new Error("Filename collision");
    this.names.set(lower, key);
    const path = join(this.dir, stem + (this.replace ? ".json" : ".jsonl"));
    const meta = lstatSync(path, { throwIfNoEntry: false });
    if (meta && (!meta.isFile() || meta.nlink !== 1)) throw new Error("Unsafe destination");
    const bytes = JSON.stringify(record.dataRef(), (_, value: unknown) => {
      if (typeof value === "number" && !Number.isFinite(value)) throw new Error("Number out of range");
      return value;
    }) + "\n";
    if (this.replace) {
      const temp = join(this.dir, "." + randomUUID());
      const fd = openSync(temp, "wx", 0o600);
      try {
        try { writeFileSync(fd, bytes); } finally { closeSync(fd); }
        renameSync(temp, path);
      } catch (error) {
        unlinkSync(temp);
        throw error;
      }
    } else {
      let fd = this.handles.get(path);
      if (fd === undefined) {
        if (this.handles.size >= this.limit) {
          const oldest = this.handles.keys().next().value!;
          closeSync(this.handles.get(oldest)!);
          this.handles.delete(oldest);
        }
        fd = openSync(path, constants.O_APPEND | constants.O_CREAT | constants.O_WRONLY | constants.O_NOFOLLOW, 0o600);
      } else {
        this.handles.delete(path);
      }
      this.handles.set(path, fd);
      writeFileSync(fd, bytes);
    }
    return true;
  }

  override streamDone(): void {
    for (const fd of this.handles.values()) closeSync(fd);
    this.handles.clear();
  }
}

export const documentation: CommandDoc = {
  name: "tofiles",
  category: "output",
  synopsis: "recs tofiles --by <key> [options] DIRECTORY",
  description: "Append records by key to local JSONL files or atomically replace JSON documents.",
  options: [
    { flags: ["--by", "--key", "-k"], argument: "<key>", description: "Read a safe filename stem from this key spec." },
    { flags: ["--max-open"], argument: "<N>", description: "Keep at most N append handles open (default 32)." },
    { flags: ["--replace-document"], description: "Atomically replace one JSON document per row." },
  ],
  examples: [
    { description: "Append per-site logs", command: "recs tofiles --by site logs/" },
    { description: "Replace product documents", command: "recs tofiles --by sku --replace-document products/" },
  ],
  seeAlso: ["multiplex"],
};
