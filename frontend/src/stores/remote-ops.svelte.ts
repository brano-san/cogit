import type { LfsState } from "$lib/file-columns";
import { lfsFileStates, lfsLocks, openSubmodule, type LfsLock, type RepoId } from "$lib/ipc";
import { notices } from "$stores/notices.svelte";
import {
  addSubmodule,
  lfsOp,
  lfsVersion,
  submoduleOp,
  subtreeOp,
  subtreePrefixes,
  type LfsOp,
} from "$lib/ipc/remote-ops";
import {
  LFS_DOWNLOAD,
  lfsMissingDialog,
  LFS_PRUNE,
  lfsTrackDialog,
  lfsTrackRequest,
  submoduleAddDialog,
  submoduleDialog,
  subtreeDialog,
  subtreeRequest,
  text,
  type DialogSpec,
  type Values,
} from "$lib/remote-dialogs";
import {
  submoduleScope,
  trackSuggestion,
  type LfsAction,
  type RemoteMenuActions,
  type SubmoduleAction,
  type SubtreeAction,
} from "$lib/remote-menu";
import { confirmation } from "$stores/confirm.svelte";
import { errors } from "$stores/errors.svelte";
import { network } from "$stores/network.svelte";
import { repository } from "$stores/repository.svelte";
import { submodules } from "$stores/submodules.svelte";

/** What the App hands over: the parts of its state this store cannot read itself. */
export interface RemoteHost {
  /** Ticked in the Files panel, or else the one open in the Diff panel. */
  files: () => readonly string[];
  /** The refresh every change to the repository ends with. */
  changed: (worked: RepoId) => Promise<void>;
  synchronize: () => void;
  addRemote: () => void;
  repoSettings: () => void;
}

interface Open {
  spec: DialogSpec;
  /** Resolves once the dialog may close; the work itself is reported, not thrown. */
  submit: (values: Values) => Promise<void>;
  /** A link the dialog shows under its text. */
  link?: string;
}

class RemoteOpsStore {
  dialog = $state.raw<Open | null>(null);
  /** `undefined` until asked, `null` when git has no `lfs` command. */
  lfs = $state<string | null | undefined>(undefined);
  /** Path → owner, as the LFS server last said; such a file is read-only for everyone else. */
  #locks = $state.raw<{ repo: RepoId; owners: ReadonlyMap<string, string> } | null>(null);

  /** Who holds the lock on `path` in the repository on screen, or undefined. */
  lockOwner(path: string): string | undefined {
    const held = this.#locks;
    return held && held.repo === repository.current?.repo ? held.owners.get(path) : undefined;
  }

  /** The files in Git LFS, read once per refresh of the list; empty when that fails. */
  #lfsFiles = $state.raw<{ repo: RepoId; states: ReadonlyMap<string, LfsState> } | null>(null);
  #lfsAsked = 0;

  lfsState(path: string): LfsState | undefined {
    const held = this.#lfsFiles;
    const state = held && held.repo === repository.current?.repo ? held.states.get(path) : undefined;
    const owner = this.lockOwner(path);
    return state && owner !== undefined ? { ...state, lock: owner } : state;
  }

  async readLfsFiles(repo: RepoId, paths: string[]): Promise<void> {
    const asked = ++this.#lfsAsked;
    const found = await lfsFileStates(repo, paths).catch(() => []);
    if (asked === this.#lfsAsked) this.#lfsFiles = { repo, states: new Map(found.map((state) => [state.path, state])) };
  }

  async readLocks(repo: RepoId): Promise<LfsLock[]> {
    const found = await lfsLocks(repo);
    this.#locks = { repo, owners: new Map(found.map((lock) => [lock.path, lock.owner])) };
    return found;
  }

  async detectLfs(): Promise<void> {
    this.lfs = await lfsVersion().catch(() => null);
  }

  close(): void {
    this.dialog = null;
  }

  async submit(values: Values): Promise<void> {
    const open = this.dialog;
    if (!open) return;
    this.dialog = null;
    await open.submit(values);
  }

  actions(host: RemoteHost): RemoteMenuActions {
    return {
      synchronize: host.synchronize,
      addRemote: host.addRemote,
      repoSettings: host.repoSettings,
      submodule: (action) => void this.#submodule(action, host),
      subtree: (action) => void this.#subtree(action, host),
      lfs: (action) => void this.#lfs(action, host),
    };
  }

  /** A failure goes to the notifications with git's own output. */
  async #perform(
    host: RemoteHost,
    title: string,
    work: () => Promise<unknown>,
    refresh = true,
  ): Promise<void> {
    const shown = repository.current?.repo;
    try {
      await work();
    } catch (err) {
      errors.report(err, title);
    }
    if (refresh && shown) await host.changed(shown);
  }

