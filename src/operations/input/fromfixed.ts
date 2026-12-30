import { Operation } from "../../Operation.ts";
import { Record } from "../../Record.ts";
import { setKey } from "../../KeySpec.ts";
import type { CommandDoc } from "../../types/CommandDoc.ts";

interface Field {
  key: string;
  width: number;
  integer: boolean;
}

function field(spec: string, shape: Map<string, string>): Field {
  const match = /^([^:]+):([0-9]+)(?::(string|int))?$/.exec(spec);
  if (!match) throw new Error(`Invalid fixed field: ${spec}`);
  const key = match[1]!;
  const width = Number(match[2]);
  const parts = key.split("/");
  if (!width || width > 2147483647 || parts.length > 64 || /^[#@]/.test(key) || key.includes("\\")) {
    throw new Error(`Invalid fixed field: ${spec}`);
  }
  let path = "";
  for (const part of parts) {
    const index = part.startsWith("#");
    if (["", "__proto__", "constructor", "prototype"].includes(part) ||
        (index && (!/^#(0|[1-9][0-9]*)$/.test(part) || Number(part.slice(1)) > 100000))) {
      throw new Error(`Invalid destination: ${key}`);
    }
    const kind = index ? "array" : "object";
    if (shape.has(path) && shape.get(path) !== kind) throw new Error(`Conflicting destination: ${key}`);
    shape.set(path, kind);
    path += "/" + part;
  }
  if (shape.has(path)) throw new Error(`Conflicting destination: ${key}`);
  shape.set(path, "field");
  return { key, width, integer: match[3] === "int" };
}

export class FromFixed extends Operation {
  fields: Field[] = [];
  extraArgs: string[] = [];
  chars = false;
  trim = true;
  line = 0;
  decoder = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

  override addHelpTypes(): void {
    this.useHelpType("keyspecs");
  }

  init(args: string[]): void {
    const shape = new Map<string, string>();
    const add = (spec: string | boolean | number) => {
      for (const item of String(spec).split(",")) this.fields.push(field(item, shape));
    };
    this.extraArgs = this.parseOptions(args, [
      { long: "fields", type: "string", handler: add, description: "Fixed-width schema" },
      { long: "key", short: "k", type: "string", handler: add, description: "Fixed-width schema" },
      { long: "chars", type: "boolean", handler: () => { this.chars = true; }, description: "Count characters" },
      { long: "no-trim", type: "boolean", handler: () => { this.trim = false; }, description: "Keep padding" },
    ]);
    if (!this.fields.length) throw new Error("fromfixed requires --fields");
  }

  acceptRecord(): boolean { return true; }

  override acceptLine(line: string): boolean {
    return this.acceptBytes(Buffer.from(line));
  }

  acceptBytes(bytes: Buffer): boolean {
    this.line++;
    if (bytes.at(-1) === 13) bytes = bytes.subarray(0, -1);
    const chars = this.chars ? Array.from(this.decoder.decode(bytes)) : undefined;
    const length = chars?.length ?? bytes.length;
    let offset = 0;
    const row = new Record();
    for (const { key, width, integer } of this.fields) {
      const end = offset + width;
      if (end > length) throw new Error(`fromfixed: short row ${this.line} at ${key}`);
      let value = chars ? chars.slice(offset, end).join("") : this.decoder.decode(bytes.subarray(offset, end));
      if (this.trim || integer) {
        let left = 0;
        let right = value.length;
        while (left < right && (value[left] === " " || value[left] === "\t")) left++;
        while (right > left && (value[right - 1] === " " || value[right - 1] === "\t")) right--;
        value = value.slice(left, right);
      }
      if (integer && (!/^[+-]?[0-9]+$/.test(value) || !Number.isSafeInteger(Number(value)))) {
        throw new Error(`fromfixed: invalid integer on row ${this.line} at ${key}`);
      }
      setKey(row.dataRef(), key, integer ? Number(value) : value);
      offset = end;
    }
    if (offset !== length) throw new Error(`fromfixed: long row ${this.line}`);
    this.pushRecord(row);
    return true;
  }

  // The normal stdin reader trims lines. Preserve raw bytes until the
  // schema has consumed them, including padding and empty lines.
  async readInput(): Promise<void> {
    for (const name of this.extraArgs.length ? this.extraArgs : ["-"]) {
      this.updateCurrentFilename(name);
      const stream = name === "-" ? Bun.stdin.stream() : Bun.file(name).stream();
      const pending: Buffer[] = [];
      let first = true;
      const emit = (tail: Buffer) => {
        let line = pending.length ? Buffer.concat([...pending, tail]) : tail;
        pending.length = 0;
        if (first && line.subarray(0, 3).equals(Buffer.from([239, 187, 191]))) line = line.subarray(3);
        first = false;
        this.acceptBytes(line);
      };
      for await (const chunk of stream) {
        const data = Buffer.from(chunk);
        let start = 0;
        for (let end = data.indexOf(10); end !== -1; end = data.indexOf(10, start)) {
          emit(data.subarray(start, end));
          start = end + 1;
        }
        if (start < data.length) pending.push(data.subarray(start));
      }
      if (pending.length) emit(Buffer.alloc(0));
    }
  }
}

export const documentation: CommandDoc = {
  name: "fromfixed",
  category: "input",
  synopsis: "recs fromfixed --fields <spec> [options] [files...]",
  description: "Read one fixed-width record per line. Require exact widths. Preserve leading zeros unless the field type is int.",
  options: [
    { flags: ["--fields", "--key", "-k"], argument: "<spec>", description: "Append name:width fields separated by commas. Add :int or :string to specify a type. May be repeated." },
    { flags: ["--chars"], description: "Count Unicode code points instead of UTF-8 bytes." },
    { flags: ["--no-trim"], description: "Preserve space and tab padding on string fields." },
  ],
  examples: [
    { description: "Read three bytes of ID and four bytes of city", command: "recs fromfixed --fields id:3,city:4" },
    { description: "Count characters and convert the quantity to an integer", command: "recs fromfixed --chars -k city:2,qty:3:int" },
  ],
  seeAlso: ["fromsplit", "fromcsv"],
};
