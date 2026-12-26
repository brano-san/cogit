import { expect, it } from "vitest";
import { CogitError } from "$lib/ipc";
import { probeFailure } from "./probe-failure";

const refusal = (stderr: string) => new CogitError({
  kind: "command",
  data: { id: 1, operation: "Fetch", command: "git fetch", exitCode: 128, stdout: "", stderr, summary: "fatal: failed", repo: "D:/app", authRequired: null },
});

it.each([
  ["ERROR: Repository not found.\nfatal: Could not read from remote repository.\n", "The repository was not found on the server", "ERROR: Repository not found."],
  ["remote: \nfatal: repository 'https://git.example.org/app.git/' not found", "The repository was not found on the server", "fatal: repository 'https://git.example.org/app.git/' not found"],
  ["ssh: Could not resolve hostname git.example.org: No such host", "The server could not be found", "ssh: Could not resolve hostname git.example.org: No such host"],
  ["git@github.com: Permission denied (publickey).", "The server refused the sign-in", "git@github.com: Permission denied (publickey)."],
  ["fatal: could not read Username for 'https://github.com': terminal prompts disabled", "The server refused the sign-in", "fatal: could not read Username"],
  ["Host key verification failed.", "host key is not trusted", "Host key verification failed."],
])("says what %j means and what Git said", (stderr, meaning, line) => {
  const text = probeFailure(refusal(stderr));
  expect(text).toContain(meaning);
  expect(text).toContain(`\nGit: ${line}`);
});

it("quotes Git alone when it does not know the message", () => {
  expect(probeFailure(refusal("fatal: something new"))).toBe("Git: fatal: something new");
  expect(probeFailure(refusal(""))).toBe("Git: fatal: failed");
});
