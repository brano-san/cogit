import { confirmation } from "$stores/confirm.svelte";
import { errors } from "$stores/errors.svelte";
import { notices } from "$stores/notices.svelte";
import { folderKind, initRepository } from "./ipc/clone";
import { backendLabels } from "./ipc/repo-rows";
import { sshHost } from "./ssh-repositories";
import { folderPlan } from "./welcome";

/** What to open for a picked folder: a plain one becomes a repository first, once asked.
    Null opens nothing. */
export async function repositoryAt(picked: string, title: string): Promise<string | null> {
  if (sshHost((await backendLabels([picked]))[0])) return picked;
  const kind = await folderKind(picked).catch((err) => {
    errors.report(err, "Could not read the folder");
    return null;
  });
  if (kind === null) return null;
  const plan = folderPlan(kind);
  if (plan === "open") return picked;
  if (plan === "gone") {
    notices.inform(title, `${picked} is not a folder.`);
    return null;
  }
  const go = await confirmation.ask({
    title: "Initialize Repository",
    message: `${picked} is not a Git repository. Run git init there and open it?`,
    confirm: "Initialize",
  });
  if (!go) return null;
  return initRepository(picked).catch((err) => {
    errors.report(err, "Could not initialize the repository");
    return null;
  });
}
