import { expect, it } from "vitest";
import { SLOW_ANSWER_MS, timedCommands } from "./ipc-timing";

// The backend logs its own time; what the page waited on top — the bridge, JSON, a queue in
// the page — showed nowhere (R-1016).
it("logs a command whose answer reached the page late, by the backend's name for it", async () => {
  let now = 0;
  const lines: string[] = [];
  let release: (value: string) => void = () => {};
  const raw = {
    repoPulse: () => new Promise<string>((resolve) => (release = resolve)),
    readSetting: () => Promise.resolve("fast"),
    logFromFrontend: () => Promise.resolve(null),
    popupContextMenu: () => Promise.resolve(null),
  };
  const commands = timedCommands(raw, (line) => lines.push(line), () => now);

  const pulse = commands.repoPulse();
  now = SLOW_ANSWER_MS + 340;
  release("pulse");
  expect(await pulse).toBe("pulse");
  expect(await commands.readSetting()).toBe("fast");
  expect(commands.logFromFrontend).toBe(raw.logFromFrontend);
  // It answers when the user closes the menu.
  expect(commands.popupContextMenu).toBe(raw.popupContextMenu);
  expect(lines).toEqual([`repo_pulse answered the page in ${SLOW_ANSWER_MS + 340}ms`]);
});

it("logs a late failure too, and passes the failure on", async () => {
  let now = 0;
  const lines: string[] = [];
  const raw = {
    showRepository: () => {
      now = 900;
      return Promise.reject(new Error("gone"));
    },
  };
  const commands = timedCommands(raw, (line) => lines.push(line), () => now);
  await expect(commands.showRepository()).rejects.toThrow("gone");
  expect(lines).toEqual(["show_repository failed at the page in 900ms"]);
});
