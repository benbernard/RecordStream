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
    let old = this.data[key];
    return this.data[key] = value, old;
  }
  remove(...keys) {
    return keys.map((key) => {
      let old = this.data[key];
      return delete this.data[key], old;
    });
  }
  has(key) {
    return key in this.data;
  }
  rename(oldKey, newKey) {
    let value = this.has(oldKey) ? this.data[oldKey] : null;
    this.set(newKey, value), this.remove(oldKey);
  }
  pruneTo(...keys) {
    let keep = new Set(keys);
    for (let key of this.keys())
      if (!keep.has(key))
        delete this.data[key];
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
    let parsed = JSON.parse(line);
    if (typeof parsed !== "object" || parsed === null || Array.isArray(parsed))
      throw Error(`Record.fromJSON expects a JSON object, got: ${typeof parsed}`);
    return new Record(parsed);
  }
  cmp(that, ...specs) {
    let comparators = Record.getComparators(specs);
    for (let comparator of comparators) {
      let val = comparator(this, that);
      if (val !== 0)
        return val;
    }
    return 0;
  }
  static sort(records, ...specs) {
    let comparators = Record.getComparators(specs), indexed = records.map((r, i) => ({ record: r, index: i }));
    return indexed.sort((a, b) => {
      for (let comparator of comparators) {
        let val = comparator(a.record, b.record);
        if (val !== 0)
          return val;
      }
      return a.index - b.index;
    }), indexed.map((x) => x.record);
  }
  static getComparators(specs) {
    return specs.map((spec) => Record.getComparator(spec));
  }
  static getComparator(spec) {
    let { comparator } = Record.getComparatorAndField(spec);
    return comparator;
  }
  static getComparatorAndField(spec) {
    let cached = comparatorCache.get(spec);
    if (cached)
      return cached;
    let field, direction, comparatorName, allHack;
    if (spec.includes("=")) {
      let match = spec.match(/^(.*)=([-+]?)(.*?)(\*?)$/);
      if (!match)
        throw Error(`Invalid sort spec: ${spec}`);
      field = match[1], direction = match[2] || "+", comparatorName = match[3], allHack = match[4] === "*";
    } else
      field = spec, direction = "+", comparatorName = "lexical", allHack = !1;
    let cmpFn = COMPARATOR_TYPES[comparatorName];
    if (!cmpFn)
      throw Error(`Not a valid comparator: ${comparatorName}`);
    let parts = field.split("/"), isSimple = parts.length === 1 && !parts[0].startsWith("#"), simpleKey = isSimple ? parts[0] : "", reverse = direction === "-", comparator;
    if (isSimple && !allHack && !reverse)
      comparator = (a, b) => cmpFn(a.data[simpleKey], b.data[simpleKey]);
    else if (isSimple && !allHack && reverse)
      comparator = (a, b) => -cmpFn(a.data[simpleKey], b.data[simpleKey]);
    else
      comparator = (a, b) => {
        let aVal = isSimple ? a.data[simpleKey] : getNestedValueFromParts(a.data, parts), bVal = isSimple ? b.data[simpleKey] : getNestedValueFromParts(b.data, parts), val;
        if (allHack) {
          if (aVal === "ALL" && bVal !== "ALL")
            val = 1;
          if (aVal !== "ALL" && bVal === "ALL")
            val = -1;
          if (aVal === "ALL" && bVal === "ALL")
            return 0;
        }
        if (val === void 0)
          val = cmpFn(aVal, bVal);
        return reverse ? -val : val;
      };
    let result = { comparator, field };
    return comparatorCache.set(spec, result), result;
  }
}
var comparatorCache = /* @__PURE__ */ new Map;
function clearSortCache() {
  comparatorCache.clear();
}
function cmpLex(a, b) {
  let sa = String(a ?? ""), sb = String(b ?? "");
  if (sa < sb)
    return -1;
  if (sa > sb)
    return 1;
  return 0;
}
function cmpNumeric(a, b) {
  let na = Number(a), nb = Number(b);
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
  let keys = Object.keys(obj), out = {}, needsDeep = !1;
  for (let i = 0;i < keys.length; i++) {
    let v = obj[keys[i]];
    if (v !== null && typeof v === "object") {
      needsDeep = !0;
      break;
    }
    out[keys[i]] = v;
  }
  if (!needsDeep)
    return out;
  let result = {};
  for (let i = 0;i < keys.length; i++)
    result[keys[i]] = cloneJsonValue(obj[keys[i]]);
  return result;
}
function cloneJsonValue(val) {
  if (val === null || typeof val !== "object")
    return val;
  if (Array.isArray(val)) {
    let arr = Array.from({ length: val.length });
    for (let i = 0;i < val.length; i++)
      arr[i] = cloneJsonValue(val[i]);
    return arr;
  }
  let keys = Object.keys(val), out = {};
  for (let i = 0;i < keys.length; i++)
    out[keys[i]] = cloneJsonValue(val[keys[i]]);
  return out;
}
function getNestedValueFromParts(data, parts) {
  let current = data;
  for (let part of parts) {
    if (current === null || current === void 0)
      return;
    if (part.charCodeAt(0) === 35) {
      let index = parseInt(part.slice(1), 10);
      if (Array.isArray(current))
        current = current[index];
      else
        return;
    } else if (typeof current === "object" && !Array.isArray(current))
      current = current[part];
    else
      return;
  }
  return current;
}

