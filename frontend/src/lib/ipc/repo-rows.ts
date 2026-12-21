import { sshHost, SSH_DESKTOP_REASON } from "$lib/ssh-repositories";
import { commands } from "./bindings";
import { unwrap } from "./index";

/** Reads for list rows that are not on screen, by folder (doc/04-ipc-contract.md). */
export async function submoduleOutline(root: string, parent = "") {
  return unwrap(await commands.submoduleOutline(root, parent));
}

export type { RepoPulse } from "./bindings";

export async function repoPulse(root: string) {
  return unwrap(await commands.repoPulse(root));
}

/** Whether the server has commits HEAD lacks, from `ls-remote`: no fetch, no write (R-354).
    `null` — no upstream, or no such branch on the server. Never prompts. */
export async function pullProbe(root: string) {
  return unwrap(await commands.pullProbe(root));
}


/** Per root, the backend it lives on (`local`, `WSL: Ubuntu`, `SSH: host`), in order (M15). */
export function backendLabels(roots: string[]) {
  return commands.backendLabels(roots);
}

export async function desktopBlock(root: string) {
  return sshHost((await backendLabels([root]))[0]) ? SSH_DESKTOP_REASON : null;
}

export async function repositoryKeys(roots: readonly string[]) {
  return unwrap(await commands.repositoryKeys([...roots]));
}
