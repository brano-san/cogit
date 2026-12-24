/** What Push To sends: a local branch, a tag, or a detached HEAD (F-710). */
export interface PushSource {
  kind: "branch" | "tag" | "head";
  name: string;
  upstream: string | null;
  /** The remote Push To opens on: the one whose heading in Branches it was asked from. */
  remote?: string;
}

export type PushTarget = { mode: "tracked" } | { mode: "custom"; ref: string };

/** Where "Delete from remote" reaches: a branch's upstream while its remote-tracking ref
    (`refs/remotes/<upstream>`, short names in `tracking`) exists, a tag's primary remote.
    An upstream left in the config after the branch went from the server offers nothing. */
export function remoteCopy(
  source: PushSource,
  remotes: readonly string[],
  primary: string | null,
  tracking: readonly string[],
): { remote: string; name: string } | null {
  if (source.kind === "tag") return primary ? { remote: primary, name: source.name } : null;
  if (!source.upstream || !tracking.includes(source.upstream)) return null;
  const split = splitUpstream(source.upstream, remotes);
  return split ? { remote: split.remote, name: source.upstream } : null;
}

/** `origin/feature/x` split at the longest remote name that prefixes it: remote names may
    contain a slash too. */
export function splitUpstream(
  upstream: string,
  remotes: readonly string[],
): { remote: string; branch: string } | null {
  let owner: string | undefined;
  for (const remote of remotes) {
    if (
      (owner === undefined || remote.length > owner.length) &&
      upstream.startsWith(remote) && upstream[remote.length] === "/"
    ) owner = remote;
  }
  return owner ? { remote: owner, branch: upstream.slice(owner.length + 1) } : null;
}

/** The remote of a remote-tracking branch; one whose remote is no longer configured is cut at
    the first slash. */
export function remoteOf(name: string, remotes: readonly string[]): string {
  const cut = name.indexOf("/");
  return splitUpstream(name, remotes)?.remote ?? (cut < 0 ? name : name.slice(0, cut));
}

/** The local branch `git switch` makes for a remote one: `origin/topic` becomes `topic`. */
export function localNameOf(remoteBranch: string, remotes: readonly string[]): string {
  return splitUpstream(remoteBranch, remotes)?.branch ?? remoteBranch.slice(remoteBranch.indexOf("/") + 1);
}

export function initialRemote(
  source: PushSource,
  remotes: readonly string[],
  primary: string | null,
): string | null {
  if (source.remote !== undefined && remotes.includes(source.remote)) return source.remote;
  const tracked = source.upstream ? splitUpstream(source.upstream, remotes) : null;
  return tracked?.remote ?? primary ?? remotes[0] ?? null;
}

function qualify(ref: string, namespace: string): string {
  const trimmed = ref.trim();
  return trimmed.startsWith("refs/") ? trimmed : `${namespace}${trimmed}`;
}

export function targetRef(
  source: PushSource,
  target: PushTarget,
  remote: string,
  remotes: readonly string[],
): string {
  const namespace = source.kind === "tag" ? "refs/tags/" : "refs/heads/";
  if (target.mode === "custom") return qualify(target.ref, namespace);
  // A detached HEAD tracks nothing: it goes only where it is told.
  if (source.kind === "head") return "";
  if (source.kind === "tag") return `refs/tags/${source.name}`;
  const tracked = source.upstream ? splitUpstream(source.upstream, remotes) : null;
  return tracked?.remote === remote
    ? `refs/heads/${tracked.branch}`
    : `refs/heads/${source.name}`;
}

export function pushRefspec(
  source: PushSource,
  target: PushTarget,
  remote: string,
  remotes: readonly string[],
): string {
  const from =
    source.kind === "head" ? "HEAD" : source.kind === "tag" ? `refs/tags/${source.name}` : `refs/heads/${source.name}`;
  return `${from}:${targetRef(source, target, remote, remotes)}`;
}

/** A branch that tracks nothing yet tracks what it becomes on the remote (R-550). */
export function tracksByDefault(source: PushSource): boolean {
  return source.kind === "branch" && source.upstream === null;
}

/** A branch never pushed, with more than one remote to publish it on: Push opens Push To
    to pick one (R-551). */
export function choosesRemote(source: PushSource, remotes: readonly string[]): boolean {
  return tracksByDefault(source) && remotes.length > 1;
}

/** Push in the menu of a branch or tag: where Push To would send it with no change. */
export function menuPush(
  source: PushSource,
  remotes: readonly string[],
  primary: string | null,
): { remote: string; refspec: string; track: boolean } | null {
  const remote = initialRemote(source, remotes, primary);
  if (remote === null) return null;
  const refspec = pushRefspec(source, { mode: "tracked" }, remote, remotes);
  return { remote, refspec, track: tracksByDefault(source) };
}

/** Push Up To: every commit of HEAD's branch up to `oid`, onto its upstream. */
export function pushUpTo(
  oid: string,
  upstream: string,
  remotes: readonly string[],
): { remote: string; refspec: string } | null {
  const tracked = splitUpstream(upstream, remotes);
  return tracked ? { remote: tracked.remote, refspec: `${oid}:refs/heads/${tracked.branch}` } : null;
}

/** The cheap half of Git's ref-name rules; the server has the last word. */
export function customRefProblem(ref: string): string | null {
  const trimmed = ref.trim();
  if (trimmed === "") return "Enter the name of the ref to push to.";
  if (/[\s~^:?*[\\]|\.\.|@\{|\/\//.test(trimmed)) return "Git will refuse that name.";
  if (/^[-/]|\/$|\.lock$|\.$/.test(trimmed)) return "Git will refuse that name.";
  return null;
}

export function pushTitle(source: PushSource, remote: string): string {
  return `Push '${source.name}' to remote '${remote}'`;
}
