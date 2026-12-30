import { closeSync, fstatSync, openSync, readSync, statSync } from "node:fs";
import { crc32, inflateRawSync } from "node:zlib";
import { Operation } from "../../Operation.ts";
import { Record } from "../../Record.ts";
import type { JsonObject } from "../../types/json.ts";
import type { CommandDoc } from "../../types/CommandDoc.ts";

function exact(fd: number, offset: number, length: number): Buffer {
  const data = Buffer.alloc(length);
  for (let read = 0; read < length;) {
    const n = readSync(fd, data, read, length - read, offset + read);
    if (!n) throw new Error("Truncated archive");
    read += n;
  }
  return data;
}

function text(data: Buffer): string {
  return new TextDecoder("utf-8", { fatal: true, ignoreBOM: true }).decode(data);
}

function octal(data: Buffer): number {
  const token = data.toString("ascii").replace(/\0.*$/s, "").trim();
  if (!/^[0-7]+$/.test(token)) throw new Error("Invalid tar number");
  return parseInt(token, 8);
}

// Like Text::CSV in strict mode, preserve data U+FEFF and reject loose
// quotes and whitespace after a closing quote.
function csvRow(line: string): string[] {
  const fields: string[] = [];
  let offset = 0;
  for (;;) {
    let cell = "";
    if (line[offset] === '"') {
      ++offset;
      for (;;) {
        const end = line.indexOf('"', offset);
        if (end < 0) throw new Error("Unterminated CSV quote");
        cell += line.slice(offset, end);
        offset = end + 1;
        if (line[offset] === '"') cell += '"';
        else if (line[offset] === "0") cell += "\0";
        else break;
        ++offset;
      }
    } else {
      const end = line.indexOf(",", offset);
      cell = line.slice(offset, end < 0 ? line.length : end);
      if (/["\r]/.test(cell)) throw new Error("Invalid CSV field");
      offset += cell.length;
    }
    fields.push(cell);
    if (offset === line.length) return fields;
    if (line[offset++] !== ",") throw new Error("Invalid CSV separator");
  }
}

export class FromArchive extends Operation {
  file = "";
  match = /.*/s;
  format = "jsonl";
  header = false;
  nameKey?: string;
  rowKey?: string;
  left = 67108864;

  init(args: string[]): void {
    // Perl consumes option operands, then requires one final archive path.
    let pos = 0;
    while (pos < args.length && args[pos]!.startsWith("-")) {
      const flag = args[pos++]!;
      if (flag !== "--header" && !flag.includes("=")) pos++;
    }
    const paths = this.parseOptions(args, [
      { long: "match", type: "string", handler: v => {
        const pattern = Array.from(String(v), c => c === "*" ? ".*" : c === "?" ? "." :
          c.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).join("");
        this.match = new RegExp("^" + pattern + "$", "su");
      }, description: "Select member paths" },
      { long: "format", type: "string", handler: v => { this.format = String(v); }, description: "Record format" },
      { long: "header", type: "boolean", handler: () => { this.header = true; }, description: "CSV headers" },
      { long: "name-key", type: "string", handler: v => { this.nameKey = String(v); }, description: "Member field" },
      { long: "row-key", type: "string", handler: v => { this.rowKey = String(v); }, description: "Row field" },
      { long: "max-bytes", type: "string", handler: v => {
        if (!/^[0-9]+$/.test(String(v))) throw new Error("Invalid byte limit");
        this.left = Number(v);
      }, description: "Decompressed byte limit" },
    ]);
    if (this.getWantsHelp()) return;
    if (pos !== args.length - 1 || paths.length !== 1 || !paths[0] || this.format !== (this.header ? "csv" : "jsonl")) {
      throw new Error("Expected one archive and jsonl or csv with --header");
    }
    this.file = paths[0];
    if (this.left < 1 || this.left > 2147483647) throw new Error("Invalid byte limit");
    const keys = [this.nameKey, this.rowKey, this.filenameKey].filter((k): k is string => k != null);
    if (new Set(keys).size !== keys.length || keys.some(k => !k || /[/\\]|^[!@#]/.test(k) ||
      ["__proto__", "constructor", "prototype"].includes(k))) throw new Error("Invalid metadata field");
  }

  override wantsInput(): boolean { return false; }
  acceptRecord(): boolean { return true; }

  member(name: string, bytes: Buffer): void {
    this.left -= bytes.length;
    if (this.left < 0) throw new Error("Archive byte limit exceeded");
    if (!this.match.test(name)) return;
    if (/^PK(?:\x03\x04|\x05\x06)/.test(bytes.toString("latin1", 0, 4)) ||
        bytes.toString("ascii", 257, 262) === "ustar") throw new Error("Nested archive");
    if (this.header && bytes.at(-1) === 13) throw new Error("Bare CR at end of CSV");
    let columns: string[] | undefined;
    let n = 0;
    for (let offset = 0; offset < bytes.length;) {
      let end = bytes.indexOf(10, offset);
      if (end < 0) end = bytes.length;
      const line = text(bytes.subarray(offset, end)).replace(/\r$/, "");
      offset = end + 1;
      let row: JsonObject;
      if (this.header) {
        const cells = csvRow(line);
        if (!columns) {
          if (cells.includes("") || new Set(cells).size !== cells.length) throw new Error("Invalid CSV header");
          columns = cells;
          continue;
        }
        if (columns.length !== cells.length) throw new Error("Wrong CSV width");
        row = Object.fromEntries(columns.map((key, i) => [key, cells[i]!]));
      } else {
        row = JSON.parse(line);
        if (!row || typeof row !== "object" || Array.isArray(row)) throw new Error("Expected an object");
      }
      for (const key of [this.nameKey, this.rowKey, this.filenameKey]) {
        if (key && Object.hasOwn(row, key)) throw new Error("Metadata field already exists");
      }
      if (this.nameKey) row[this.nameKey] = name;
      if (this.rowKey) row[this.rowKey] = ++n;
      this.pushRecord(new Record(row));
    }
    if (this.header && !columns) throw new Error("Missing CSV header");
  }

  tar(fd: number): void {
    for (let pos = 0;;) {
      const header = exact(fd, pos, 512);
      pos += 512;
      if (header.every(v => v === 0)) {
        if (!exact(fd, pos, 512).equals(header)) throw new Error("Bad tar ending");
        return;
      }
      const sum = octal(header.subarray(148, 156));
      header.fill(32, 148, 156);
      if (header.reduce((n, c) => n + c, 0) !== sum) throw new Error("Invalid tar header");
      const size = octal(header.subarray(124, 136));
      if (header[156] === 53 && size === 0) continue;
      if (header[156] !== 0 && header[156] !== 48) throw new Error("Unsupported tar member");
      if (size > this.left) throw new Error("Archive byte limit exceeded");
      const name = text(header.subarray(0, 100)).split("\0")[0]!;
      const prefix = text(header.subarray(345, 500)).split("\0")[0]!;
      this.member(prefix ? prefix + "/" + name : name, exact(fd, pos, size));
      pos += Math.ceil(size / 512) * 512;
    }
  }

  zip(fd: number, size: number): void {
    // Locate the classic end-of-directory record, allowing its 16-bit comment.
    const length = Math.min(65557, size);
    const tail = exact(fd, size - length, length);
    const end = tail.lastIndexOf(Buffer.from([80, 75, 5, 6]));
    if (end < 0 || end + 22 > length || end + 22 + tail.readUInt16LE(end + 20) !== length ||
        tail.readUInt32LE(end + 4) !== 0 || tail.readUInt16LE(end + 8) !== tail.readUInt16LE(end + 10)) {
      throw new Error("Invalid or multi-volume ZIP");
    }
    const count = tail.readUInt16LE(end + 10);
    let pos = tail.readUInt32LE(end + 16);
    const directorySize = tail.readUInt32LE(end + 12);
    const directoryEnd = size - length + end;
    if (count === 65535 || pos === 0xffffffff || directorySize === 0xffffffff ||
        pos + directorySize !== directoryEnd) throw new Error("Invalid or ZIP64 directory");
    for (let index = 0; index < count; index++) {
      const h = exact(fd, pos, 46);
      const method = h.readUInt16LE(10);
      const nameLength = h.readUInt16LE(28);
      const name = text(exact(fd, pos + 46, nameLength));
      pos += 46 + nameLength + h.readUInt16LE(30) + h.readUInt16LE(32);
      const kind = h.readUInt32LE(38) >>> 28;
      if (h.readUInt32LE(0) !== 0x02014b50 || h.readUInt16LE(8) & 1 ||
          ![0, 8].includes(method) || ![0, 4, 8].includes(kind)) throw new Error("Unsupported ZIP member");
      const packed = h.readUInt32LE(20);
      const expected = h.readUInt32LE(24);
      if (expected > this.left || packed > this.left + 65536 + Math.ceil(this.left / 100)) {
        throw new Error("Archive byte limit exceeded");
      }
      const at = h.readUInt32LE(42);
      const local = exact(fd, at, 30);
      if (local.readUInt32LE(0) !== 0x04034b50 || local.readUInt16LE(8) !== method ||
          text(exact(fd, at + 30, local.readUInt16LE(26))) !== name) throw new Error("Invalid local header");
      const raw = exact(fd, at + 30 + local.readUInt16LE(26) + local.readUInt16LE(28), packed);
      const data = method === 8 ? inflateRawSync(raw, { maxOutputLength: Math.max(1, expected) }) : raw;
      if (data.length !== expected || crc32(data) !== h.readUInt32LE(16)) throw new Error("Bad ZIP member");
      if (name.endsWith("/")) {
        if (data.length) throw new Error("Nonempty directory");
      } else this.member(name, data);
    }
    if (pos !== directoryEnd) throw new Error("Inconsistent ZIP member count");
  }

  override streamDone(): void {
    this.updateCurrentFilename(this.file);
    if (!statSync(this.file).isFile()) throw new Error("Expected a regular archive file");
    const fd = openSync(this.file, "r");
    try {
      const stat = fstatSync(fd);
      if (!stat.isFile()) throw new Error("Expected a regular archive file");
      if (exact(fd, 0, 2).toString() === "PK") this.zip(fd, stat.size);
      else this.tar(fd);
    } finally {
      closeSync(fd);
    }
  }
}

export const documentation: CommandDoc = {
  name: "fromarchive", category: "input", synopsis: "recs fromarchive [options] ARCHIVE",
  description: "Read UTF-8 records from ZIP or tar without extracting paths. Use --header with CSV. Bound decompression across all members, including skipped entries. Never recurse into nested archives.",
  options: [
    { flags: ["--match"], argument: "<pattern>", description: "Select member paths with * and ? wildcards." },
    { flags: ["--format"], argument: "<format>", description: "Read jsonl (default) or csv." },
    { flags: ["--header"], description: "Read column names from each CSV member." },
    { flags: ["--name-key"], argument: "<field>", description: "Attach the member path." },
    { flags: ["--row-key"], argument: "<field>", description: "Attach the one-based data row." },
    { flags: ["--max-bytes"], argument: "<N>", description: "Limit total decompressed bytes (default 67108864)." },
  ],
  examples: [
    { description: "Read JSONL files", command: "recs fromarchive --match '*.jsonl' --name-key file logs.tar" },
    { description: "Read CSV files", command: "recs fromarchive --format csv --header --name-key file daily.zip" },
  ], seeAlso: ["fromcsv"],
};
