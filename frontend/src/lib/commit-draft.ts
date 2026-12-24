import { folderName } from "./repo-list";

/** The lines of `commit.template` that are hints to the writer. `git commit` strips them
    after the editor, and so does Cogit's commit (commit_write.rs); a `#` line of the
    user's own, like `#123 fix`, is a subject and stays. */
function hints(template: string): Set<string> {
  return new Set(
    template
      .split("\n")
      .map((line) => line.trimEnd())
      .filter((line) => line.startsWith("#")),
  );
}

/** The message as it will be committed. */
export function withoutHints(message: string, template: string | null): string {
  if (template === null) return message;
  const hidden = hints(template);
  return message
    .split("\n")
    .filter((line) => !hidden.has(line.trimEnd()))
    .join("\n");
}

/** Something of the user's own to commit: not blank once the hints are gone, and not the
    template left as it was — `git commit` refuses that one as unedited. */
export function hasOwnText(message: string, template: string | null): boolean {
  const own = withoutHints(message, template).trim();
  if (own === "") return false;
  return template === null || own !== withoutHints(template, template).trim();
}

/** What the field opens with: the saved draft, else the template. */
export function initialMessage(saved: string | null, template: string | null): string {
  return saved ?? template ?? "";
}

/** What the field holds once a commit is made: the template again, as the next
    `git commit` would open with it. */
export function messageAfterCommit(template: string | null): string {
  return template ?? "";
}

/** What a finished commit does to the box. The panels may show another repository by now
    (a hook ran while the user clicked on): then the field belongs to that one and is left
    alone, and only the draft of the repository the commit was made in is dropped. */
export function afterCommit(
  made: boolean,
  keyAtStart: string,
  keyNow: string,
): { resetField: boolean; forgetKey: string | null } {
  if (!made) return { resetField: false, forgetKey: null };
  return keyAtStart === keyNow
    ? { resetField: true, forgetKey: null }
    : { resetField: false, forgetKey: keyAtStart };
}

/** A refusal (a hook, say) can arrive after the user moved on: the error is then shown over
    another repository, so its title says which one the commit was made in. */
export function commitFailureTitle(startedIn: string, shownNow: string | undefined): string {
  return shownNow === undefined || shownNow === startedIn
    ? "Could not commit"
    : `Could not commit in ${folderName(startedIn)}`;
}

/** What to keep in storage for the next start; `null` keeps nothing. The untouched
    template is not a draft: kept, it would outlive a change to the template itself. */
export function draftToSave(message: string, template: string | null): string | null {
  return message === "" || message === template ? null : message;
}

export interface CommitBoxState {
  message: string;
  template: string | null;
  stagedCount: number;
  amend: boolean;
  /** The file list is being read back. */
  busy: boolean;
  /** A commit this box started has not returned yet. */
  committing: boolean;
  /** Every staged file is hidden by the filter (T6.8). */
  scopeEmpty: boolean;
  /** HEAD has no commit yet, so there is nothing to amend. */
  unborn: boolean;
}

/** Amend as it will be sent: ticked, and with a commit there to amend. */
export function amends(box: Pick<CommitBoxState, "amend" | "unborn">): boolean {
  return box.amend && !box.unborn;
}

/** Why the Commit button and Ctrl+Enter may not start a commit, shown on the button; `null`
    when they may. Amend too needs a staged file in view when some are staged: git has no
    `--amend --only` without paths. `noFiles`: the words where the files come from elsewhere. */
export function commitBlocker(box: CommitBoxState, noFiles = "Stage the changes to commit first"): string | null {
  if (box.committing) return "Committing…";
  if (box.busy) return "Reading the changed files…";
  if (!hasOwnText(box.message, box.template)) return "Write a commit message first";
  if (box.stagedCount === 0 && !amends(box)) return noFiles;
  if (box.scopeEmpty) return "The filter hides every staged file; clear it to commit them";
  return null;
}

export function canCommit(box: CommitBoxState): boolean {
  return commitBlocker(box) === null;
}
export function commitDraftKey(root: string): string {
  return `cogit:draft:${root}`;
}
