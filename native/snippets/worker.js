// src/Record.ts
class Record {
  data;
  constructor(data) {
    this.data = data ?? {};
  }
  get(key) {
    return this.data[key];
  }
  set(key, value) {
    const old = this.data[key];
    this.data[key] = value;
    return old;
  }
  remove(...keys) {
    return keys.map((key) => {
      const old = this.data[key];
      delete this.data[key];
      return old;
    });
  }
  has(key) {
    return key in this.data;
  }
  rename(oldKey, newKey) {
    const value = this.has(oldKey) ? this.data[oldKey] : null;
    this.set(newKey, value);
    this.remove(oldKey);
  }
  pruneTo(...keys) {
    const keep = new Set(keys);
    for (const key of this.keys()) {
      if (!keep.has(key)) {
        delete this.data[key];
      }
    }
  }
  keys() {
    return Object.keys(this.data);
  }
  clone() {
    return new Record(cloneJsonObject(this.data));
  }
  toJSON() {
    return { ...this.data };
  }
  dataRef() {
    return this.data;
  }
  toString() {
    return JSON.stringify(this.data);
  }
  static fromJSON(line) {
    const parsed = JSON.parse(line);
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed)) {
      throw new Error(`Record.fromJSON expects a JSON object, got: ${typeof parsed}`);
    }
    return new Record(parsed);
  }
  cmp(that, ...specs) {
    const comparators = Record.getComparators(specs);
    for (const comparator of comparators) {
      const val = comparator(this, that);
      if (val !== 0)
        return val;
    }
    return 0;
  }
  static sort(records, ...specs) {
    const comparators = Record.getComparators(specs);
    const indexed = records.map((r, i) => ({ record: r, index: i }));
    indexed.sort((a, b) => {
      for (const comparator of comparators) {
        const val = comparator(a.record, b.record);
        if (val !== 0)
          return val;
      }
      return a.index - b.index;
    });
    return indexed.map((x) => x.record);
  }
  static getComparators(specs) {
    return specs.map((spec) => Record.getComparator(spec));
  }
  static getComparator(spec) {
    const { comparator } = Record.getComparatorAndField(spec);
    return comparator;
  }
  static getComparatorAndField(spec) {
    const cached = comparatorCache.get(spec);
    if (cached)
      return cached;
    let field;
    let direction;
    let comparatorName;
    let allHack;
    if (spec.includes("=")) {
      const match = spec.match(/^(.*)=([-+]?)(.*?)(\*?)$/);
      if (!match)
        throw new Error(`Invalid sort spec: ${spec}`);
      field = match[1];
      direction = match[2] || "+";
      comparatorName = match[3];
      allHack = match[4] === "*";
    } else {
      field = spec;
      direction = "+";
      comparatorName = "lexical";
      allHack = false;
    }
    const cmpFn = COMPARATOR_TYPES[comparatorName];
    if (!cmpFn) {
      throw new Error(`Not a valid comparator: ${comparatorName}`);
    }
    const parts = field.split("/");
    const isSimple = parts.length === 1 && !parts[0].startsWith("#");
    const simpleKey = isSimple ? parts[0] : "";
    const reverse = direction === "-";
    let comparator;
    if (isSimple && !allHack && !reverse) {
      comparator = (a, b) => {
        return cmpFn(a.data[simpleKey], b.data[simpleKey]);
      };
    } else if (isSimple && !allHack && reverse) {
      comparator = (a, b) => {
        return -cmpFn(a.data[simpleKey], b.data[simpleKey]);
      };
    } else {
      comparator = (a, b) => {
        const aVal = isSimple ? a.data[simpleKey] : getNestedValueFromParts(a.data, parts);
        const bVal = isSimple ? b.data[simpleKey] : getNestedValueFromParts(b.data, parts);
        let val;
        if (allHack) {
          if (aVal === "ALL" && bVal !== "ALL")
            val = 1;
          if (aVal !== "ALL" && bVal === "ALL")
            val = -1;
          if (aVal === "ALL" && bVal === "ALL")
            return 0;
        }
        if (val === undefined) {
          val = cmpFn(aVal, bVal);
        }
        return reverse ? -val : val;
      };
    }
    const result = { comparator, field };
    comparatorCache.set(spec, result);
    return result;
  }
}
var comparatorCache = new Map;
function cmpLex(a, b) {
  const sa = String(a ?? "");
  const sb = String(b ?? "");
  if (sa < sb)
    return -1;
  if (sa > sb)
    return 1;
  return 0;
}
function cmpNumeric(a, b) {
  const na = Number(a);
  const nb = Number(b);
  if (isNaN(na) && isNaN(nb))
    return 0;
  if (isNaN(na))
    return -1;
  if (isNaN(nb))
    return 1;
  return na - nb;
}
var COMPARATOR_TYPES = {
  "": cmpLex,
  l: cmpLex,
  lex: cmpLex,
  lexical: cmpLex,
  n: cmpNumeric,
  nat: cmpNumeric,
  natural: cmpNumeric,
  num: cmpNumeric,
  numeric: cmpNumeric
};
function cloneJsonObject(obj) {
  const keys = Object.keys(obj);
  const out = {};
  let needsDeep = false;
  for (let i = 0;i < keys.length; i++) {
    const v = obj[keys[i]];
    if (v !== null && typeof v === "object") {
      needsDeep = true;
      break;
    }
    out[keys[i]] = v;
  }
  if (!needsDeep)
    return out;
  const result = {};
  for (let i = 0;i < keys.length; i++) {
    result[keys[i]] = cloneJsonValue(obj[keys[i]]);
  }
  return result;
}
function cloneJsonValue(val) {
  if (val === null || typeof val !== "object")
    return val;
  if (Array.isArray(val)) {
    const arr = Array.from({ length: val.length });
    for (let i = 0;i < val.length; i++)
      arr[i] = cloneJsonValue(val[i]);
    return arr;
  }
  const keys = Object.keys(val);
  const out = {};
  for (let i = 0;i < keys.length; i++) {
    out[keys[i]] = cloneJsonValue(val[keys[i]]);
  }
  return out;
}
function getNestedValueFromParts(data, parts) {
  let current = data;
  for (const part of parts) {
    if (current === null || current === undefined)
      return;
    if (part.charCodeAt(0) === 35) {
      const index = parseInt(part.slice(1), 10);
      if (Array.isArray(current)) {
        current = current[index];
      } else {
        return;
      }
    } else if (typeof current === "object" && !Array.isArray(current)) {
      current = current[part];
    } else {
      return;
    }
  }
  return current;
}

