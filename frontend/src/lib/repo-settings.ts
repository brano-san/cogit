import { PATTERN_KEY, TEMPLATE_KEY, patternProblem } from "./commit-prefix";
import { ISSUE_PATTERN_KEY, ISSUE_URL_KEY, issueUrlProblem } from "./issue-links";
import { HOSTING_KEY } from "./pull-request";
import type { RepoSetting, RepoSettingChange } from "./ipc/remote-ops";

/** Repository ▸ Settings (#42): the tabs, the options and where each one is kept. Every
    option lives in the repository's `.git/config`; `cogit.*` keys are Cogit's own there. */

export type SettingTab = "user" | "fetch" | "push" | "merge" | "commit" | "signing" | "encoding" | "network" | "tags";

export const TABS: readonly (readonly [SettingTab, string])[] = [
  ["user", "User"],
  ["fetch", "Fetch and Pull"],
  ["push", "Push"],
  ["merge", "Merge"],
  ["commit", "Commit"],
  ["signing", "Signing"],
  ["encoding", "Encoding"],
  ["network", "Network"],
  ["tags", "Tag-Grouping"],
];

export type Control =
  | { kind: "text"; placeholder?: string }
  /** Text with a Browse… button that picks a file. */
  | { kind: "path"; placeholder?: string; title: string }
  /** `on`/`off` are what a tick writes; git's booleans are read in all their spellings. */
  | { kind: "bool"; on: string; off: string }
  | { kind: "choice"; options: readonly (readonly [string, string])[] };

export interface SettingField {
  key: string;
  tab: SettingTab;
  label: string;
  control: Control;
  /** What applies when no config file sets the key: git's default, or Cogit's. */
  fallback: string;
  hint?: string;
  /** Set when an empty value means something of its own rather than "not set here". */
  empty?: string;
}

const BOOL: Control = { kind: "bool", on: "true", off: "false" };

/** Proxy and TLS (F-942): here per repository, and in Preferences ▸ Network for the user's
    global config. Git reads them for every https:// remote. */
export const NETWORK_FIELDS: readonly SettingField[] = [
  {
    key: "http.proxy",
    tab: "network",
    label: "Proxy",
    control: { kind: "text", placeholder: "http://proxy.example.com:8080" },
    fallback: "",
    hint: "[protocol://][user[:password]@]host[:port]. Empty: no proxy, or the one in http_proxy / https_proxy. Output and the log show the password as ***.",
  },
  {
    key: "http.sslVerify",
    tab: "network",
    label: "Verify the server's TLS certificate",
    control: BOOL,
    fallback: "true",
    hint: "Turn off only for a server you trust whose certificate git cannot check; anyone in between could then read and change what is sent.",
  },
  {
    key: "http.sslCAInfo",
    tab: "network",
    label: "CA certificates file",
    control: { kind: "path", placeholder: "Path of a .pem or .crt file", title: "Select CA Certificates File" },
    fallback: "",
    hint: "Certificates to check the server against, for a company proxy or a self-signed server. Empty: the ones git comes with. With http.sslBackend=schannel git ignores it unless http.schannelUseSSLCAInfo is on.",
  },
  {
    key: "http.sslCert", tab: "network", label: "Client certificate",
    control: { kind: "path", title: "Select Client Certificate" }, fallback: "",
  },
  {
    key: "http.sslKey", tab: "network", label: "Client private key",
    control: { kind: "path", title: "Select Client Key" }, fallback: "",
  },
];

