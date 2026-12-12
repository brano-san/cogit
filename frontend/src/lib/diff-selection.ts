import type { Hunk } from "$lib/ipc";

/** Throwing away every line of a file that had no old side removes the file itself. */
export function discardsWholeNewFile(
  diff: { oldTotal: number; newTotal: number; hunks: readonly Hunk[] },
  keys: ReadonlySet<string>,
): boolean {
  if (diff.oldTotal !== 0 || diff.newTotal === 0) return false;
  let any = false;
  for (const hunk of diff.hunks) {
    for (const row of hunk.rows) {
      if (row.kind !== "insert") continue;
      if (!keys.has("i:" + row.new)) return false;
      any = true;
    }
  }
  return any;
}
