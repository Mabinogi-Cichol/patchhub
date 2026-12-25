import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { runInNewContext } from "node:vm";
import ts from "typescript";

const require = createRequire(import.meta.url);
const compiled = new Map<string, string>();

export function sourceLoader(modules: Record<string, any> = {}, globals: Record<string, any> = {}, append: Record<string, string> = {}) {
  const loaded: Record<string, any> = {};
  function load(name: string): Record<string, any> {
    if (loaded[name]) return loaded[name];
    const key = name + (append[name] ?? "");
    if (!compiled.has(key)) {
      const tsx = new URL(`../src/${name}.tsx`, import.meta.url);
      const source = readFileSync(existsSync(tsx) ? tsx : new URL(`../src/${name}.ts`, import.meta.url), "utf8");
      compiled.set(key, ts.transpileModule(source + (append[name] ?? ""), {
        compilerOptions: { jsx: ts.JsxEmit.ReactJSX, module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
      }).outputText);
    }
    const exports: Record<string, any> = loaded[name] = {};
    runInNewContext(compiled.get(key)!, { ...globals, exports,
      require: (id: string) => modules[id] ?? (id.startsWith("./") ? load(id.slice(2)) : require(id)),
    });
    return exports;
  }
  return load;
}
