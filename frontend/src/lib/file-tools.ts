import { commandMatchesFiles } from "./user-commands";
import type { DiffSpec } from "./ipc";
import { confirmation } from "$stores/confirm.svelte";

export interface FileTool {
  patterns: string;
  kind: "builtin" | "external" | "viewer";
  program: string;
  args: string;
}

export function knownRules(value: unknown, merge: boolean): FileTool[] {
  if (!Array.isArray(value)) return [];
  return value.filter((r): r is FileTool =>
    r && typeof r.patterns === "string" && typeof r.program === "string" && typeof r.args === "string" &&
    (r.kind === "builtin" || r.kind === "external" || (!merge && r.kind === "viewer"))
  );
}

export function matches(rules: FileTool[], path: string): FileTool[] {
  return rules.filter(rule => rule.patterns.trim() && commandMatchesFiles(rule, [path]));
}

export function comparison(spec: DiffSpec, working: boolean, hasHead = true): DiffSpec {
  return working && hasHead && spec.kind === "indexVsHead" ? { kind: "commitVsWorkTree", oid: "HEAD" } : spec;
}

type Rename = { path: string; oldPath?: string | null };

export function comparisonRequest(
  requested: DiffSpec, path: string, files: { staged: readonly Rename[]; unstaged: readonly Rename[] },
  working: boolean, hasHead: boolean,
) {
  const spec = comparison(requested, working, hasHead);
  const list = requested.kind === "indexVsHead" ? files.staged
    : requested.kind === "workTreeVsIndex" ? files.unstaged : undefined;
  return { spec, oldPath: list?.find(file => file.path === path)?.oldPath ?? null };
}

export async function chooseTool(rules: FileTool[], path: string): Promise<FileTool | null | undefined> {
  const found = matches(rules, path);
  if (found.length <= 1) return found[0];
  const { yes, choice } = await confirmation.askWithChoice({
    title: "Choose Tool", message: path, confirm: "Open",
    choice: { label: "Tool", value: "0", options: found.map((r, i) =>
      [String(i), (r.kind === "builtin" ? "Built-in" : r.program || "Git default") + " (" + r.patterns + ")"]) },
  });
  return yes ? found[Number(choice)] : null;
}
