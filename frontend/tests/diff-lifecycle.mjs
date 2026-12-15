import assert from "node:assert/strict";
import { createRequire } from "node:module";
import { resolve } from "node:path";
import { build, loadConfigFromFile } from "vite";
import { svelte } from "@sveltejs/vite-plugin-svelte";

const { chromium } = createRequire(import.meta.url)("playwright-core");
const root = resolve(import.meta.dirname, "..");
const { config } = await loadConfigFromFile({ command: "build", mode: "production" }, resolve(root, "vite.config.ts"));
const { output } = await build({
  root, configFile: false, plugins: [svelte()], resolve: config.resolve, define: config.define, logLevel: "error",
  build: {
    write: false, target: "esnext", cssCodeSplit: false,
    rollupOptions: { input: resolve(import.meta.dirname, "diff-lifecycle.svelte.js") },
  },
});
const browser = await chromium.launch({ executablePath: process.env.CHROME_BIN });
try {
  const page = await browser.newPage();
  const session = await page.context().newCDPSession(page);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.route("http://cogit.test/", route => route.fulfill({
    contentType: "text/html",
    body: '<main style="height:100vh;display:flex;flex-direction:column"></main>',
  }));
  await page.goto("http://cogit.test/");
  await page.evaluate(() => {
    window.__TAURI_INTERNALS__ = {
      metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main" } },
      transformCallback: () => 1,
      invoke: async op => op === "read_settings" ? "{}" : null,
    };
  });
  await page.addStyleTag({ content: output.find(item => item.fileName.endsWith(".css")).source });
  await page.addScriptTag({ type: "module", content: output.find(item => item.isEntry).code });
  await page.waitForFunction(() => window.retained?.() === 20_000, null, { timeout: 5000 });
  await page.evaluate(() => window.replace());
  await page.getByText("replacement", { exact: true }).first().waitFor({ timeout: 5000 });
  await session.send("HeapProfiler.collectGarbage");
  const retained = await page.evaluate(() => window.retained());
  const { pending, searches, frames, timers } = await page.evaluate(() => window.closeDuringFind());
  assert.ok(pending > 0);
  assert.equal(searches, 1);
  assert.deepEqual({ retained, frames, timers, errors }, { retained: 0, frames: 0, timers: 0, errors: [] });
  console.log("Released 20,000 rows and canceled pending reveal and Find.");
} finally {
  await browser.close();
}