// src/KeySpec.ts
var specRegistry = new Map;
var fuzzyKeyCache = new Map;

// src/Executor.ts
function autoReturn(code) {
  const trimmed = code.trim();
  if (/\breturn\b/.test(trimmed))
    return trimmed;
  const stripped = trimmed.replace(/;+$/, "");
  if (stripped.includes(";")) {
    const lastSemi = stripped.lastIndexOf(";");
    const prefix = stripped.substring(0, lastSemi + 1);
    const lastExpr = stripped.substring(lastSemi + 1).trim();
    if (lastExpr) {
      return `${prefix}
return (${lastExpr})`;
    }
    return stripped;
  }
  return `return (${stripped})`;
}

// native/snippets/worker.ts
import { createInterface } from "node:readline";
import { once } from "node:events";
var write = process.stdout.write.bind(process.stdout);
async function send(data) {
  if (!write(JSON.stringify(data) + `
`))
    await once(process.stdout, "drain");
}
async function main() {
  const lines = createInterface({ input: process.stdin, crlfDelay: Infinity });
  const methods = new Map;
  let paths = [];
  const states = new Map;
  for await (const text of lines) {
    const q = JSON.parse(text);
    if (!methods.size) {
      for (const phase of ["pre", "code", "post"]) {
        const code = phase !== "code" ? q[phase] : q.mode === "xform" || q.mode === "annotate" ? q.code + `
;return r;` : q.mode === "join" ? q.code + `
;return d;` : autoReturn(q.code);
        methods.set(phase, new Function("r", "$line", "$filename", "state", "__F", "push_input", "push_output", "B", "A", "filename", "d", "i", "Record", code));
      }
      await send({});
      continue;
    }
    if (q.release) {
      states.delete(q.release);
      await send({});
      continue;
    }
    const scope = q.scope ?? 0;
    if (!states.has(scope))
      states.set(scope, {});
    paths = q.paths ?? paths;
    const r = new Record(q.r), output = [], input = [];
    let suppress = 0, printed = "";
    const access = (i, put, v) => {
      let o = r.dataRef();
      const parts = paths[Number(i)];
      for (let j = 0;j < parts.length; j++) {
        const part = parts[j], k = Array.isArray(part) ? part[0] : part;
        if (!put) {
          o = o?.[k];
          continue;
        }
        if (j === parts.length - 1) {
          Object.defineProperty(o, k, { value: v, writable: true, enumerable: true, configurable: true });
          return true;
        }
        if (!Object.hasOwn(o, k) || o[k] == null || typeof o[k] !== "object")
          Object.defineProperty(o, k, { value: Array.isArray(parts[j + 1]) ? [] : {}, writable: true, enumerable: true, configurable: true });
        o = o[k];
      }
      return o;
    };
    const accessor = new Proxy(Object.create(null), {
      get: (_, i) => access(i, false),
      set: (_, i, v) => access(i, true, v)
    });
    const asRecords = (rows) => rows?.map((v) => new Record(v)) ?? [];
    process.stdout.write = (chunk) => {
      printed += String(chunk);
      return true;
    };
    const value = methods.get(q.phase)(r, q.line, q.filename, states.get(scope), accessor, (...a) => {
      suppress = 1;
      input.push(...a);
    }, (...a) => {
      suppress = 1;
      output.push(...a);
    }, asRecords(q.before), asRecords(q.after), q.filename, r.dataRef(), q.other, Record);
    process.stdout.write = write;
    await send({ r, value, truth: Number(!!value), output, input, suppress, printed });
  }
}
main().catch((e) => {
  console.error(e.message);
  process.exit(1);
});
