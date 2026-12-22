import { GIT_NOT_FOUND_HINT } from "$lib/git-missing";
import { timedCommands } from "$lib/ipc-timing";
import { trace } from "$lib/trace";
import { commands as untimed, type GitError, type ModuleProblem } from "./bindings";

/** Every module here calls the backend through these, so a slow answer is always in the log
    (R-1016). `trace` itself, and a spare window's long wait, take the untimed ones. */
export const commands = timedCommands(untimed, (line) => trace("ipc", line, "warn"));

export function unwrap<T>(result: { status: "ok"; data: T } | { status: "error"; error: GitError }): T {
  if (result.status === "error") {
    throw new CogitError(result.error);
  }
  return result.data;
}

/** Carries the raw `GitError` untouched so the dialog can show Git's own output (INV-05). */
export class CogitError extends Error {
  readonly detail: GitError;

  constructor(detail: GitError) {
    super(describeError(detail));
    this.name = "CogitError";
    this.detail = detail;
  }
}

/** What a store keeps as its `error`: a failure from the backend as it came, anything
    else wrapped as internal. */
export function toCogitError(err: unknown): CogitError {
  return err instanceof CogitError ? err : new CogitError({ kind: "internal", data: String(err) });
}

function describeError(error: GitError): string {
  switch (error.kind) {
    case "command":
      return `${error.data.command} failed with exit code ${error.data.exitCode ?? "unknown"}`;
    case "repoNotFound":
      return `Not a Git repository: ${error.data}`;
    case "repoMissing":
      return `The repository folder is no longer on disk: ${error.data}`;
    // A refusal says what is wrong in its own words; most are not about the repository.
    case "invalidState":
      return error.data;
    case "io":
      return `I/O error: ${error.data}`;
    case "gitNotFound":
      return `${error.data}
${GIT_NOT_FOUND_HINT}`;
    case "internal":
      return `Internal error: ${error.data}`;
    case "moduleUnavailable":
      return describeModuleProblem(error.data);
    case "configInvalid":
      return error.data.line === null
        ? `Git refused the config: ${error.data.message}`
        : `Git refused the config at line ${error.data.line}: ${error.data.message}`;
    case "cancelled":
      return `Canceled: ${error.data}`;
    case "unavailable":
      return error.data;
  }
}

/** The backend's wording, in the one place the frontend writes it (R-149). */
export function describeModuleProblem(problem: ModuleProblem): string {
  switch (problem.reason) {
    case "missing":
      return `Directory does not exist: ${problem.path}`;
    case "notInitialised":
      return `Submodule is not initialized: ${problem.path}`;
    case "danglingGitFile":
      return problem.foreign
        ? `The .git file of ${problem.path} points to ${problem.target}, which does not exist on this system — the path was written by another operating system.`
        : `The .git file of ${problem.path} points to ${problem.target}, which does not exist.`;
    case "notARepository":
      return `Not a Git repository: ${problem.path}: ${problem.detail}`;
  }
}
