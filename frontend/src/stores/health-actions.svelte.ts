import {
  BLOCKED_BY_COMMIT_GRAPH_LOCK, FETCH_MODULES, GC_CHECKS, GC_LOST, GC_PRUNE, MAINTENANCE, PRUNE_WORKTREES,
  RUN_GC, TRUST_DIRECTORY, pruneQuestion, gcOptions, gcWarning, maintenanceBlocker, moduleFetchCommand, placeOf, type HealthAction,
} from "$lib/health";
import {
  fetchRemote, listRemotes, openSubmodule, pruneWorktrees, repoRefs, runMaintenance, trustDirectory, type RepoId,
} from "$lib/ipc";
import { headRemote } from "$lib/toolbar-prefs";
import { confirmation } from "./confirm.svelte";
import { health } from "./health.svelte";
import { signedIn } from "./sign-in.svelte";

interface Host {
  current(): { repo: RepoId; name: string } | null;
  refresh(owner: RepoId, affected: RepoId[], action: string): Promise<void>;
  report(error: unknown, title: string): void;
  inform(title: string, body: string): void;
  success(message: string): void;
}

export class HealthActions {
  progress = $state<string | null>(null);

  constructor(private readonly host: Host) {}

  async run(request: HealthAction) {
    if (this.progress !== null || request.unavailable) return;
    const listed = request.targets.length > 0;
    const owner = listed ? health.checked : request.id === RUN_GC ? this.host.current() : null;
    const warning = health.all.find(w => w.action === request);
    if (!owner || (listed && !warning)) {
      this.host.inform("Repository changed", "Review the current warnings and try again.");
      return;
    }
    const paths = listed ? request.targets : [""];
    const blocker = owner.repo === health.checkedRepo
      ? maintenanceBlocker(request.id, health.all, paths) : null;
    const { id, label } = blocker ?? request;
    const targets = blocker?.targets ?? paths;
    const items = targets.map(path => placeOf(owner.name, path));
    const title = label.replace("…", "");
    const maintenance = MAINTENANCE[id];
    const gc = maintenance?.task === "gc";
    this.progress = title;
    try {
      let options = gcOptions(null, []);
      if (maintenance) {
        const asked = await confirmation.askWithChecks({
          title, items, confirm: "Run",
          message: blocker ? `${BLOCKED_BY_COMMIT_GRAPH_LOCK} ${maintenance.question}` : maintenance.question,
          checks: gc ? GC_CHECKS : undefined,
          choice: gc
            ? { label: "Prune unreachable objects older than", value: "twoWeeks", options: GC_PRUNE, disabledBy: GC_LOST }
            : undefined,
        });
        if (!asked.yes) return;
        options = gcOptions(asked.choice, asked.checks);
        const warning = gc ? gcWarning(options) : null;
        if (warning && !(await confirmation.ask({ title, items, message: warning, confirm: "Run", warning: true }))) return;
        if (listed ? health.checked !== owner : this.host.current()?.repo !== owner.repo) return;
      } else if (id === PRUNE_WORKTREES) {
        const asked = await confirmation.ask({
          title, confirm: "Prune", message: pruneQuestion(targets.length),
          items: [...new Set(warning?.places.map(p => p.detail ? `${p.label} — ${p.detail}` : p.label))],
        });
        if (!asked || health.checked !== owner) return;
      }

      const failed: string[] = [];
      const affected: RepoId[] = [];
      for (const [index, path] of targets.entries()) {
        const name = items[index]!;
        const status = `${title} · ${index + 1} of ${targets.length} · ${name}`;
        this.progress = status;
        let active = true;
        const progress = (line: string) => {
          if (active) this.progress = `${status} · ${line}`;
        };
        try {
          const repo = path === "" ? owner.repo : (await openSubmodule(owner.repo, path)).repo;
          affected.push(repo);
          if (maintenance) await runMaintenance(repo, maintenance.task, options, progress);
          else if (id === TRUST_DIRECTORY) await trustDirectory(repo);
          else if (id === PRUNE_WORKTREES) await pruneWorktrees(repo);
          else if (id === FETCH_MODULES && path) {
            const [refs, remotes] = await Promise.all([repoRefs(repo), listRemotes(repo)]);
            const remote = headRemote(refs, remotes);
            if (!remote) throw new Error("This submodule has no remote.");
            progress(moduleFetchCommand(remote));
            await signedIn(credential => fetchRemote(repo, remote, progress, credential));
          } else throw new Error("This action requires a submodule.");
        } catch (err) {
          failed.push(name);
          this.host.report(err, `${title} failed for ${name}`);
        } finally {
          active = false;
        }
      }

      this.progress = "Checking repository…";
      const refresh = this.host.refresh(owner.repo, affected, id);
      const verify = listed || owner.repo === health.checkedRepo;
      const [scan, panels] = await Promise.allSettled([
        verify && owner.repo === health.checkedRepo ? health.recheck() : !verify, refresh,
      ]);
      if (panels.status === "rejected") this.host.report(panels.reason, "Could not refresh the panels");
      if (scan.status === "rejected") this.host.report(scan.reason, "Could not recheck repository health");
      if (failed.length) {
        this.host.inform(`${title} · ${targets.length - failed.length} of ${targets.length} completed`,
          `Failed or canceled:\n${failed.join("\n")}`);
      } else if (scan.status === "fulfilled" && scan.value) {
        const remaining = health.all.find(w => w.action?.id === id)?.action?.targets ?? [];
        const unresolved = verify ? targets.filter(path => remaining.includes(path)) : [];
        if (unresolved.length && (id === TRUST_DIRECTORY || id === FETCH_MODULES || id === PRUNE_WORKTREES)) {
          this.host.inform(`${title} · warning still present`, unresolved.map(path => placeOf(owner.name, path)).join("\n"));
        } else {
          this.host.success(maintenance?.done ?? (id === TRUST_DIRECTORY
            ? targets.length === 1 ? "Folder trusted" : `${targets.length} folders trusted`
            : id === PRUNE_WORKTREES ? "Missing worktrees pruned"
            : "Submodule fetch finished"));
        }
      }
    } catch (err) {
      this.host.report(err, `${title} failed`);
    } finally {
      this.progress = null;
    }
  }
}
