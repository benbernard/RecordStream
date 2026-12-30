import { FatalRecordError } from "../FatalRecordError.ts";
import { Database } from "bun:sqlite";
import { clumperRegistry, type Clumper, type ClumperCallback, type ClumperOptions } from "../Clumper.ts";
import { KeySpec } from "../KeySpec.ts";
import type { Record } from "../Record.ts";
import type { JsonValue } from "../types/json.ts";

const usage = `Usage: dedup,<key>[,<previous rows>|memory=<keys>]
   Open a single-record group on first occurrence of a scalar key.
   Use --no-bucket to keep the original row. A number limits history to
   that many preceding input rows. memory=N sets the exact spill limit.`;

// State belongs to one parent bucket. SQLite deletes a temporary database
// on close, including when the stream ends without committing.
class Seen {
  keys = new Map<string, number>();
  queue: string[] = [];
  offset = 0;
  disk?: Database;

  first(key: string, window: boolean, limit: number): boolean {
    if (window) {
      const count = this.keys.get(key) ?? 0;
      this.keys.set(key, count + 1);
      if (this.queue.length < limit) {
        this.queue.push(key);
      } else {
        const old = this.queue[this.offset] ?? key;
        const remaining = this.keys.get(old)! - 1;
        if (remaining) this.keys.set(old, remaining);
        else this.keys.delete(old);
        if (limit) {
          this.queue[this.offset] = key;
          this.offset = (this.offset + 1) % limit;
        }
      }
      return count === 0;
    }
    if (!this.disk) {
      if (this.keys.has(key)) return false;
      if (this.keys.size < limit) {
        this.keys.set(key, 1);
        return true;
      }
      const db = this.disk = new Database("");
      db.exec("CREATE TABLE seen(k TEXT PRIMARY KEY) WITHOUT ROWID; BEGIN");
      const insert = db.query("INSERT INTO seen VALUES (?)");
      for (const item of this.keys.keys()) insert.run(item);
      this.keys.clear();
    }
    return this.disk.query("INSERT OR IGNORE INTO seen VALUES (?)").run(key).changes === 1;
  }
}

interface State { seen: Seen; bucket: ClumperOptions }

export class DedupClumper implements Clumper {
  parts: string[];
  window: boolean;
  limit: number;

  constructor(key: string, option = "memory=100000") {
    if (!key || /^[!@]/.test(key) || !/^(memory=)?[0-9]+$/.test(option)) throw new Error(usage);
    this.parts = new KeySpec(key).parsedKeys;
    this.window = !option.startsWith("memory=");
    this.limit = Number(option.replace(/^memory=/, ""));
    if (this.limit > 2147483647) throw new Error(usage);
  }

  wrap(next: ClumperCallback): ClumperCallback {
    return {
      clumperCallbackBegin: (bucket) => ({ seen: new Seen(), bucket }),
      clumperCallbackPushRecord: (cookie, record) => this.acceptRecord(record, next, cookie),
      clumperCallbackEnd: (cookie) => this.streamDone(next, cookie),
    };
  }

  acceptRecord(record: Record, callback: ClumperCallback, cookie: unknown): void {
    const { seen, bucket } = cookie as State;
    let value: JsonValue | undefined = record.dataRef();
    for (const part of this.parts) {
      if (value === null || typeof value !== "object") { value = undefined; break; }
      if (Array.isArray(value) && !/^#[0-9]+$/.test(part)) { value = undefined; break; }
      const name: string = Array.isArray(value) ? String(Number(part.slice(1))) : part;
      value = Object.hasOwn(value, name) ? (value as { [key: string]: JsonValue })[name] : undefined;
    }
    if (value !== null && typeof value === "object") throw new FatalRecordError("dedup requires a scalar key");
    try {
      if (!seen.first(JSON.stringify(value) ?? "", this.window, this.limit)) return;
    } catch (error) {
      throw new FatalRecordError("Cannot update dedup history", { cause: error });
    }
    const child = callback.clumperCallbackBegin(bucket);
    callback.clumperCallbackPushRecord(child, record);
    callback.clumperCallbackEnd(child);
  }

  streamDone(_callback: ClumperCallback, cookie: unknown): void {
    (cookie as State).seen.disk?.close();
  }
}

clumperRegistry.register("dedup", {
  create: (key, option) => new DedupClumper(key, option),
  argCounts: [1, 2],
  shortUsage: "one group for each first occurrence of a key",
  longUsage: usage,
});
