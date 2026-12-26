import { CogitError, type GitCommandError, type GitError, type GitOutput } from "$lib/ipc";
import { FIX_GIT, TRUST_DIRECTORY, type HealthAction, type HealthPlace, type HealthWarning } from "$lib/health";
import { logContent } from "$lib/output-highlight";
import { folderName } from "$lib/repo-list";

/** `info` is how an operation the user started ended; it never counts as an error. */
export type NoticeSeverity = "error" | "warning" | "info";

/** One entry of the notification window: a failure, or something wrong with a repository. */
export interface Notice {
  key: string;
  severity: NoticeSeverity;
  title: string;
  body: string;
  /** Raw git output, shown whole; absent when there is none or it is too long for here. */
  output?: string;
  outputLines?: number;
  places?: HealthPlace[];
  fixes?: string[];
  docs?: string;
  /** What Copy puts on the clipboard: everything someone would have to ask for anyway. */
  report: string;
  record?: number;
  warning?: string;
  action?: HealthAction;
  repeats: number;
  /** A hint: it leaves by itself this long after it came up. */
  fadesAfterMs?: number;
}

/** Long enough to read `text` at an easy pace, never a blink and never a fixture. */
export function readingMs(text: string): number {
  return Math.min(12_000, Math.max(4_000, 2_000 + text.length * 50));
}

/** Past this the output belongs in the output window, which is virtualized (R-90). */
export const OUTPUT_LINES_SHOWN = 400;

export const PLACES_SHOWN = 5;

export function noticeBlocker(notice: Notice, supported: boolean, progress: string | null, more: number) {
  if (!notice.action) return null;
  if (notice.action.unavailable) return notice.action.unavailable;
  if (!supported) return "Use the main window to fix this problem.";
  if (notice.action.id === FIX_GIT) return null;
  if (progress !== null) return progress;
  if (!notice.action.targets.length) return "No folders are available. Refresh the repository.";
  if (more && notice.action.id === TRUST_DIRECTORY) return "Show all folders before trusting them.";
  return null;
}

type CommandRun = Pick<GitCommandError, "command" | "exitCode" | "stdout" | "stderr" | "repo"> &
  Partial<Pick<GitOutput, "durationMs" | "startedAtMs">>;

export function commandReport(run: CommandRun): string {
  const facts = [`Command: ${run.command}`, `Exit code: ${run.exitCode ?? "did not start"}`];
  if (run.durationMs !== undefined) facts.push(`Duration: ${run.durationMs} ms`);
  if (run.startedAtMs !== undefined) {
    facts.push(`Started: ${new Date(run.startedAtMs).toLocaleString()}`);
  }
  facts.push(`Repository: ${folderName(run.repo)}`);
  facts.push("");
  const { text } = logContent(run.stdout, run.stderr);
  if (text) facts.push(text);
  return facts.join("\n");
}

export function commandNotice(
  run: CommandRun & Pick<GitCommandError, "id" | "operation" | "summary">,
): Notice {
  const text = [run.stderr, run.stdout].filter((part) => part.trim() !== "").join("\n").trimEnd();
  let lines = text === "" ? 0 : 1;
  for (let i = text.indexOf("\n"); i !== -1; i = text.indexOf("\n", i + 1)) lines++;
  const notice: Notice = {
    key: `command:${run.id}`,
    severity: "error",
    title: `${run.operation} failed`,
    body: run.summary,
    report: commandReport(run),
    record: run.id,
    repeats: 1,
  };
  if (lines > OUTPUT_LINES_SHOWN) notice.outputLines = lines;
  else if (lines > 0) notice.output = text;
  return notice;
}

export function asCogitError(value: unknown): CogitError | null {
  if (value === null || value === undefined) return null;
  if (value instanceof CogitError) return value;
  if (typeof value === "object" && "kind" in value && "data" in value) {
    return new CogitError(value as GitError);
  }
  const text =
    value instanceof Error
      ? value.message
      : typeof value === "object" && "message" in value
        ? String((value as { message: unknown }).message)
        : String(value);
  return new CogitError({ kind: "invalidState", data: text });
}

/** `title` says what did not work — the operation, never "Cogit stopped" (R-178). */
export function errorNotice(error: CogitError, title: string, seq: number): Notice {
  if (error.detail.kind === "command") return commandNotice(error.detail.data);
  const notice: Notice = {
    key: `error:${seq}`,
    severity: "error",
    title,
    body: error.message,
    report: `${title}\n${error.message}`,
    repeats: 1,
  };
  if (error.detail.kind === "gitNotFound") notice.action = { id: FIX_GIT, label: "Fix…", targets: [] };
  return notice;
}

export function warningNotice(warning: HealthWarning): Notice {
  const lines = [
    warning.title,
    "",
    warning.body,
    "",
    ...warning.places.map((place) =>
      place.detail ? `${place.label}  ${place.detail}` : place.label,
    ),
  ];
  if (warning.fixes.length > 0) lines.push("", ...warning.fixes);
  const notice: Notice = {
    key: `warning:${warning.id}`,
    severity: "warning",
    title: warning.title,
    body: warning.body,
    places: warning.places,
    fixes: warning.fixes,
    docs: warning.docs,
    report: lines.join("\n"),
    warning: warning.id,
    repeats: 1,
  };
  if (warning.action) notice.action = warning.action;
  return notice;
}

/** Newest first; an entry already queued is not queued twice, and the same failure again
    is a count on the one already there, moved to the front. */
export function pushError(errors: readonly Notice[], notice: Notice): Notice[] {
  if (errors.some((held) => held.key === notice.key)) return [...errors];
  const same = errors.find((held) => held.title === notice.title && held.body === notice.body);
  if (!same) return [notice, ...errors];
  const counted = notice.record === undefined ? same.repeats : same.repeats + 1;
  return [{ ...notice, repeats: counted }, ...errors.filter((held) => held !== same)];
}

export function queueOf(
  errors: readonly Notice[],
  warnings: readonly Notice[],
  results: readonly Notice[] = [],
): Notice[] {
  return [...errors, ...warnings, ...results];
}

export function placesShown(
  places: readonly HealthPlace[],
  expanded: boolean,
): { shown: readonly HealthPlace[]; more: number } {
  if (expanded || places.length <= PLACES_SHOWN + 1) return { shown: places, more: 0 };
  return { shown: places.slice(0, PLACES_SHOWN), more: places.length - PLACES_SHOWN };
}
