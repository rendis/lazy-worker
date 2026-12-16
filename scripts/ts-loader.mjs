import { existsSync } from "node:fs";
import { registerHooks } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import { dirname, resolve } from "node:path";

// `src/bridge/desktop-types.ts` reads `location.search` at module evaluation for browser preview flags.
if (!("location" in globalThis)) {
  Object.defineProperty(globalThis, "location", { value: { search: "" }, configurable: true });
}

// Lets `node --test` run pure TypeScript modules under src/ that use extensionless relative imports (Bundler resolution).
registerHooks({
  resolve(specifier, context, nextResolve) {
    if ((specifier.startsWith("./") || specifier.startsWith("../")) && !/\.[a-z0-9]+$/i.test(specifier) && context.parentURL?.startsWith("file:")) {
      const base = resolve(dirname(fileURLToPath(context.parentURL)), specifier);
      if (existsSync(`${base}.ts`)) return { url: pathToFileURL(`${base}.ts`).href, shortCircuit: true };
      if (existsSync(resolve(base, "index.ts"))) return { url: pathToFileURL(resolve(base, "index.ts")).href, shortCircuit: true };
    }
    return nextResolve(specifier, context);
  },
});
