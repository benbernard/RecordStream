import { deaggregatorRegistry, type Deaggregator } from "../Deaggregator.ts";
import { Record } from "../Record.ts";

const usage = `Usage: unpivot,[--skip-missing,]<field>[,<field>...]
   Emit key/value rows in field order, removing all selected columns.
   Use literal top-level names. Missing fields omit value unless skipped.`;

export class UnpivotDeaggregator implements Deaggregator {
  readonly fields: string[];
  readonly omitFields: string[];
  readonly skipMissing: boolean;

  constructor(...args: string[]) {
    this.skipMissing = args[0] === "--skip-missing";
    this.fields = this.skipMissing ? args.slice(1) : args;
    if (!this.fields.length || this.fields.includes("") || new Set(this.fields).size !== this.fields.length) {
      throw new Error(usage);
    }
    this.omitFields = [...this.fields, "key", "value"];
  }

  deaggregate(record: Record): Record[] {
    const rows: Record[] = [];
    for (const key of this.fields) {
      if (Object.hasOwn(record.dataRef(), key)) {
        rows.push(new Record({ key, value: record.get(key)! }));
      } else if (!this.skipMissing) {
        rows.push(new Record({ key }));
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
