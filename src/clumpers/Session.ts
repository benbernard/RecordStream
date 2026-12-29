import { FatalRecordError } from "../FatalRecordError.ts";
import { clumperRegistry, type Clumper, type ClumperCallback, type ClumperOptions } from "../Clumper.ts";
import { findKey } from "../KeySpec.ts";
import { Record } from "../Record.ts";

const usage = `Usage: session,<time>,<gap>[,<field>]
   Number sessions from one within each parent group. Start a new
   session only when the gap between adjacent timestamps exceeds gap.
   Time is a concrete numeric key spec. The default field is session.`;

interface State {
  bucket: ClumperOptions;
  number: number;
  last?: number;
  child?: unknown;
}

export class SessionClumper implements Clumper {
  key: string;
  field: string;
  gap: number;

  constructor(key: string, gap: string, field = "session") {
    if (!key || /^[!@]/.test(key) || /^[!@#]/.test(field) || !field || /[/\\]/.test(field) ||
        ["__proto__", "constructor", "prototype"].includes(field) ||
        !/^(?:0|[1-9][0-9]*)(?:\.[0-9]+)?(?:[eE][+-]?[0-9]+)?$/.test(gap) ||
        !Number.isFinite(Number(gap))) throw new Error(usage);
    this.key = key;
    this.field = field;
    this.gap = Number(gap);
  }

  wrap(next: ClumperCallback): ClumperCallback {
    return {
      clumperCallbackBegin: bucket => ({ bucket, number: 0 }),
      clumperCallbackPushRecord: (cookie, record) => this.acceptRecord(record, next, cookie),
      clumperCallbackEnd: cookie => this.streamDone(next, cookie),
    };
  }

  acceptRecord(record: Record, next: ClumperCallback, cookie: unknown): void {
    const state = cookie as State;
    if (Object.hasOwn(record.dataRef(), this.field) || Object.hasOwn(state.bucket, this.field)) {
      throw new FatalRecordError("Session field already exists");
    }
    const t = findKey(record.dataRef(), this.key, true);
    if (typeof t !== "number" || !Number.isFinite(t)) throw new FatalRecordError("Expected a numeric timestamp");
    if (state.last !== undefined && t < state.last) throw new FatalRecordError("Decreasing timestamp");
    if (state.last === undefined || t - state.last > this.gap) {
      if (state.number) next.clumperCallbackEnd(state.child);
      ++state.number;
      state.child = next.clumperCallbackBegin({ ...state.bucket, [this.field]: state.number });
    }
    state.last = t;
    const event = new Record({ ...record.dataRef(), [this.field]: state.number });
    next.clumperCallbackPushRecord(state.child, event);
  }

  streamDone(next: ClumperCallback, cookie: unknown): void {
    const state = cookie as State;
    if (state.number) next.clumperCallbackEnd(state.child);
  }
}

clumperRegistry.register("session", {
  create: (key, gap, field) => new SessionClumper(key, gap, field || "session"),
  argCounts: [2, 3],
  shortUsage: "group adjacent events by an inactivity gap",
  longUsage: usage,
});