export const FIELDS: readonly SettingField[] = [
  { key: "user.name", tab: "user", label: "Name", control: { kind: "text" }, fallback: "" },
  { key: "user.email", tab: "user", label: "Email", control: { kind: "text" }, fallback: "" },
  {
    key: "pull.rebase",
    tab: "fetch",
    label: "When pulling",
    control: {
      kind: "choice",
      options: [
        ["false", "Merge fetched remote changes"],
        ["true", "Rebase local branch onto fetched changes"],
      ],
    },
    fallback: "false",
    hint: "How git pull joins diverged branches. Cogit's own Pull follows Preferences ▸ Pull instead.",
  },
  {
    key: "fetch.prune",
    tab: "fetch",
    label: "Prune obsolete remote tracked branches",
    control: BOOL,
    fallback: "false",
    hint: "Cogit's Fetch always prunes; Pull and git on the command line follow this.",
  },
  {
    key: "fetch.recurseSubmodules",
    tab: "fetch",
    label: "Always fetch new commits, tags and branches from submodules",
    control: { kind: "bool", on: "true", off: "on-demand" },
    fallback: "on-demand",
    hint: "Unticked, git fetches a submodule only when the parent records a commit it lacks.",
  },
  {
    key: "submodule.recurse",
    tab: "fetch",
    label: "Update registered submodules",
    control: BOOL,
    fallback: "false",
    hint: "Pull and checkout also move initialized submodules to the recorded commit.",
  },
  {
    key: "cogit.initNewSubmodules",
    tab: "fetch",
    label: "Initialize new submodules",
    control: BOOL,
    fallback: "false",
    hint: "After a Pull, Cogit checks out submodules the pull brought in.",
  },
  {
    key: "push.recurseSubmodules",
    tab: "push",
    label: "Submodules on push",
    control: { kind: "choice", options: [["no", "Ignore"], ["check", "Abort if commits are missing"], ["on-demand", "Push submodules first"]] },
    fallback: "no",
  },
  {
    key: "push.default",
    tab: "push",
    label: "Push without a refspec pushes",
    control: {
      kind: "choice",
      options: [
        ["simple", "The current branch to its upstream of the same name (simple)"],
        ["current", "The current branch to a branch of the same name (current)"],
        ["upstream", "The current branch to its upstream (upstream)"],
        ["matching", "All branches with a namesake on the remote (matching)"],
        ["nothing", "Nothing — a refspec is required (nothing)"],
      ],
    },
    fallback: "simple",
  },
  {
    key: "push.autoSetupRemote",
    tab: "push",
    label: "Set the upstream on the first push of a new branch",
    control: BOOL,
    fallback: "false",
  },
  {
    key: "push.followTags",
    tab: "push",
    label: "Push annotated tags that point at pushed commits",
    control: BOOL,
    fallback: "false",
  },
  {
    key: HOSTING_KEY,
    tab: "push",
    label: "Hosting service for pull requests",
    control: {
      kind: "choice",
      options: [
        ["auto", "Detect from the remote URL"],
        ["github", "GitHub or GitHub Enterprise"],
        ["gitlab", "GitLab"],
        ["bitbucket", "Bitbucket Cloud"],
        ["bitbucket-server", "Bitbucket Data Center or Server"],
        ["azure-devops", "Azure DevOps or Azure DevOps Server"],
      ],
    },
    fallback: "auto",
    hint: "Where Create Pull Request opens its form. Detect knows github.com, gitlab.com, bitbucket.org and Azure DevOps, and Bitbucket Data Center by a /scm/ path or SSH port 7999. Pick the service for a self-hosted server its URL does not name.",
  },
  { key: "commit.gpgSign", tab: "signing", label: "Sign commits", control: BOOL, fallback: "false" },
  { key: "tag.gpgSign", tab: "signing", label: "Sign annotated tags", control: BOOL, fallback: "false" },
  {
    key: "gpg.program",
    tab: "signing",
    label: "GPG program",
    control: { kind: "path", title: "Select GPG Program", placeholder: "gpg" },
    fallback: "gpg",
  },
  {
    key: "gpg.format",
    tab: "signing",
    label: "Signature format",
    control: {
      kind: "choice",
      options: [
        ["openpgp", "OpenPGP (gpg)"],
        ["ssh", "SSH key"],
        ["x509", "X.509 (gpgsm)"],
      ],
    },
    fallback: "openpgp",
  },
  {
    key: "user.signingKey",
    tab: "signing",
    label: "Signing key",
    control: { kind: "text", placeholder: "Key ID, or the path of an SSH key" },
    fallback: "",
    hint: "Empty: git picks the key from your name and email.",
  },
  {
    key: "i18n.commitEncoding",
    tab: "encoding",
    label: "Commit messages",
    control: { kind: "text", placeholder: "UTF-8" },
    fallback: "UTF-8",
    hint: "The encoding git records in new commits. Cogit sends messages as UTF-8: change it only for tools that write in another.",
  },
  {
    key: "i18n.logOutputEncoding",
    tab: "encoding",
    label: "Log output",
    control: { kind: "text", placeholder: "UTF-8" },
    fallback: "UTF-8",
    hint: "What git log converts messages to on the command line. Cogit reads commits itself.",
  },
  {
    key: "rerere.enabled",
    tab: "merge",
    label: "Reuse recorded resolutions (rerere)",
    control: BOOL,
    fallback: "false",
    hint: "Git records how each conflict was resolved and resolves the same conflict the same way next time.",
  },
  {
    key: "rerere.autoUpdate",
    tab: "merge",
    label: "Stage what rerere resolved",
    control: BOOL,
    fallback: "false",
    hint: "Off: a file rerere resolved stays conflicted until you look at it and mark it resolved.",
  },
  {
    key: "rebase.updateRefs",
    tab: "merge",
    label: "Move stacked branches along on rebase",
    control: BOOL,
    fallback: "false",
    hint: "A rebase also moves the other local branches that point at the commits it rewrites (--update-refs). The graph's own rebase plans keep their branches where they are.",
  },
  ...NETWORK_FIELDS,
  {
    key: "cogit.textEncoding", tab: "encoding", label: "Fallback text encoding",
    control: { kind: "text", placeholder: "windows-1252" }, fallback: "",
    hint: "For non-UTF text without a declared encoding. Saving requires a lossless conversion.",
  },
  {
    key: "cogit.tagGroupPatterns", tab: "tags", label: "Group patterns",
    control: { kind: "text", placeholder: "^(release|beta)-" }, fallback: "",
    hint: "Separate regular expressions with semicolons. The first capture or the match names the folder. Other tags use the separator.",
  },
  {
    key: "cogit.tagSinglePatterns", tab: "tags", label: "Single patterns",
    control: { kind: "text", placeholder: "^latest$" }, fallback: "",
    hint: "Keep matching tags outside folders. Separate regular expressions with semicolons.",
  },
  {
    key: "cogit.tagGroupSeparator",
    tab: "tags",
    label: "Group separator",
    control: { kind: "text", placeholder: "/" },
    fallback: "/",
    hint: "Tags are grouped into folders at this character in the Branches panel: release/1.0 goes into release/. Set it empty to show tags without folders.",
    empty: "(empty — tags are not grouped)",
  },
  {
    key: PATTERN_KEY,
    tab: "commit",
    label: "Message prefix: branch pattern",
    control: { kind: "text", placeholder: "^(?:feature|bugfix)/([A-Z]+-\\d+)" },
    fallback: "",
    hint: "A regular expression over the current branch name; on a matching branch an empty commit message starts with the prefix. Not set: Preferences ▸ Commands ▸ Commit applies. Set it empty to turn the prefix off here.",
    empty: "(empty — no prefix in this repository)",
  },
  {
    key: TEMPLATE_KEY,
    tab: "commit",
    label: "Message prefix",
    control: { kind: "text", placeholder: "$1: " },
    fallback: "",
    hint: "$1…$9 are the pattern's groups, $& the whole match. Not set: the prefix from Preferences.",
  },
  {
    key: ISSUE_PATTERN_KEY,
    tab: "commit",
    label: "Issue links: pattern",
    control: { kind: "text", placeholder: String.raw`[A-Z]+-\d+  or  #(\d+)` },
    fallback: "",
    hint: "A regular expression over commit messages; its groups are the issue ids, or the whole match when it has none. Not set: bugtraq.logregex from git config or TortoiseGit's .tgitconfig.",
  },
  {
    key: ISSUE_URL_KEY,
    tab: "commit",
    label: "Issue links: URL",
    control: { kind: "text", placeholder: "https://tracker.example.com/browse/%BUGID%" },
    fallback: "",
    hint: "%BUGID% is replaced by the id. Ids become links in the commit details. Not set: bugtraq.url.",
  },
];

