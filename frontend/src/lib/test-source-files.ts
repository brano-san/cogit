import { readdirSync, statSync } from "node:fs";
import { join } from "node:path";

const source = (name: string) => /\.(svelte|ts)$/.test(name) && !/\.(test|d)\.ts$/.test(name);

export function sourceFiles(root: string, include = source): string[] {
  const found: string[] = [];
  function visit(dir: string) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const path = join(dir, entry.name);
      if (entry.isDirectory() || (entry.isSymbolicLink() && statSync(path).isDirectory())) visit(path);
      else if (include(entry.name)) found.push(path);
    }
  }
  visit(root);
  return found;
}
