import type { RepoId, SparseChange, SparseFolder, SparsePreview, SparseState } from "./bindings";
import { commands, unwrap } from "./call";

export type { SparseChange, SparseFolder, SparsePreview, SparseState };

/** Repository ▸ Sparse Checkout (F-955). */
export async function sparseState(repo: RepoId) {
  return unwrap(await commands.sparseState(repo));
}

export async function sparseFolders(repo: RepoId, dir: string) {
  return unwrap(await commands.sparseFolders(repo, dir));
}

export async function sparsePreview(repo: RepoId, change: SparseChange) {
  return unwrap(await commands.sparsePreview(repo, change));
}

/** A turn of the repository's lane, which the footer can cancel. */
export async function sparseApply(repo: RepoId, change: SparseChange) {
  unwrap(await commands.sparseApply(repo, change));
}
