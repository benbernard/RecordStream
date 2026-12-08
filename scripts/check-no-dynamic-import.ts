/**
 * CI/lint script that ensures no runtime dynamic imports (await import(...))
 * appear in the codebase. Static imports should always be used instead.
 *
 * Exceptions:
 *   - Type-level imports: `import("./foo").Type`, `typeof import("./foo")`
 *   - Lines with `// dynamic-import-ok` comment (for optional deps like pg, mongodb)
 *
 * Usage: bun scripts/check-no-dynamic-import.ts
 * Exit code 0 = all good, non-zero = violations found.
 */

import { readdirSync, statSync, readFileSync } from "node:fs";
import { join, relative } from "node:path";

const ROOT = join(import.meta.dir, "..");
const SCAN_DIRS = [
  join(ROOT, "src"),
  join(ROOT, "tests"),
  join(ROOT, "bin"),
];

const EXTENSIONS = new Set([".ts", ".tsx"]);

interface Violation {
  file: string;
  line: number;
  text: string;
}

function collectFiles(dir: string): string[] {
  const results: string[] = [];
  let entries: string[];
  try {
    entries = readdirSync(dir);
  } catch {
    return results;
  }
  for (const entry of entries) {
    const full = join(dir, entry);
    const st = statSync(full, { throwIfNoEntry: false });
    if (!st) continue;
    if (st.isDirectory()) {
      results.push(...collectFiles(full));
    } else if (EXTENSIONS.has(full.slice(full.lastIndexOf(".")))) {
      results.push(full);
    }
  }
  return results;
}

/**
 * Check if an `import(...)` on a line is a type-level import rather than
 * a runtime dynamic import. Type-level patterns:
 *   - `typeof import("...")` — type queries
 *   - `: import("...")` — type annotations
 *   - `as typeof import("...")` — type assertions
 *   - `import("...").SomeType` used in type position (after : or as or extends)
 *   - `require(...) as typeof import(...)` — type cast on require
 *   - `type Foo = import("...")` — type aliases
 */
function isTypeLevelImport(line: string): boolean {
  const trimmed = line.trimStart();

  // Type alias: `type Foo = import("...")`
  if (/^\s*type\s+\w+\s*=\s*import\s*\(/.test(line)) return true;

  // `typeof import(...)` anywhere on the line
  if (/typeof\s+import\s*\(/.test(line)) return true;

  // Type annotation position: `: import("...")`
  if (/:\s*import\s*\(/.test(line)) return true;

  // Type parameter: `<import("...")`
  if (/<\s*import\s*\(/.test(line)) return true;

  // `as import(...)` type assertion
  if (/as\s+import\s*\(/.test(line)) return true;

  // Interface/type extending: `extends import("...")`
  if (/extends\s+import\s*\(/.test(line)) return true;

  // Standalone type expression: `import("...").SomeType` with no await/const/let/var
  // This catches things like function parameter types
  if (/import\s*\([^)]+\)\.\w/.test(trimmed) && !/await\s+import/.test(trimmed)) return true;

  return false;
}

function scan(): Violation[] {
  const violations: Violation[] = [];

  for (const dir of SCAN_DIRS) {
    for (const file of collectFiles(dir)) {
      const content = readFileSync(file, "utf-8");
      const lines = content.split("\n");

      for (let i = 0; i < lines.length; i++) {
        const line = lines[i]!;
        const trimmed = line.trimStart();

        // Skip comment lines
        if (trimmed.startsWith("//") || trimmed.startsWith("*")) continue;

        // Skip lines with opt-out comment
        if (line.includes("dynamic-import-ok")) continue;

        // Skip static import declarations
        if (/^\s*import\s+(?:type\s+)?[{*"']/.test(line)) continue;
        if (/^\s*import\s+\w+\s+from/.test(line)) continue;

        // Check for import( pattern (not preceded by a dot like import.meta)
        if (!/(?<!\.)import\s*\(/.test(line)) continue;

        // Skip type-level imports
        if (isTypeLevelImport(line)) continue;

        violations.push({
          file: relative(ROOT, file),
          line: i + 1,
          text: trimmed,
        });
      }
    }
  }

  return violations;
}

const violations = scan();

if (violations.length === 0) {
  console.log("check-no-dynamic-import: OK — no runtime dynamic imports found.");
  process.exit(0);
} else {
  console.error(
    `check-no-dynamic-import: FAIL — found ${violations.length} runtime dynamic import(s):\n`,
  );
  for (const v of violations) {
    console.error(`  ${v.file}:${v.line}`);
    console.error(`    ${v.text}`);
    console.error(`    (add "// dynamic-import-ok" to suppress)\n`);
  }
  process.exit(1);
}
