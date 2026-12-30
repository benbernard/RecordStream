# Check a stream against a schema

A record transform can attach issues, fail on the first bad row or split
it to another file. Aggregators and clumpers would group the input. A
deaggregator cannot own a separate reject stream.

```text
Usage: recs validate --schema <key:type,...> [options] [files...]
  --schema, --key, -k    Append required key specs and types in schema order.
  --coerce <keys>        Permit conversion of named fields. Repeat or use commas.
  --errors-key <field>   Attach an array of violations to every row.
  --rejects <file>       Write invalid rows to a new JSONL file.

recs validate --schema 'id:string,qty:int' --errors-key issues
recs validate --schema 'id:string,qty:int' --coerce qty
```

Use one or more required fields. Types are string, int, number, bool,
object, array and null. Integers must be mathematically integral and
within ±9007199254740991. Missing fields differ from explicit nulls.
Use concrete paths such as customer/id and items/#0, with nonempty
components. Fuzzy keys, key groups, escaped separators, duplicate paths
and reserved JavaScript prototype keys are invalid.

Coercion is off by default. Only declared int, number and bool fields can
be coerced from strings. Use JSON number syntax without whitespace or
leading zeros, or the exact strings true and false. Coercion never changes
a string identifier declared as string. Report every violation in schema
order as "qty must be int" or "qty is missing". A valid row has no errors.

By default, emit valid records and stop with a nonzero status on the
first invalid row. With --errors-key, emit every row, using [] on success.
With --rejects, stream valid rows to stdout and invalid ones to the
named file, attaching violations under the requested field or errors.
Create the rejects file exclusively and privately. Never overwrite a
file or an existing errors field. An errors key is a top-level name.
In a chain, a validation error stops the stream even after an earlier stage.
Multiplex creates an independent validator for each group. Use --errors-key
there because a second group cannot open the same exclusive rejects file.
Validation failures handled in either mode return success. Invalid JSON,
invalid options, field collisions and file errors always fail.

Array indices accept leading zeros. In an object, #0 names a literal
property. Numeric tokens outside the finite double range fail the input,
even for unvalidated fields. Use strings for identifiers beyond the safe
integer range. TypeScript rounds numbers to double precision.
The standard --filename-key annotates records on stdout after validation.
Rejected records carry only the schema results and original fields.
