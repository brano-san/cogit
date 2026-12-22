import type {
  LfsOp,
  RepoId,
  RepoSetting,
  RepoSettingChange,
  SubmoduleOp,
  SubtreeOp,
} from "./bindings";
import { commands, unwrap } from "./call";

export type { LfsOp, RepoSetting, RepoSettingChange, SubmoduleOp, SubtreeOp };

/** Empty `paths` means every submodule, for Initialize and Synchronize only. */
export async function submoduleOp(repo: RepoId, op: SubmoduleOp, paths: string[]) {
  unwrap(await commands.submoduleOp(repo, op, paths));
}

export async function addSubmodule(repo: RepoId, url: string, path: string, branch: string | null) {
  unwrap(await commands.addSubmodule(repo, url, path, branch));
}

export async function subtreeOp(repo: RepoId, op: SubtreeOp) {
  unwrap(await commands.subtreeOp(repo, op));
}

export async function subtreePrefixes(repo: RepoId) {
  return unwrap(await commands.subtreePrefixes(repo));
}

export async function lfsVersion() {
  return unwrap(await commands.lfsVersion());
}

export async function lfsOp(repo: RepoId, op: LfsOp) {
  unwrap(await commands.lfsOp(repo, op));
}

export async function repoSettings(repo: RepoId) {
  return unwrap(await commands.repoSettings(repo));
}

/** Where issue ids in messages link to, most specific first (F-953). */
export async function issueTrackers(repo: RepoId) {
  return unwrap(await commands.issueTrackers(repo));
}

export async function writeRepoSettings(repo: RepoId, changes: RepoSettingChange[]) {
  unwrap(await commands.writeRepoSettings(repo, changes));
}
