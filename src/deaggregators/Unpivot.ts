import { FatalRecordError } from "../FatalRecordError.ts";
import { deaggregatorRegistry, type Deaggregator } from "../Deaggregator.ts";
import { Record } from "../Record.ts";

const usage = `Usage: unpivot,[--skip-missing,]<field>[,<field>...]
   Emit key/value rows in field order, removing all selected columns.
   Skip absent columns. Existing key or value fields are an error.`;

export class UnpivotDeaggregator implements Deaggregator {
  readonly fields: string[];
  readonly omitFields: string[];

  constructor(...args: string[]) {
    this.fields = args[0] === "--skip-missing" ? args.slice(1) : args;
    if (!this.fields.length || this.fields.includes("") || new Set(this.fields).size !== this.fields.length) {
      throw new Error(usage);
    }
    this.omitFields = [...this.fields, "key", "value"];
  }

  deaggregate(record: Record): Record[] {
    if (Object.hasOwn(record.dataRef(), "key") || Object.hasOwn(record.dataRef(), "value")) {
      throw new FatalRecordError("unpivot: record already contains key or value");
    }
    const rows: Record[] = [];
    for (const key of this.fields) {
      if (Object.hasOwn(record.dataRef(), key)) {
        rows.push(new Record({ key, value: record.get(key)! }));
      }
    }
    return rows;
  }
}

deaggregatorRegistry.register("unpivot", {
  create: (...fields) => new UnpivotDeaggregator(...fields),
  argCounts: { min: 1 },
  shortUsage: "expand selected top-level columns in order",
  longUsage: usage,
});
