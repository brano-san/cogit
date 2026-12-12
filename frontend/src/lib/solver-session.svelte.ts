import { untrack } from "svelte";
import type { EditorOptions } from "./solver-editor";

export function createSolverSession<T extends { setOptions(options: EditorOptions): void }>(
  create: (initial: EditorOptions) => T,
  options: () => EditorOptions,
): T {
  const editor = untrack(() => create(options()));
  $effect(() => {
    const next = options();
    untrack(() => editor.setOptions(next));
  });
  return editor;
}
