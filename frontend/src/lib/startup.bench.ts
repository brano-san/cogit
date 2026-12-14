import { readFileSync, statSync } from "node:fs";
import { expect, it } from "vitest";

it("keeps Preferences and the diff editor outside the startup scripts of the production build", () => {
  const dist = new URL("../../dist/", import.meta.url);
  const html = readFileSync(new URL("index.html", dist), "utf8");
  const scripts = Array.from(html.matchAll(/assets\/[\w.-]+\.js/g), match => new URL(match[0], dist));
  const main = scripts.find(file => file.pathname.includes("/main-"))!;
  console.log("main", statSync(main).size, "startup", scripts.reduce((sum, file) => sum + statSync(file).size, 0));
  const script = readFileSync(main, "utf8");
  for (const pattern of [/SettingsPanel-[\w-]+\.js/, /DiffView-[\w-]+\.js/]) {
    const chunk = script.match(pattern)?.[0];
    expect(chunk).toBeDefined();
    expect(html).not.toContain(chunk);
    expect(statSync(new URL("assets/" + chunk, dist)).size).toBeGreaterThan(0);
  }
});
