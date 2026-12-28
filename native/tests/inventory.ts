// Enumerate declarations without importing application modules. In particular,
// fromdb.test.ts attempts live database connections at module initialization.
import ts from "typescript";
import { readFileSync } from "node:fs";
import { basename } from "node:path";

for (const source of new Bun.Glob("tests/**/*.test.ts").scanSync(".")) {
  const file = ts.createSourceFile(source, readFileSync(source, "utf8"), ts.ScriptTarget.Latest, true);
  const arrays = new Map<string, string[]>();
  function visit(node: ts.Node, loop?: string) {
    if (ts.isVariableDeclaration(node) && node.initializer && ts.isArrayLiteralExpression(node.initializer)) {
      arrays.set(node.name.getText(), node.initializer.elements.filter(ts.isStringLiteral).map(x => x.text));
    }
    if (ts.isForOfStatement(node)) loop = node.expression.getText();
    if (ts.isCallExpression(node) && ["it", "test"].includes(node.expression.getText())) {
      const token = node.arguments[0]!;
      const line = file.getLineAndCharacterOfPosition(node.getStart()).line + 1;
      function record(name: string, group?: string) {
        console.log(JSON.stringify({ source, line, name, group }));
      }
      if (ts.isStringLiteralLike(token)) {
        if (!loop) record(token.text);
        else if (loop === "runners") {
          for (const lang of ["js", "python", "perl"]) record(token.text, `[${lang}]`);
        } else throw Error(`Unmapped test loop at ${source}:${line}`);
      } else if (ts.isTemplateExpression(token) && loop && arrays.has(loop) && token.templateSpans.length === 1) {
        for (const item of arrays.get(loop)!) {
          const key = loop === "components" ? basename(item, ".tsx") : item;
          record(token.head.text + key + token.templateSpans[0]!.literal.text);
        }
      } else throw Error(`Unmapped dynamic test at ${source}:${line}`);
    }
    ts.forEachChild(node, child => visit(child, loop));
  }
  visit(file);
}
