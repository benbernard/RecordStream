import { FatalRecordError } from "../../FatalRecordError.ts";
import { closeSync, fstatSync, openSync, readSync } from "node:fs";
import { HelpExit, Operation } from "../../Operation.ts";
import { Record } from "../../Record.ts";
import { KeySpec } from "../../KeySpec.ts";
import type { JsonObject, JsonValue } from "../../types/json.ts";
import type { CommandDoc } from "../../types/CommandDoc.ts";

function lookup(row: JsonObject, key: string): JsonValue | undefined {
  let value: JsonValue | undefined = row;
  for (const part of new KeySpec(key).parsedKeys) {
    if (!value || typeof value !== "object") return undefined;
    if (Array.isArray(value) && !/^#[0-9]+$/.test(part)) return undefined;
    const name: string = Array.isArray(value) ? String(Number(part.slice(1))) : part;
    if (!Object.hasOwn(value, name)) return undefined;
    value = (value as JsonObject)[name];
  }
  return value;
}

function object(line: string): JsonObject {
  const row = JSON.parse(line);
  if (!row || typeof row !== "object" || Array.isArray(row)) throw new Error("Expected a JSON object");
  return row;
}

function* observations(path: string): Generator<JsonObject> {
  const fd = openSync(path, "r");
  try {
    if (!fstatSync(fd).isFile()) throw new Error("Expected a regular observation file");
    const decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });
    const buffer = Buffer.alloc(65536);
    let pending = "";
    for (;;) {
      const n = readSync(fd, buffer, 0, buffer.length, null);
      if (!n) break;
      const lines = decoder.decode(buffer.subarray(0, n), { stream: true }).split("\n");
      lines[0] = pending + lines[0]!;
      pending = lines.pop()!;
      for (const line of lines) yield object(line);
    }
    pending += decoder.decode();
    if (pending) yield object(pending);
  } finally {
    closeSync(fd);
  }
}

interface Observation { time: number; group: string; row: JsonObject }

export class AsOfJoin extends Operation {
  time = "";
  by?: string;
  age = Infinity;
  fields: string[] = [];
  source!: Generator<JsonObject>;
  current?: Observation;
  lastObservation = -Infinity;
  lastEvent = -Infinity;
  active = new Map<string, Observation>();

  init(args: string[]): void {
    // Multiplex initializes each child while processing its first row.
    try {
      this.configure(args);
    } catch (error) {
      if (error instanceof HelpExit) throw error;
      throw new FatalRecordError(error instanceof Error ? error.message : String(error), { cause: error });
    }
  }

  configure(args: string[]): void {
    let pos = 0;
    while (pos < args.length && args[pos]!.startsWith("-")) {
      const flag = args[pos++]!;
      if (!flag.includes("=")) pos++;
    }
    const paths = this.parseOptions(args, [
      { long: "time", type: "string", handler: v => { this.time = String(v); }, description: "Timestamp key" },
      { long: "by", type: "string", handler: v => { this.by = String(v); }, description: "Group key" },
      { long: "key", short: "k", type: "string", handler: v => { this.by = String(v); }, description: "Group key" },
      { long: "field", short: "f", type: "string", handler: v => { this.fields.push(...String(v).split(",")); }, description: "Fields to copy" },
      { long: "max-age", type: "string", handler: v => {
        if (!/^(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?$/.test(String(v)) || !Number.isFinite(Number(v))) {
          throw new Error("Invalid maximum age");
        }
        this.age = Number(v);
      }, description: "Maximum age" },
    ]);
    if (this.getWantsHelp()) return;
    if (pos !== args.length - 1 || paths.length !== 1 || !paths[0] || !this.time || !this.fields.length ||
        [this.time, this.by].some(key => key !== undefined && (!key || /^[!@#]/.test(key)))) {
      throw new Error("Expected --time, --field and an observations file");
    }
    if (new Set(this.fields).size !== this.fields.length ||
        this.fields.some(name => ["", "__proto__", "constructor", "prototype"].includes(name))) {
      throw new Error("Invalid destination");
    }
    this.source = observations(paths[0]);
    this.advance();
  }

  parse(row: JsonObject, previous: number): Observation {
    const time = lookup(row, this.time);
    if (typeof time !== "number" || !Number.isFinite(time)) throw new Error("Expected a numeric timestamp");
    if (time < previous) throw new Error("Unsorted input");
    const key = this.by ? lookup(row, this.by) : "";
    if (typeof key !== "boolean" && typeof key !== "string" && !Number.isFinite(key)) throw new Error("Missing or structured group key");
    return { time, group: JSON.stringify(key), row };
  }

  advance(): void {
    const item = this.source.next();
    this.current = item.done ? undefined : this.parse(item.value, this.lastObservation);
    if (this.current) this.lastObservation = this.current.time;
  }

  override acceptLine(line: string): boolean {
    let record: Record;
    try {
      record = new Record(object(line));
    } catch (error) {
      throw new FatalRecordError(error instanceof Error ? error.message : String(error), { cause: error });
    }
    return this.acceptRecord(record);
  }

  acceptRecord(record: Record): boolean {
    try {
      this.processRecord(record);
    } catch (error) {
      throw new FatalRecordError(error instanceof Error ? error.message : String(error), { cause: error });
    }
    return this.pushRecord(record);
  }

  processRecord(record: Record): void {
    const event = this.parse(record.dataRef(), this.lastEvent);
    this.lastEvent = event.time;
    while (this.current && this.current.time <= event.time) {
      this.active.set(this.current.group, this.current);
      this.advance();
    }
    const found = this.active.get(event.group);
    for (const key of this.fields) {
      if (Object.hasOwn(event.row, key)) throw new Error("Existing event field: " + key);
      record.set(key, found && event.time - found.time <= this.age && Object.hasOwn(found.row, key)
        ? structuredClone(found.row[key] ?? null) : null);
    }
  }

  override streamDone(): void {
    while (this.current) this.advance();
  }
}

export const documentation: CommandDoc = {
  name: "asofjoin", category: "transform",
  synopsis: "recs asofjoin --time <key> --field <keys> [options] OBSERVATIONS",
  description: "Both inputs must be sorted by nondecreasing numeric time. Copy the last matching observation at or before each event, or null when absent or expired. Reject existing target fields and validate even the unused tail. Use safe integers for timestamps and group keys. Use strings for larger identifiers.",
  options: [
    { flags: ["--time"], argument: "<key>", description: "Numeric timestamp key in both inputs." },
    { flags: ["--by", "--key", "-k"], argument: "<key>", description: "Optional grouping key in both inputs." },
    { flags: ["--field", "-f"], argument: "<keys>", description: "Copy top-level fields. Repeat or use commas." },
    { flags: ["--max-age"], argument: "<N>", description: "Inclusive maximum observation age." },
  ],
  examples: [
    { description: "Join prices by host", command: "recs asofjoin --time t --by host --field price prices.jsonl" },
    { description: "Expire old observations", command: "recs asofjoin --time t --max-age 2 -f price prices.jsonl" },
  ], seeAlso: ["join"],
};
