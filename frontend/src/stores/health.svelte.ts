import { groupFindings, visibleWarnings, type HealthWarning } from "$lib/health";
import { repositoryHealth, type RepoId } from "$lib/ipc";
import { readKey, writeKey } from "$lib/settings-file";
import type { IgnoredWarnings } from "$lib/suppressions";

const KEY = "health-ignored";

class HealthStore {
  ignored = $state.raw<IgnoredWarnings>({});

  #all = $state.raw<HealthWarning[]>([]);
  /** Per root, with the id it was open under: a switch keeps the id (R-351), and only a
      close and a new open change it. */
  #later = $state.raw<ReadonlyMap<string, { repo: RepoId; ids: ReadonlySet<string> }>>(new Map());
  #root = $state<string | null>(null);
  #checked: { repo: RepoId; name: string } | null = null;
  #read = 0;
  #changes = Promise.resolve();

  get checkedRepo(): RepoId | null {
    return this.#checked?.repo ?? null;
  }

  get checked() {
    return this.#checked;
  }

  get all(): readonly HealthWarning[] {
    return this.#all;
  }

  get warnings(): HealthWarning[] {
    const mine = this.#root === null ? {} : (this.ignored[this.#root] ?? {});
    const later = this.#root === null ? undefined : this.#later.get(this.#root)?.ids;
    return visibleWarnings(this.#all, new Set(Object.keys(mine)), later ?? new Set());
  }

  async loadIgnored(): Promise<void> {
    this.ignored = (await readKey<IgnoredWarnings>(KEY)) ?? {};
  }

  /** "Remind me later" lasts until the repository opens again, not until it is left. */
  async check(repo: RepoId, root: string, name: string): Promise<void> {
    this.#root = root;
    if (this.#later.get(root)?.repo !== repo) {
      this.#later = new Map([...this.#later, [root, { repo, ids: new Set<string>() }]]);
    }
    this.#all = [];
    this.#checked = { repo, name };
    await this.recheck();
  }

  /** After a fix: the same repository asked again, with what was put off still put off. */
  async recheck(): Promise<boolean> {
    const checked = this.#checked;
    if (!checked) return false;
    const asked = ++this.#read;
    const current = () => this.#checked === checked && this.#read === asked;
    const findings = await repositoryHealth(checked.repo).catch(err => {
      if (current()) throw err;
      return [];
    });
    if (!current()) return false;
    this.#all = groupFindings(findings, checked.name);
    return true;
  }

  remindLater(id: string): void {
    const root = this.#root;
    const held = root === null ? undefined : this.#later.get(root);
    if (root === null || !held) return;
    this.#later = new Map([...this.#later, [root, { ...held, ids: new Set([...held.ids, id]) }]]);
  }

  async ignore(id: string): Promise<void> {
    const warning = this.#all.find((held) => held.id === id);
    const root = this.#root;
    if (!warning || root === null) return;
    await this.#change(() => ({
      ...this.ignored,
      [root]: { ...(this.ignored[root] ?? {}), [warning.id]: warning.title },
    }));
  }

  unignore(root: string, id: string): Promise<void> {
    return this.#change(() => {
      const inner = { ...(this.ignored[root] ?? {}) };
      delete inner[id];
      const next = { ...this.ignored };
      if (Object.keys(inner).length === 0) delete next[root];
      else next[root] = inner;
      return next;
    });
  }

  #change(update: () => IgnoredWarnings): Promise<void> {
    const apply = async () => {
      const next = update();
      await writeKey(KEY, next);
      this.ignored = next;
    };
    this.#changes = this.#changes.then(apply, apply);
    return this.#changes;
  }

  clear(): void {
    this.#root = null;
    this.#checked = null;
    this.#all = [];
  }
}

export const health = new HealthStore();