  /** The repository that holds the submodules in `parent`: the top one, or an opened one. */
  async #owner(parent: string): Promise<RepoId | null> {
    const top = submodules.owner;
    if (parent === "" || top === null) return top;
    try {
      return (await openSubmodule(top, parent)).repo;
    } catch (err) {
      errors.report(err, "Could not open the submodule");
      return null;
    }
  }

  async #submodule(action: SubmoduleAction, host: RemoteHost): Promise<void> {
    const current = repository.current?.repo;
    if (action === "add") {
      if (!current) return;
      this.dialog = {
        spec: submoduleAddDialog(),
        submit: (values) =>
          this.#perform(host, "Could not add the submodule", () =>
            addSubmodule(current, text(values, "url"), text(values, "path"), text(values, "branch") || null),
          ),
      };
      return;
    }
    const scope = submoduleScope({
      children: submodules.children,
      open: submodules.open,
      selected: host.files(),
    });
    const owner = await this.#owner(scope.parent);
    if (!owner) return;
    if (action === "initialize" || action === "synchronize") {
      const paths = scope.path ? [scope.path] : [];
      await this.#perform(host, `Could not ${action} the submodules`, () => submoduleOp(owner, action, paths));
      return;
    }
    this.dialog = {
      spec: submoduleDialog(action, scope.choices, scope.path),
      submit: (values) =>
        this.#perform(host, `Could not ${action} the submodule`, () =>
          submoduleOp(owner, action, [text(values, "path")]),
        ),
    };
  }

  async #subtree(action: SubtreeAction, host: RemoteHost): Promise<void> {
    const repo = repository.current?.repo;
    if (!repo) return;
    const prefixes = action === "add" ? [] : await subtreePrefixes(repo).catch(() => []);
    this.dialog = {
      spec: subtreeDialog(action, { prefixes, remotes: network.remotes }),
      submit: (values) =>
        this.#perform(host, `Could not ${action} the subtree`, () => subtreeOp(repo, subtreeRequest(action, values))),
    };
  }

  async #lfs(action: LfsAction, host: RemoteHost): Promise<void> {
    const repo = repository.current?.repo;
    if (!repo) return;
    // Locks live on the server: nothing in the working tree changes, so nothing is reloaded.
    const run = (op: LfsOp) =>
      this.#perform(host, `Could not run git lfs ${op.kind}`, () => lfsOp(repo, op), op.kind !== "lock" && op.kind !== "unlock");
    switch (action) {
      case "install":
        if (this.lfs === null) {
          this.#explainMissing(false);
          return;
        }
        await run({ kind: "install" });
        return;
      case "track":
        this.dialog = {
          spec: lfsTrackDialog(trackSuggestion(host.files())),
          submit: (values) => run(lfsTrackRequest(values)),
        };
        return;
      case "lock":
      case "unlock":
        await run({ kind: action, paths: [...host.files()] });
        await this.readLocks(repo).catch(() => undefined);
        return;
      case "locks":
        try {
          const found = await this.readLocks(repo);
          if (found.length === 0) notices.hint("LFS Locks", "No file is locked.");
          else notices.inform("LFS Locks", found.map((lock) => `${lock.path} — ${lock.owner}`).join("\n"));
        } catch (err) {
          errors.report(err, "Could not read the LFS locks");
        }
        return;
      case "prune":
        if (await confirmation.ask(LFS_PRUNE)) await run({ kind: "prune" });
        return;
    }
  }

  /** Check Again asks git once more; still nothing, and the dialog says so. */
  #explainMissing(again: boolean): void {
    this.dialog = {
      spec: lfsMissingDialog(again),
      link: LFS_DOWNLOAD,
      submit: async () => {
        await this.detectLfs();
        if (this.lfs === null) this.#explainMissing(true);
      },
    };
  }
}

export const remoteOps = new RemoteOpsStore();
