import type { ResetMode } from "./ipc/bindings";

export interface ResetChoice {
  mode: ResetMode;
  label: string;
  explanation: string;
  /** Loses work, so it is confirmed before it runs. */
  destructive: boolean;
}

/** In the order of Reset Advanced…; `mixed` first because it is what plain Reset does. */
export const RESET_CHOICES: readonly ResetChoice[] = [
  {
    mode: "mixed",
    label: "Mixed",
    explanation:
      "Move the branch and replace the index. Working files stay unchanged. Undo can restore staged changes, including index-only edits.",
    destructive: false,
  },
  {
    mode: "soft",
    label: "Soft",
    explanation:
      "Move the branch only. The index and the working tree stay as they are, so the commits left behind show up as staged changes.",
    destructive: false,
  },
  {
    mode: "hard",
    label: "Hard",
    explanation:
      "Move the branch and make the index and the working tree match the commit. Uncommitted changes to tracked files are thrown away.",
    destructive: true,
  },
  {
    mode: "keep",
    label: "Keep",
    explanation:
      "Reset the index, even at the current commit. Git refuses overlapping local changes. Undo can restore the previous index.",
    destructive: false,
  },
  {
    mode: "merge",
    label: "Merge",
    explanation:
      "Reset the index and update files, including conflicted files. Staged changes can be lost. Git refuses overlapping unstaged changes.",
    destructive: true,
  },
];

export function resetChoice(mode: ResetMode): ResetChoice {
  return RESET_CHOICES.find((choice) => choice.mode === mode) ?? RESET_CHOICES[0]!;
}
