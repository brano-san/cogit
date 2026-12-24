/** What Stage takes. An ignored, skipped or unchanged row is listed only because a view
    switch asked for it: git refuses it by name, or skips it. */
const CHANGES = new Set<string>([
  "added",
  "modified",
  "deleted",
  "renamed",
  "copied",
  "untracked",
  "conflicted",
]);

export function isChange(file: { status: string }): boolean {
  return CHANGES.has(file.status);
}