// src/KeySpec.ts
function isSimpleKey(spec) {
  if (spec.length === 0 || spec.charCodeAt(0) === 64)
    return !1;
  for (let i = 0;i < spec.length; i++) {
    let ch = spec.charCodeAt(i);
    if (ch === 47 || ch === 92 || ch === 35)
      return !1;
  }
  return !0;
}
var specRegistry = /* @__PURE__ */ new Map, fuzzyKeyCache = /* @__PURE__ */ new Map;
function resolveStep(key) {
  if (key.length > 1 && key.charCodeAt(0) === 35) {
    let n = parseInt(key.slice(1), 10);
    if (n === n)
      return n;
  }
  return key;
}
function compileGetter(keys) {
  let steps = keys.map(resolveStep), len = steps.length;
  if (len === 1) {
    let k0 = steps[0];
    return (data) => data[k0];
  }
  if (len === 2) {
    let k0 = steps[0], k1 = steps[1];
    return (data) => {
      let v0 = data[k0];
      if (v0 == null)
        return;
      return v0[k1];
    };
  }
  if (len === 3) {
    let k0 = steps[0], k1 = steps[1], k2 = steps[2];
    return (data) => {
      let v0 = data[k0];
      if (v0 == null)
        return;
      let v1 = v0[k1];
      if (v1 == null)
        return;
      return v1[k2];
    };
  }
  if (len === 4) {
    let k0 = steps[0], k1 = steps[1], k2 = steps[2], k3 = steps[3];
    return (data) => {
      let v0 = data[k0];
      if (v0 == null)
        return;
      let v1 = v0[k1];
      if (v1 == null)
        return;
      let v2 = v1[k2];
      if (v2 == null)
        return;
      return v2[k3];
    };
  }
  return (data) => {
    let current = data;
    for (let i = 0;i < len; i++) {
      if (current == null)
        return;
      current = current[steps[i]];
    }
    return current;
  };
}
function compileSetter(keys) {
  let steps = keys.map(resolveStep), len = steps.length;
  if (len === 2) {
    let k0 = steps[0], k1 = steps[1], viv0 = typeof steps[1] === "number";
    return (data, value) => {
      let v0 = data[k0];
      if (v0 == null || typeof v0 !== "object")
        v0 = viv0 ? [] : {}, data[k0] = v0;
      v0[k1] = value;
    };
  }
  if (len === 3) {
    let k0 = steps[0], k1 = steps[1], k2 = steps[2], viv0 = typeof steps[1] === "number", viv1 = typeof steps[2] === "number";
    return (data, value) => {
      let v0 = data[k0];
      if (v0 == null || typeof v0 !== "object")
        v0 = viv0 ? [] : {}, data[k0] = v0;
      let v1 = v0[k1];
      if (v1 == null || typeof v1 !== "object")
        v1 = viv1 ? [] : {}, v0[k1] = v1;
      v1[k2] = value;
    };
  }
  return (data, value) => {
    let current = data;
    for (let i = 0;i < len - 1; i++) {
      let next = current[steps[i]];
      if (next == null || typeof next !== "object")
        next = typeof steps[i + 1] === "number" ? [] : {}, current[steps[i]] = next;
      current = next;
    }
    current[steps[len - 1]] = value;
  };
}

class KeySpec {
  spec;
  parsedKeys;
  fuzzy;
  compiledGetter = null;
  compiledSetter = null;
  constructor(spec) {
    let cached = specRegistry.get(spec);
    if (cached) {
      this.spec = cached.spec, this.parsedKeys = cached.parsedKeys, this.fuzzy = cached.fuzzy, this.compiledGetter = cached.compiledGetter, this.compiledSetter = cached.compiledSetter;
      return;
    }
    if (this.spec = spec, isSimpleKey(spec))
      this.parsedKeys = [spec], this.fuzzy = !1;
    else {
      let { keys, fuzzy } = parseKeySpec(spec);
      this.parsedKeys = keys, this.fuzzy = fuzzy;
    }
    if (!this.fuzzy && this.parsedKeys.length > 1)
      this.compiledGetter = compileGetter(this.parsedKeys), this.compiledSetter = compileSetter(this.parsedKeys);
    specRegistry.set(spec, this);
  }
  resolve(data, noVivify = !1, throwError = !1) {
    if (this.parsedKeys.length === 1 && !this.fuzzy) {
      let key = this.parsedKeys[0], exists = key in data;
      if (!exists && throwError)
        throw new NoSuchKeyError;
      if (!exists && noVivify)
        return { value: void 0, found: !1 };
      return { value: data[key], found: !0 };
    }
    if (this.compiledGetter && noVivify && !throwError) {
      let value = this.compiledGetter(data);
      if (value !== void 0)
        return { value, found: !0 };
      return { value: void 0, found: !1 };
    }
    let result = guessKeyRecurse(data, [], this.parsedKeys, 0, noVivify, throwError, this.fuzzy, !1);
    if (this.fuzzy && !this.compiledGetter && result.found) {
      let resolvedKeys = this.getKeyListForSpec(data);
      if (resolvedKeys.length > 0)
        this.compiledGetter = compileGetter(resolvedKeys), this.compiledSetter = compileSetter(resolvedKeys);
    }
    return result;
  }
  resolveValue(data, throwError = !1) {
    if (this.parsedKeys.length === 1 && !this.fuzzy) {
      let key = this.parsedKeys[0];
      if (throwError && !(key in data))
        throw new NoSuchKeyError;
      return data[key];
    }
    if (this.compiledGetter) {
      let value = this.compiledGetter(data);
      if (value !== void 0)
        return value;
      if (throwError)
        throw new NoSuchKeyError;
      return;
    }
    return this.resolve(data, !0, throwError).value;
  }
  setValue(data, value) {
    if (this.parsedKeys.length === 1 && !this.fuzzy) {
      data[this.parsedKeys[0]] = value;
      return;
    }
    if (this.compiledSetter) {
      this.compiledSetter(data, value);
      return;
    }
    if (setNestedValue(data, this.parsedKeys, value, this.fuzzy), this.fuzzy && !this.compiledSetter) {
      let resolvedKeys = this.getKeyListForSpec(data);
      if (resolvedKeys.length > 0)
        this.compiledGetter = compileGetter(resolvedKeys), this.compiledSetter = compileSetter(resolvedKeys);
    }
  }
  hasKeySpec(data) {
    try {
      return this.resolve(data, !0, !0), !0;
    } catch (e) {
      if (e instanceof NoSuchKeyError)
        return !1;
      throw e;
    }
  }
  getKeyListForSpec(data) {
    return guessKeyRecurse(data, [], this.parsedKeys, 0, !0, !1, this.fuzzy, !0);
  }
}