/** Where the dialog says the option is kept. */
export function storage(field: SettingField): string {
  return field.key.startsWith("cogit.")
    ? `Cogit's own key ${field.key} in this repository's .git/config; git ignores it`
    : `${field.key} in this repository's .git/config`;
}

/** An unset key in the repository: `null`. */
export type Drafts = ReadonlyMap<string, string | null>;

export function initialDrafts(settings: readonly RepoSetting[]): Drafts {
  return new Map(settings.map((entry) => [entry.key, entry.local]));
}

const TRUE = new Set(["true", "yes", "on", "1", ""]);

/** git's reading: a key with no value at all is `true`. */
export function isOn(value: string, control: Control): boolean {
  if (control.kind !== "bool") return false;
  const lower = value.trim().toLowerCase();
  return lower === control.on || (control.on === "true" && TRUE.has(lower));
}

export function effective(field: SettingField, draft: string | null, inherited: string | null): string {
  return draft ?? inherited ?? field.fallback;
}

/** Empty text means "not set here", so the inherited value applies again — unless the
    field gives empty a meaning of its own. */
export function normalise(field: SettingField, value: string): string | null {
  if ((field.control.kind !== "text" && field.control.kind !== "path") || value.trim() !== "") return value;
  return field.empty === undefined ? null : "";
}

