import { FatalRecordError } from "../../FatalRecordError.ts";
import { closeSync, openSync, writeFileSync } from "node:fs";
import { HelpExit, Operation } from "../../Operation.ts";
import { Record } from "../../Record.ts";
import type { JsonObject, JsonValue } from "../../types/json.ts";
import type { CommandDoc } from "../../types/CommandDoc.ts";

const reserved = new Set(["__proto__", "constructor", "prototype"]);
const types = new Set(["string", "int", "number", "bool", "object", "array", "null"]);

function matches(value: JsonValue, type: string): boolean {
  switch (type) {
    case "int": return Number.isSafeInteger(value);
    case "number": return Number.isFinite(value);
    case "bool": return typeof value === "boolean";
    case "null": return value === null;
    case "object": return value !== null && typeof value === "object" && !Array.isArray(value);
    case "array": return Array.isArray(value);
    default: return typeof value === "string";
  }
}

function convert(value: string, type: string): JsonValue {
  if (type === "bool") return value === "true" ? true : value === "false" ? false : value;
  if (!/^-?(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?$/.test(value)) return value;
  const n = Number(value);
  return matches(n, type) ? n : value;
}

export class Validate extends Operation {
  fields = new Map<string, string>();
  coerce = new Set<string>();
  errors?: string;
  reject?: number;
  extraArgs: string[] = [];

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
    let file: string | undefined;
    const add = (v: unknown) => {
      for (const field of String(v).split(",")) {
        const [key, type, ...extra] = field.split(":");
        if (!key || !type || extra.length || !types.has(type) || this.fields.has(key) ||
            /^[!@#]/.test(key) || key.includes("\\") || key.split("/").some(p => !p || reserved.has(p))) {
          throw new Error("Invalid field: " + field);
        }
        this.fields.set(key, type);
      }
    };
    this.extraArgs = this.parseOptions(args, [
      { long: "schema", type: "string", handler: add, description: "Required fields" },
      { long: "key", short: "k", type: "string", handler: add, description: "Required fields" },
      { long: "coerce", type: "string", handler: v => {
        for (const key of String(v).split(",")) this.coerce.add(key);
      }, description: "Allow named conversions" },
      { long: "errors-key", type: "string", handler: v => { this.errors = String(v); }, description: "Errors field" },
      { long: "rejects", type: "string", handler: v => { file = String(v); }, description: "Reject file" },
    ]);
    if (this.getWantsHelp()) return;
    if (!this.fields.size) throw new Error("Expected --schema");
    for (const key of this.coerce) {
      if (!["bool", "int", "number"].includes(this.fields.get(key) ?? "")) throw new Error("Invalid coercion key");
    }
    if (this.errors !== undefined && (!this.errors || /[/\\]/.test(this.errors) || reserved.has(this.errors))) {
      throw new Error("Invalid errors field");
    }
    if (file !== undefined) {
      this.errors ??= "errors";
      this.reject = openSync(file, "wx", 0o600);
    }
  }

  override acceptLine(line: string): boolean {
    let record: Record;
    try {
      const row = JSON.parse(line);
      if (!row || typeof row !== "object" || Array.isArray(row)) throw new Error("Expected a JSON object");
      record = new Record(row);
    } catch (error) {
      throw new FatalRecordError(error instanceof Error ? error.message : String(error), { cause: error });
    }
    return this.acceptRecord(record);
  }

  acceptRecord(record: Record): boolean {
    try {
      if (!this.processRecord(record)) return true;
    } catch (error) {
      throw new FatalRecordError(error instanceof Error ? error.message : String(error), { cause: error });
    }
    return this.pushRecord(record);
  }

  processRecord(record: Record): boolean {
    function checkNumbers(value: JsonValue): void {
      if (typeof value === "number" && !Number.isFinite(value)) throw new Error("Number out of range");
      if (value && typeof value === "object") {
        for (const child of Object.values(value)) checkNumbers(child);
      }
    }
    checkNumbers(record.dataRef());
    if (this.errors && Object.hasOwn(record.dataRef(), this.errors)) throw new Error("Errors field already exists");
    const issues: string[] = [];
    fields: for (const [key, type] of this.fields) {
      let value: JsonValue = record.dataRef();
      let parent: JsonObject = record.dataRef();
      let name = "";
      for (const part of key.split("/")) {
        name = Array.isArray(value) && /^#[0-9]+$/.test(part) ? String(Number(part.slice(1))) : part;
        if (!value || typeof value !== "object" || !Object.hasOwn(value, name) ||
            (Array.isArray(value) && !/^#[0-9]+$/.test(part))) {
          issues.push(key + " is missing");
          continue fields;
        }
        parent = value as JsonObject;
        value = parent[name]!;
      }
      if (typeof value === "string" && this.coerce.has(key)) value = parent[name] = convert(value, type);
      if (!matches(value, type)) issues.push(key + " must be " + type);
    }
    if (issues.length && !this.errors) throw new Error(issues.join(", "));
    if (this.errors && (issues.length || this.reject === undefined)) record.set(this.errors, issues);
    if (issues.length && this.reject !== undefined) {
      writeFileSync(this.reject, JSON.stringify(record.dataRef()) + "\n");
      return false;
    }
    return true;
  }

  override streamDone(): void {
    if (this.reject !== undefined) closeSync(this.reject);
  }
}

export const documentation: CommandDoc = {
  name: "validate", category: "transform",
  synopsis: "recs validate --schema <key:type,...> [options] [files...]",
  description: "Check required string, int, number, bool, array, object and null fields. Stop on invalid records unless an errors field or reject file is given.",
  options: [
    { flags: ["--schema", "--key", "-k"], argument: "<key:type,...>", description: "Append required key specs and types." },
    { flags: ["--coerce"], argument: "<keys>", description: "Convert named fields from strings when possible." },
    { flags: ["--errors-key"], argument: "<field>", description: "Attach violations in schema order." },
    { flags: ["--rejects"], argument: "<file>", description: "Write invalid records to a new JSONL file." },
  ],
  examples: [
    { description: "Collect all issues", command: "recs validate --schema id:string,qty:int --errors-key issues" },
    { description: "Convert quantities", command: "recs validate --schema id:string,qty:int --coerce qty" },
  ], seeAlso: ["assert"],
};