class NoSuchKeyError extends Error {
  constructor(message = "NoSuchKey") {
    super(message), this.name = "NoSuchKeyError";
  }
}
function findKey(data, spec, noVivify = !1, throwError = !1) {
  if (isSimpleKey(spec)) {
    if (throwError && !(spec in data))
      throw new NoSuchKeyError;
    return data[spec];
  }
  let ks = new KeySpec(spec);
  if (noVivify)
    return ks.resolveValue(data, throwError);
  return ks.resolve(data, noVivify, throwError).value;
}
function setKey(data, spec, value) {
  if (isSimpleKey(spec)) {
    data[spec] = value;
    return;
  }
  new KeySpec(spec).setValue(data, value);
}
function parseKeySpec(spec) {
  let fuzzy = !1, rawSpec = spec;
  if (rawSpec.startsWith("@"))
    fuzzy = !0, rawSpec = rawSpec.slice(1);
  let keys = [], currentKey = "", lastChar = "";
  for (let i = 0;i < rawSpec.length; i++) {
    let ch = rawSpec[i];
    if (ch === "/" && lastChar !== "\\") {
      keys.push(currentKey), currentKey = "", lastChar = "";
      continue;
    } else {
      if (ch === "/")
        currentKey = currentKey.slice(0, -1);
      currentKey += ch, lastChar = ch;
    }
  }
  if (currentKey !== "")
    keys.push(currentKey);
  return { keys, fuzzy };
}
function guessKeyNameRaw(data, keyChain, searchString, fuzzy) {
  if (Array.isArray(data)) {
    let match = searchString.match(/^#(\d+)$/);
    if (match)
      return match[1];
    throw Error(`Cannot select non-numeric index: ${searchString} (did you forget to prefix with a '#'?) for array`);
  }
  if (!fuzzy)
    return searchString;
  let chainKey = keyChain.join("-"), chainCache = fuzzyKeyCache.get(chainKey);
  if (chainCache) {
    let cached = chainCache.get(searchString);
    if (cached !== void 0)
      return cached;
  }
  let obj = data, foundKey;
  if (obj[searchString] !== void 0)
    foundKey = searchString;
  else {
    let sortedKeys = Object.keys(obj).sort(), lowerSearch = searchString.toLowerCase();
    for (let key of sortedKeys)
      if (key.toLowerCase().startsWith(lowerSearch))
        foundKey = key;
    if (!foundKey)
      try {
        let regex = new RegExp(searchString, "i");
        for (let key of sortedKeys)
          if (regex.test(key))
            foundKey = key;
      } catch {}
  }
  if (!foundKey)
    foundKey = searchString;
  if (!chainCache)
    chainCache = /* @__PURE__ */ new Map, fuzzyKeyCache.set(chainKey, chainCache);
  return chainCache.set(searchString, foundKey), foundKey;
}
function guessKeyRecurse(data, keyChain, parsedKeys, keyIndex, noVivify, throwError, fuzzy, returnKeyChain) {
  if (keyIndex >= parsedKeys.length) {
    if (returnKeyChain)
      return keyChain;
    return { value: data, found: !0 };
  }
  let searchString = parsedKeys[keyIndex];
  if (data === null || data === void 0) {
    if (throwError)
      throw new NoSuchKeyError;
    if (noVivify)
      return returnKeyChain ? [] : { value: void 0, found: !1 };
  }
  if (typeof data !== "object" && data !== null && data !== void 0)
    throw Error(`Cannot look for ${searchString} in scalar: ${JSON.stringify(data)}`);
  let key = guessKeyNameRaw(data, keyChain, searchString, fuzzy), value, resolvedKey;
  if (Array.isArray(data)) {
    let index = parseInt(key, 10);
    value = data[index], resolvedKey = `#${key}`;
  } else {
    let obj = data;
    if (!(key in obj)) {
      if (throwError)
        throw new NoSuchKeyError;
      if (noVivify)
        return returnKeyChain ? [] : { value: void 0, found: !1 };
    }
    value = obj[key], resolvedKey = key;
  }
  if (keyIndex !== parsedKeys.length - 1) {
    if (value === null || value === void 0) {
      if (throwError)
        throw new NoSuchKeyError;
      if (noVivify)
        return returnKeyChain ? [] : { value: void 0, found: !1 };
      if (parsedKeys[keyIndex + 1].startsWith("#"))
        value = [];
      else
        value = {};
      if (Array.isArray(data)) {
        let idx = parseInt(key, 10);
        data[idx] = value;
      } else
        data[key] = value;
    }
    return guessKeyRecurse(value, [...keyChain, resolvedKey], parsedKeys, keyIndex + 1, noVivify, throwError, fuzzy, returnKeyChain);
  }
  if (returnKeyChain)
    return [...keyChain, resolvedKey];
  return { value, found: !0 };
}
function setNestedValue(data, parsedKeys, value, fuzzy) {
  let current = data;
  for (let i = 0;i < parsedKeys.length - 1; i++) {
    let searchString = parsedKeys[i], key = guessKeyNameRaw(current, [], searchString, fuzzy), next;
    if (Array.isArray(current)) {
      let idx = parseInt(key, 10);
      next = current[idx];
    } else
      next = current[key];
    if (next === null || next === void 0)
      if (next = parsedKeys[i + 1].startsWith("#") ? [] : {}, Array.isArray(current)) {
        let idx = parseInt(key, 10);
        current[idx] = next;
      } else
        current[key] = next;
    current = next;
  }
  let lastKey = parsedKeys[parsedKeys.length - 1], finalKey = guessKeyNameRaw(current, [], lastKey, fuzzy);
  if (Array.isArray(current)) {
    let idx = parseInt(finalKey, 10);
    current[idx] = value;
  } else
    current[finalKey] = value;
}
function clearKeySpecCaches() {
  specRegistry.clear(), fuzzyKeyCache.clear();
}

// src/Executor.ts
class Executor {
  snippets;
  lineCounter = 0;
  currentFilename = "NONE";
  state = {};
  closureVars;
  constructor(codeOrSnippets, closureVars) {
    if (this.snippets = /* @__PURE__ */ new Map, this.closureVars = closureVars ?? {}, typeof codeOrSnippets === "string")
      this.addSnippet("__DEFAULT", {
        code: codeOrSnippets,
        argNames: ["r"]
      });
    else
      for (let [name, def] of Object.entries(codeOrSnippets))
        this.addSnippet(name, def);
  }
  addSnippet(name, def) {
    let transformedCode = transformCode(def.code), argNames = def.argNames ?? ["r"], fn = compileSnippet(transformedCode, argNames, this.state, this.closureVars);
    this.snippets.set(name, { fn, argNames });
  }
  executeCode(record) {
    return this.executeMethod("__DEFAULT", record);
  }
  executeMethod(name, ...args) {
    let snippet = this.snippets.get(name);
    if (!snippet)
      throw Error(`No such snippet: ${name}`);
    return this.lineCounter++, snippet.fn(...args, this.lineCounter, this.currentFilename);
  }
  setCurrentFilename(filename) {
    this.currentFilename = filename;
  }
  getCurrentFilename() {
    return this.currentFilename;
  }
  getLine() {
    return this.lineCounter;
  }
  resetLine() {
    this.lineCounter = 0;
  }
}
function transformCode(code, style = "accessor") {
  return code.replace(/\{\{(.*?)\}\}/g, (_match, keyspec) => {
    let ks = JSON.stringify(keyspec);
    if (style === "lvalue")
      return `_f(${ks})`;
    return `__F[${ks}]`;
  });
}
function autoReturn(code) {
  let trimmed = code.trim();
  if (/\breturn\b/.test(trimmed))
    return trimmed;
  let stripped = trimmed.replace(/;+$/, "");
  if (stripped.includes(";")) {
    let lastSemi = stripped.lastIndexOf(";"), prefix = stripped.substring(0, lastSemi + 1), lastExpr = stripped.substring(lastSemi + 1).trim();
    if (lastExpr)
      return `${prefix}
return (${lastExpr}
)`;
    return stripped;
  }
  return `return (${stripped}
)`;
}
function compileSnippet(code, argNames, state, closureVars) {
  let allArgNames = [...argNames, "$line", "$filename"], fnBody = `
    ${code.includes("__F[") ? `
    const __data = typeof r === 'object' && r !== null && 'dataRef' in r ? r.dataRef() : r;
    const __F = new Proxy(Object.create(null), {
      get(_, prop) {
        if (typeof prop === 'string') return __findKey(__data, '@' + prop);
        return undefined;
      },
      set(_, prop, value) {
        if (typeof prop === 'string') __setKey(__data, '@' + prop, value);
        return true;
      },
    });
  ` : ""}
    ${code}
  `, closureNames = Object.keys(closureVars ?? {}), closureValues = Object.values(closureVars ?? {});
  try {
    return Function("__findKey", "__setKey", "Proxy", "state", ...closureNames, `return function(${allArgNames.join(", ")}) { ${fnBody} }`)((data, spec) => findKey(data, spec), (data, spec, value) => setKey(data, spec, value), Proxy, state, ...closureValues);
  } catch (e) {
    throw Error(`Failed to compile code snippet: ${e instanceof Error ? e.message : String(e)}
Code: ${code}`);
  }
}

// src/KeyGroups.ts
var VALID_OPTIONS = {
  d: "depth",
  depth: "depth",
  s: "sort",
  sort: "sort",
  f: "full_match",
  full: "full_match",
  rr: "return_refs",
  returnrefs: "return_refs"
};

class KeyGroups {
  groups = [];
  cachedSpecs = null;
  constructor(...args) {
    for (let arg of args)
      this.addGroups(arg);
  }
  hasAnyGroup() {
    return this.groups.length > 0;
  }
  addGroups(groups) {
    for (let groupSpec of groups.split(","))
      if (groupSpec.startsWith("!"))
        this.groups.push(new KeyGroupRegex(groupSpec));
      else
        this.groups.push(new KeyGroupKeySpec(groupSpec));
    this.cachedSpecs = null;
  }
  getKeyspecsForRecord(record) {
    let specs = [];
    for (let group of this.groups)
      specs.push(...group.getFields(record));
    return specs;
  }
  getKeyspecs(record) {
    if (this.cachedSpecs === null)
      this.cachedSpecs = this.getKeyspecsForRecord(record);
    return this.cachedSpecs;
  }
}

class KeyGroupKeySpec {
  keySpec;
  constructor(spec) {
    this.keySpec = new KeySpec(spec);
  }
  getFields(record) {
    if (this.keySpec.hasKeySpec(record)) {
      let keyList = this.keySpec.getKeyListForSpec(record);
      if (keyList.length > 0)
        return [keyList.join("/")];
    }
    return [];
  }
}

class KeyGroupRegex {
  regex = "";
  options = {};
  constructor(spec) {
    this.parseGroup(spec);
  }
  parseGroup(spec) {
    if (spec[0] !== "!")
      throw Error(`Malformed group spec: '${spec}', does not start with '!'`);
    if (spec.length < 2)
      throw Error(`Malformed group spec: '${spec}', does not have enough length`);
    let regex = "", lastChar = "", foundEnd = !1, startOptionIndex = 1;
    for (let index = 1;index < spec.length; index++) {
      startOptionIndex++;
      let currentChar = spec[index];
      if (currentChar === "!" && lastChar !== "\\") {
        foundEnd = !0;
        break;
      }
      lastChar = currentChar, regex += currentChar;
    }
    if (!foundEnd)
      throw Error(`Malformed group spec: Did not find terminating '!' in '${spec}'`);
    let optionsString = spec.slice(startOptionIndex), options = {};
    if (optionsString.length > 0)
      for (let optionGroup of optionsString.split("!")) {
        if (optionGroup === "")
          continue;
        let eqIndex = optionGroup.indexOf("="), optionName, optionValue;
        if (eqIndex >= 0)
          optionName = optionGroup.slice(0, eqIndex), optionValue = optionGroup.slice(eqIndex + 1);
        else
          optionName = optionGroup, optionValue = void 0;
        let normalizedOption = VALID_OPTIONS[optionName];
        if (!normalizedOption)
          throw Error(`Malformed group spec: Unrecognized option: '${optionName}' in '${spec}'`);
        if (normalizedOption in options)
          throw Error(`Already specified option '${optionName}'. Bad option: '${optionGroup}' in '${spec}'`);
        options[normalizedOption] = optionValue;
      }
    this.regex = regex, this.options = options;
  }
  hasOption(name) {
    return name in this.options;
  }
  optionValue(name) {
    return this.options[name];
  }
  getFields(record) {
    let specs = [], regex = new RegExp(this.regex), allSpecs = this.getSpecs(record);
    for (let spec of allSpecs)
      if (regex.test(spec))
        specs.push(spec);
    if (this.hasOption("sort"))
      specs.sort();
    return specs;
  }
  getSpecs(record) {
    let minDepth = 1, maxDepth = 1;
    if (this.hasOption("full_match"))
      maxDepth = -1;
    else if (this.hasOption("depth")) {
      let depth = parseInt(this.optionValue("depth") ?? "1", 10);
      minDepth = depth, maxDepth = depth;
    }
    let paths = [];
    return this.getPaths(record, 1, minDepth, maxDepth, [], paths), paths.map((p) => p.join("/"));
  }
  getPaths(data, currentDepth, minDepth, maxDepth, currentKeys, foundPaths) {
    if (currentDepth >= minDepth) {
      if (typeof data !== "object" || data === null || this.hasOption("return_refs")) {
        if (currentKeys.length > 0)
          foundPaths.push([...currentKeys]);
      }
    }
    if (Array.isArray(data)) {
      for (let index = 0;index < data.length; index++)
        if (currentDepth <= maxDepth || maxDepth === -1)
          this.getPaths(data[index], currentDepth + 1, minDepth, maxDepth, [...currentKeys, `#${index}`], foundPaths);
    }
    if (typeof data === "object" && data !== null && !Array.isArray(data)) {
      for (let key of Object.keys(data))
        if (currentDepth <= maxDepth || maxDepth === -1)
          this.getPaths(data[key], currentDepth + 1, minDepth, maxDepth, [...currentKeys, key], foundPaths);
    }
  }
}

// src/cli/help-topics.ts
function snippetHelp() {
  return `CODE SNIPPETS:
  Recs code snippets are JavaScript code with a few predefined variables
  and special syntax to assist in accessing record fields.

Special Variables:
  r         - The current Record object. Use r.fieldName or r.get("field")
              to read fields, r.set("field", value) to set them.

  line      - The number of records processed so far, starting at 1.
              For most scripts this corresponds to the line number of input.

  filename  - The filename of the originating record. Only useful if passing
              filenames directly to the recs script; piping from other recs
              scripts will show "NONE".

Special Syntax:
  Use {{search_string}} to access record fields. Use / to nest into
  sub-objects. Use #N to index into arrays. Prefix with @ for fuzzy
  matching.

  This is the same as a key spec prefaced with @. See --help-keyspecs
  for more details.

  Examples with a record like:
    { "foo": { "bar 1": 1 }, "zoo": 2 }

    {{zoo}}             // value of zoo (2)
    {{foo/bar 1}}       // value of foo["bar 1"] (1)
    {{foo}} = 1         // set the "foo" key to value 1
    {{new/arr/#0}} = 3  // auto-vivify nested structure
    {{arr/#3}}          // index 3 of the array under "arr"
`;
}
function keyspecsHelp() {
  return `KEY SPECS:
  A key spec is a short way of specifying a field with prefixes or regular
  expressions. It may also be nested into objects and arrays. Use a '/' to
  nest into an object and '#NUM' to index into an array (e.g. #2).

  Example with records like:
    {"biz":["a","b","c"],"foo":{"bar 1":1},"zap":"blah1"}
    {"biz":["a","b","c"],"foo":{"bar 1":2},"zap":"blah2"}

  A key spec of 'foo/bar 1' yields values 1, 2 from the respective records.
  A key spec of 'biz/#0' yields 'a' for all records.

  Prefix key specs with '@' to enable fuzzy matching:

  Fuzzy matching order (first match wins):
    1. Exact match
    2. Prefix match
    3. Substring match anywhere in the key

  So '@b/#2' expands 'b' to 'biz', giving value 'c' for all records.
  And '@f/b' expands to 'foo/bar 1', giving values 1, 2.

  To include a literal '/' in a key name, escape it: foo\\/bar
`;
}
function keygroupsHelp() {
  return `KEY GROUPS:
  Syntax: !regex!opt1!opt2...

  Key groups specify multiple fields with a single argument using regexes.
  By default, the regex matches against all first-level keys of a record.

  Example with a record:
    { "zip": 1, "zap": 2, "foo": { "bar": 3 } }

  Key group !z! matches keys 'zip' and 'zap'.

  You can include a literal '!' in the regex by escaping it with \\.

  Normally, key groups only match keys whose values are scalars (not objects
  or arrays). Use the 'returnrefs' flag to also match reference values.

  With the above record, !f! matches no fields, but !f!rr matches 'foo'.

  Options:
    returnrefs, rr   - Return keys that have reference values (default: off)
    full, f          - Match regex against full key paths (recurse fully)
    depth=NUM, d=NUM - Only match keys at NUM depth (regex matches full path)
    sort, s          - Sort keyspecs lexically
`;
}
function keysHelp() {
  return keyspecsHelp() + `
` + keygroupsHelp();
}
function domainLanguageHelp() {
  return `DOMAIN LANGUAGE:
  The domain language allows creation of aggregators and valuations
  programmatically using JavaScript expressions. All standard aggregators
  are available as constructor functions.

  Below are the built-in functions:

Function Library:
  ii_agg(<initial>, <combine>[, <squish>])
  inject_into_aggregator(<initial>, <combine>[, <squish>])
    Create an ad-hoc aggregator using inject-into. The initial expression
    returns the starting accumulator value. The combine expression uses
    $a (accumulator) and $r (record) and returns the new accumulator.
    The optional squish expression uses $a for the final transformation.

    Example:
      ii_agg("[0, 0]", "[$a[0] + 1, $a[1] + {{ct}}]", "$a[1] / $a[0]")

  mr_agg(<map>, <reduce>[, <squish>])
  map_reduce_aggregator(<map>, <reduce>[, <squish>])
    Create an ad-hoc aggregator using map-reduce. The map expression takes
    $r (record) and returns a mapped value. The reduce expression takes $a
    and $b and combines two mapped values. The optional squish expression
    takes $a for the final transformation.

    Example:
      mr_agg("[1, {{ct}}]", "[$a[0]+$b[0], $a[1]+$b[1]]", "$a[1]/$a[0]")

  rec() / record()
    A valuation that returns the entire record.

  snip(<snippet>)
    Takes a snippet string and returns it as a valuation. Used to
    distinguish snippets from scalars, e.g. min(snip('{{x}}'))

  subset_agg(<predicate>, <aggregator>)
    Filter records through a predicate before aggregating.

    Example:
      subset_agg("{{time_ms}} <= 6000", ct())

  val(<function>) / valuation(<function>)
    Takes a function, creates a valuation from it.

  xform(<aggregator>, <snippet>)
    Apply a transformation to an aggregator's result.

    Example:
      xform(recs(), "{{1/time}} - {{0/time}}")

  Standard aggregators are also available as functions:
    sum, count/ct, average/avg, min, max, first, last, percentile/perc,
    mode, records/recs, array/arr, concat/concatenate,
    uconcat/unique_concatenate, uniq_array/unique_array, count_by/countby,
    distinct_count/dcount, values_to_keys/valstok, firstrec, lastrec,
    recformax, recformin, variance/var, standard_deviation/stddev,
    correlation/corr, linear_regression/linreg, covariance/covar,
    percentile_map/percmap
`;
}
function clumpingHelp() {
  return `CLUMPING:
  "Clumping" defines a way of taking a stream of input records and
  rearranging them into groups for processing. The most common use is
  grouping records for aggregation by collate, and the most common
  clumpers are those specified by collate's normal options.

  Key-based clumping options:
    --key, -k <keyspec>    Group by one or more key fields
    --adjacent             Only group adjacent records (LRU size 1)
    --size, -n <N>         Keep N running clumps (LRU eviction)
    --cube                 Generate all key combinations with "ALL"
    --dlkey <name>=<expr>  Domain language key (JS expression as valuation)

  The --adjacent flag is equivalent to --size 1 and is useful when records
  are already sorted by the grouping key; it avoids spooling all records
  into memory.

  Cube mode outputs 2^(number of key fields) records per clump, with every
  combination of fields replaced with "ALL". Not meant for use with
  --adjacent or --size.

Examples:
  Group adjacent records for each host and count them:
    recs collate -c keylru,host,1 -a ct
  Output successive differences of the time field:
    recs collate -c window,2 --dla 'time_delta=xform(recs(), "{{#1/time}} - {{#0/time}}")'
`;
}

// src/Operation.ts
class PrinterReceiver {
  acceptRecord(record) {
    return console.log(record.toString()), !0;
  }
  acceptLine(line) {
    return console.log(line), !0;
  }
  finish() {}
}

class CollectorReceiver {
  records = [];
  lines = [];
  acceptRecord(record) {
    return this.records.push(record), !0;
  }
  acceptLine(line) {
    return this.lines.push(line), !0;
  }
  finish() {}
}

class HelpExit extends Error {
  constructor(message) {
    super(message), this.name = "HelpExit";
  }
}

class Operation {
  next;
  filenameKey = null;
  currentFilename = "NONE";
  wantsHelp = !1;
  exitValue = 0;
  helpTypes;
  constructor(next) {
    this.next = next ?? new PrinterReceiver, this.helpTypes = /* @__PURE__ */ new Map([
      ["all", {
        use: !1,
        skipInAll: !0,
        code: () => this.allHelp(),
        description: "Output all help for this script"
      }],
      ["snippet", {
        use: !1,
        skipInAll: !1,
        code: snippetHelp,
        description: "Help on code snippets"
      }],
      ["keygroups", {
        use: !1,
        skipInAll: !1,
        code: keygroupsHelp,
        description: "Help on keygroups, a way of specifying multiple keys"
      }],
      ["keyspecs", {
        use: !1,
        skipInAll: !1,
        code: keyspecsHelp,
        description: "Help on keyspecs, a way to index deeply and with regexes"
      }],
      ["basic", {
        use: !0,
        skipInAll: !1,
        optionName: "help",
        code: () => this.usage(),
        description: "This help screen"
      }],
      ["keys", {
        use: !1,
        skipInAll: !0,
        code: keysHelp,
        description: "Help on keygroups and keyspecs"
      }],
      ["domainlanguage", {
        use: !1,
        skipInAll: !1,
        code: domainLanguageHelp,
        description: "Help on the recs domain language"
      }],
      ["clumping", {
        use: !1,
        skipInAll: !1,
        code: clumpingHelp,
        description: "Help on clumping; mechanisms to group records across a stream"
      }]
    ]), this.addHelpTypes();
  }
  streamDone() {}
  finish() {
    this.streamDone(), this.next.finish();
  }
  acceptLine(line) {
    let record = Record.fromJSON(line);
    return this.acceptRecord(record);
  }
  pushRecord(record) {
    if (this.filenameKey)
      record.set(this.filenameKey, this.currentFilename);
    return this.next.acceptRecord(record);
  }
  pushLine(line) {
    if (this.next.acceptLine)
      this.next.acceptLine(line);
  }
  wantsInput() {
    return !0;
  }
  doesRecordOutput() {
    return !0;
  }
  setFilenameKey(key) {
    this.filenameKey = key;
  }
  updateCurrentFilename(filename) {
    this.currentFilename = filename;
  }
  getCurrentFilename() {
    return this.currentFilename;
  }
  usage() {
    return "No usage information available.";
  }
  setWantsHelp(val) {
    this.wantsHelp = val;
  }
  getWantsHelp() {
    return this.wantsHelp;
  }
  setExitValue(val) {
    this.exitValue = val;
  }
  getExitValue() {
    return this.exitValue;
  }
  addHelpTypes() {}
  useHelpType(type) {
    let entry = this.helpTypes.get(type);
    if (entry)
      entry.use = !0;
    let allEntry = this.helpTypes.get("all");
    if (allEntry)
      allEntry.use = !0;
  }
  addCustomHelpType(type, code, description, skipInAll = !1, optionName) {
    this.helpTypes.set(type, {
      use: !0,
      skipInAll,
      code,
      description,
      optionName
    });
    let allEntry = this.helpTypes.get("all");
    if (allEntry)
      allEntry.use = !0;
  }
  allHelp() {
    let parts = [];
    for (let [type, info] of this.helpTypes) {
      if (!info.use || info.skipInAll)
        continue;
      parts.push(`Help from: --help-${type}:
`), parts.push(info.code()), parts.push("");
    }
    return parts.join(`
`);
  }
  parseOptions(args, optionDefs) {
    let allDefs = [...optionDefs];
    if (this.doesRecordOutput())
      allDefs.push({
        long: "filename-key",
        short: "fk",
        type: "string",
        handler: (v) => {
          this.setFilenameKey(v);
        },
        description: "Add a key with the source filename (if no filename is applicable, uses NONE)"
      });
    let helpHandlers = /* @__PURE__ */ new Map;
    for (let [type, info] of this.helpTypes) {
      if (!info.use)
        continue;
      let optName = info.optionName ?? `help-${type}`;
      helpHandlers.set(`--${optName}`, () => {
        throw new HelpExit(info.code());
      });
    }
    let remaining = [], i = 0;
    while (i < args.length) {
      let arg = args[i], matched = !1;
      if (arg === "--help" || arg === "-h") {
        this.wantsHelp = !0, i++;
        continue;
      }
      let helpHandler = helpHandlers.get(arg);
      if (helpHandler) {
        helpHandler(), i++;
        continue;
      }
      for (let def of allDefs) {
        let longFlag = `--${def.long}`, shortFlag = def.short ? `-${def.short}` : null;
        if (arg === longFlag || shortFlag && arg === shortFlag) {
          if (def.type === "boolean")
            def.handler(!0);
          else {
            let count = def.nargs ?? 1;
            for (let n = 0;n < count; n++) {
              i++;
              let value = args[i];
              if (value === void 0)
                throw Error(`Option ${arg} requires ${count > 1 ? count + " values" : "a value"}`);
              def.handler(value);
            }
          }
          matched = !0;
          break;
        }
        if (def.type === "boolean" && arg === `--no-${def.long}`) {
          def.handler(!1), matched = !0;
          break;
        }
        if (def.type !== "boolean" && arg.startsWith(longFlag + "=")) {
          let value = arg.slice(longFlag.length + 1);
          def.handler(value), matched = !0;
          break;
        }
      }
      if (!matched) {
        if (arg.startsWith("-") && arg !== "-" && arg !== "--")
          throw Error(`Unknown option: ${arg}`);
        if (arg === "--") {
          i++;
          while (i < args.length)
            remaining.push(args[i]), i++;
          break;
        }
        remaining.push(arg);
      }
      i++;
    }
    return remaining;
  }
}

// src/BaseRegistry.ts
class BaseRegistry {
  implementations = /* @__PURE__ */ new Map;
  typeName;
  constructor(typeName) {
    this.typeName = typeName;
  }
  register(name, entry) {
    if (this.implementations.set(name, entry), entry.aliases)
      for (let alias of entry.aliases)
        this.implementations.set(alias, entry);
  }
  parse(spec) {
    let parts = spec.split(",");
    if (parts.length === 0 || parts[0] === "")
      throw Error(`Bad ${this.typeName} spec: ${spec}`);
    let name = parts[0], args = parts.slice(1), entry = this.implementations.get(name);
    if (!entry)
      throw Error(`Bad ${this.typeName}: ${name}`);
    let counts = entry.argCounts;
    if (Array.isArray(counts) ? !counts.includes(args.length) : args.length < counts.min) {
      let expected = Array.isArray(counts) ? counts.join(" or ") : `at least ${counts.min}`;
      throw Error(`Wrong number of arguments for ${this.typeName} ${name}: expected ${expected}, got ${args.length}
` + entry.longUsage);
    }
    return entry.create(...args);
  }
  has(name) {
    return this.implementations.has(name);
  }
  get(name) {
    return this.implementations.get(name);
  }
  listImplementations(prefix = "") {
    let entryToNames = /* @__PURE__ */ new Map, entries = [], sortedNames = [...this.implementations.keys()].sort();
    for (let name of sortedNames) {
      let entry = this.implementations.get(name), names = entryToNames.get(entry);
      if (!names)
        names = [], entryToNames.set(entry, names), entries.push(entry);
      names.push(name);
    }
    let result = "";
    for (let entry of entries) {
      let names = entryToNames.get(entry);
      result += `${prefix}${names.join(", ")}: ${entry.shortUsage}
`;
    }
    return result;
  }
  showImplementation(name) {
    let entry = this.implementations.get(name);
    if (!entry)
      return `Bad ${this.typeName}: ${name}
`;
    return entry.longUsage;
  }
  names() {
    return [...this.implementations.keys()];
  }
}

// src/Aggregator.ts
var aggregatorRegistry = new BaseRegistry("aggregator");
function makeAggregators(...specs) {
  let result = /* @__PURE__ */ new Map;
  for (let input of specs) {
    let spec = input, name, eqIndex = spec.indexOf("=");
    if (eqIndex >= 0)
      name = spec.slice(0, eqIndex), spec = spec.slice(eqIndex + 1);
    if (!name)
      name = spec.split(",").join("_").replace(/\//g, "_");
    result.set(name, aggregatorRegistry.parse(spec));
  }
  return result;
}
function mapInitial(aggrs) {
  let result = /* @__PURE__ */ new Map;
  for (let [name, aggr] of aggrs)
    result.set(name, aggr.initial());
  return result;
}
function mapCombine(aggrs, cookies, record) {
  let result = /* @__PURE__ */ new Map;
  for (let [name, aggr] of aggrs)
    result.set(name, aggr.combine(cookies.get(name), record));
  return result;
}
function mapSquish(aggrs, cookies) {
  let result = /* @__PURE__ */ new Map;
  for (let [name, aggr] of aggrs)
    result.set(name, aggr.squish(cookies.get(name)));
  return result;
}

// native/snippets/worker.ts
import { pathToFileURL } from "node:url";
import { Socket } from "node:net";
import { createInterface } from "node:readline";
import { once } from "node:events";
Object.defineProperty(Record, "sdk", { value: Object.freeze({
  Operation,
  CollectorReceiver,
  BaseRegistry,
  aggregatorRegistry,
  makeAggregators,
  mapInitial,
  mapCombine,
  mapSquish,
  Record,
  clearSortCache,
  Executor,
  transformCode,
  KeyGroups,
  KeySpec,
  findKey,
  setKey,
  NoSuchKeyError,
  clearKeySpecCaches
}) });
var write = process.stdout.write.bind(process.stdout);
async function send(data) {
  if (!write("\x1ERECS\t" + JSON.stringify(data) + `
`))
    await once(process.stdout, "drain");
}
async function plugin(path, args, inspect) {
  let { registerHooks } = await import("node:module");
  if (!registerHooks)
    throw Error("TypeScript plugins require Node 22.15 or later");
  let sdk = Record.sdk;
  globalThis.__recsSDK = sdk;
  let source = "export const {" + Object.keys(sdk).join(",") + "}=globalThis.__recsSDK";
  registerHooks({ resolve(specifier, context, next) {
    if (/(^|\/)src\/(Operation|Record|Aggregator|BaseRegistry|KeySpec|KeyGroups)\.[jt]s$/.test(specifier.replaceAll("\\", "/")))
      return { url: "data:text/javascript," + encodeURIComponent(source), shortCircuit: !0 };
    return next(specifier, context);
  } });
  let mod = await import(pathToFileURL(path).href), factory = mod.factory ?? (mod.default ? (next) => new mod.default(next) : null);
  if (inspect) {
    await send({ plugin: !!factory, documentation: mod.documentation });
    return;
  }
  if (!factory)
    throw Error("Module does not export a recs operation");
  let next = new CollectorReceiver, op = factory(next);
  return await op.init(args), await send({}), async (q) => {
    if (q.phase === "post")
      await op.finish();
    else
      await op.acceptRecord(new Record(q.r));
    await send({ output: next.records.splice(0) });
  };
}
async function main() {
  let fd = process.env.RECS_REQUEST_FD;
  delete process.env.RECS_REQUEST_FD;
  let input = fd ? new Socket({ fd: Number(fd), readable: !0, writable: !1 }) : process.stdin, lines = createInterface({ input, crlfDelay: 1 / 0 }), methods = /* @__PURE__ */ new Map, paths = [], states = /* @__PURE__ */ new Map, operation;
  for await (let text of lines) {
    let q = JSON.parse(text);
    if (operation) {
      await operation(q);
      continue;
    }
    if (q.mode === "plugin" || q.mode === "inspect") {
      operation = await plugin(q.imports, q.args, q.mode === "inspect");
      continue;
    }
    if (!methods.size) {
      for (let phase of ["pre", "code", "post"]) {
        let code = q.mode === "aggregate" ? q[phase] ? autoReturn(q[phase]) : "" : phase !== "code" ? q[phase] : q.mode === "xform" || q.mode === "annotate" ? q.code + `
;return r;` : q.mode === "join" ? q.code + `
;return d;` : autoReturn(q.code);
        methods.set(phase, Function("r", "$line", "$filename", "state", "__F", "push_input", "push_output", "B", "A", "filename", "d", "i", "Record", "$a", "$b", code ? "{" + code + `
}` : code));
      }
      await send({});
      continue;
    }
    if (q.release) {
      states.delete(q.release), await send({});
      continue;
    }
    let scope = q.scope ?? 0;
    if (!states.has(scope))
      states.set(scope, {});
    paths = q.paths ?? paths;
    let r = new Record(q.r), output = [], input = [], suppress = 0, printed = "", access = (i, put, v) => {
      let o = r.dataRef(), parts = paths[Number(i)];
      for (let j = 0;j < parts.length; j++) {
        let part = parts[j], k = Array.isArray(part) ? part[0] : part;
        if (!put) {
          o = o?.[k];
          continue;
        }
        if (j === parts.length - 1)
          return Object.defineProperty(o, k, { value: v, writable: !0, enumerable: !0, configurable: !0 }), !0;
        if (!Object.hasOwn(o, k) || o[k] == null || typeof o[k] !== "object")
          Object.defineProperty(o, k, { value: Array.isArray(parts[j + 1]) ? [] : {}, writable: !0, enumerable: !0, configurable: !0 });
        o = o[k];
      }
      return o;
    }, accessor = new Proxy(Object.create(null), {
      get: (_, i) => access(i, !1),
      set: (_, i, v) => access(i, !0, v)
    }), asRecords = (rows) => rows?.map((v) => new Record(v)) ?? [];
    process.stdout.write = (chunk) => (printed += String(chunk), !0);
    let value = methods.get(q.phase)(r, q.line, q.filename, states.get(scope), accessor, (...a) => {
      suppress = 1, input.push(...a);
    }, (...a) => {
      suppress = 1, output.push(...a);
    }, asRecords(q.before), asRecords(q.after), q.filename, r.dataRef(), q.other, Record, q.a, q.b);
    process.stdout.write = write, await send({ r, value, truth: Number(!!value), output, input, suppress, printed });
  }
}
main().catch((e) => {
  console.error(e.message), process.exit(1);
});