/** The file and scope git reads the value in effect from, `git config --show-origin`. */
export function source(setting: RepoSetting | undefined): string | null {
  if (!setting?.origin) return null;
  const file = setting.origin.replace(/^file:/, "");
  return setting.scope ? `${setting.scope}: ${file}` : file;
}

/** The line under each option: where its value comes from now. */
export function origin(field: SettingField, draft: string | null, inherited: string | null): string {
  if (draft !== null) return "Set in this repository";
  if (inherited !== null) return `Not set here — inherited: ${inherited === "" ? "(empty)" : inherited}`;
  return field.fallback === "" ? "Not set anywhere" : `Not set anywhere — default: ${field.fallback}`;
}

/** Only what differs from what was read; a key made "not set" is removed. */
export function changes(settings: readonly RepoSetting[], drafts: Drafts): RepoSettingChange[] {
  const out: RepoSettingChange[] = [];
  for (const entry of settings) {
    if (!drafts.has(entry.key)) continue;
    const draft = drafts.get(entry.key) ?? null;
    if (draft !== entry.local) out.push({ key: entry.key, value: draft });
  }
  return out;
}

/** What the dialog says under a field whose draft it cannot save; null when it can. */
export function fieldProblem(key: string, value: string | null): string | null {
  if (key === "cogit.tagGroupSeparator") return separatorProblem(value);
  if (key === PATTERN_KEY || key === ISSUE_PATTERN_KEY) return value === null ? null : patternProblem(value);
  if (key === ISSUE_URL_KEY) return issueUrlProblem(value);
  return null;
}

/** The separator must be one or more characters that can sit inside a tag name. */
export function separatorProblem(value: string | null): string | null {
  if (value === null) return null;
  if (/\s/.test(value)) return "A separator cannot contain spaces";
  if (/[~^:?*[\\]/.test(value)) return "Git does not allow this character in tag names";
  return null;
}

export const GIT_FIELDS = FIELDS.filter(({ tab, key }) =>
  tab === "user" || tab === "fetch" || tab === "signing" || key === "push.recurseSubmodules",
);
