import { toCogitError } from "$lib/ipc";

const KNOWN: readonly [RegExp, string][] = [
  [
    /repository .*not found|repository not found|does not appear to be a git repository|project you were looking for/i,
    "The repository was not found on the server. It may have been deleted or renamed, or your account has no access to it.",
  ],
  [/could not resolve host(?:name)?/i, "The server could not be found. Check the network connection and the remote's address."],
  [/host key verification failed/i, "The server's SSH host key is not trusted yet. Fetch once to check it."],
  [
    /permission denied|authentication failed|could not read (?:username|password)|terminal prompts disabled|access denied/i,
    "The server refused the sign-in. Fetch once to sign in.",
  ],
  [/timed out|connection refused|unreachable|operation too slow|couldn't connect|could not connect/i, "The server did not answer."],
];

export const NO_ANSWER = "The server did not answer in time.";

/** Why a background check of a remote failed, for the tooltip of the row's question mark:
    what it means first, then the line Git gave, which the log would otherwise keep to itself. */
export function probeFailure(error: unknown): string {
  const { detail, message } = toCogitError(error);
  if (detail.kind !== "command") return message;
  const text = detail.data.stderr;
  const meaning = KNOWN.find(([pattern]) => pattern.test(text))?.[1];
  const lines = text.split("\n").map((line) => line.trim()).filter((line) => line !== "" && !/^remote:\s*$/.test(line));
  const said = lines[0] ?? detail.data.summary;
  return meaning ? `${meaning}\nGit: ${said}` : `Git: ${said}`;
}
