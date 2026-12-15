import { globSync } from 'node:fs';

for (const file of globSync('*.test.mjs', { cwd: import.meta.dirname })) {
  await import(`./${file}`);
}
