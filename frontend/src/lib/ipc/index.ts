import { decodeBase64Window } from "$lib/graph-wire";
import { Channel } from "@tauri-apps/api/core";

import { commands as untimed, events } from "./bindings";
import { timedCommands } from "$lib/ipc-timing";
import { trace } from "$lib/trace";
import type { WorktreeBranch } from "./bindings";
import { counted } from "$lib/listener-count";
import { sshHost } from "$lib/ssh-repositories";
import { OS } from "$lib/platform";
import { secondaryReleased } from "$lib/secondary-button";
import { withMenuKeys } from "$lib/context-menu";
import { GIT_NOT_FOUND_HINT } from "$lib/git-missing";
import type {
  SplitPart,
  SignIn,
  AiChunk,
  AiConfig,
  AiKeyInput,
  AiMessageRequest,
  NewHostingAccount,
  CiTarget,
  HostKeyAsk,
  Author,
  ErrorAction,
  ErrorEntry,
  AvatarReady,
  CheckoutTarget,
  CommitQuery,
  CommitRequest,
  ConfigScope,
  ConflictSide,
  ConflictStages,
  ContextItem,
  DiffOptions,
  DiffSpec,
  FlowConfig,
  FlowKind,
  GitError,
  MaintenanceTask,
  GcOptions,
  GraphPaintRequest,
  GraphProgress,
  MergeOptions,
  MergeResolved,
  MergeToolFinished,
  ModuleProblem,
  OctopusOptions,
  CommandNotice,
  TaskbarSignals,
  RevealCommit,
  RepoWritten,
  NotificationClicked,
  OperationChanged,
  PatchRequest,
  RebaseOptions,
  RendererMemory,
  RepoChanged,
  WatchLimited,
  BackendChanged,
  RepoId,
  ScanHit,
  ScanChunk,
  SearchChunk,
  SearchScope,
  WorktreeScanChunk,
  WorktreeView,
  StashOptions,
  TagRequest,
  TodoEntry,
  SpellLanguage,
  IgnoreDraft,
} from "./bindings";

const commands = timedCommands(untimed, (line) => trace("ipc", line, "warn"));

export type {
  AiChunk,
  AiConfig,
  AiKeyState,
  AiMessage,
  AiMessageRequest,
  AiProvider,
  CiBatch,
  CiCheck,
  CiState,
  CiStatus,
  CiTarget,
  HostingAccount,
  HostingAccounts,
  HostingMatch,
  HostingProvider,
  NewHostingAccount,
  SpellLanguage,
  IgnoreDraft,
  IgnoreFile,
  IgnoreHit,
  IgnorePreview,
  IgnoreScope,
  AuthRequired,
  CredentialStore,
  StoreState,
  SshKeys,
  CredentialTrouble,
  KnownCredential,
  SignIn,
  ErrorAction,
  PullOutcome,
  Pushed,
  ErrorEntry,
  ErrorKind,
  ErrorOffer,
  Flash,
  Progress,
  TaskbarSignals,
  RefDeletion,
  RefDeletionKind,
  RefDeletionReport,
  Algorithm,
  OtherRef,
  ReflogEntry,
  AppInfo,
  AutostashOutcome,
  DisplayInfo,
  OsInfo,
  ConfigFile,
  ConfigScope,
  GlobalSetting,
  HealthFinding,
  HealthIssue,
  IgnoreRule,
  LfsLock,
  MaintenanceTask,
  GcOptions,
  GcPrune,
  RerereStatus,
  SignatureCheck,
  SignatureStatus,
  Trailer,
  ModuleProblem,
  Operation,
  OperationKind,
  SkippedRef,
  OperationPhase,
  BlameLine,
  Branch,
  BranchMerge,
  MergeKind,
  BranchKind,
  Bypass,
  ChangeKind,
  CheckoutTarget,
  CommitDetails,
  CommitQuery,
  CommitRequest,
  CommandNotice,
  CommandRow,
  CommitRow,
  ConflictSide,
  ConflictStages,
  EntryKind,
  Author,
  AvatarReady,
  AvatarRow,
  ContextItem,
  DiffOptions,
  DiffRow,
  DiffSpec,
  EolInfo,
  BinaryCause,
  BlobSide,
  FileContent,
  SystemFont,
  FileDiff,
  FileEntry,
  FileStatus,
  FlowBranch,
  FlowConfig,
  FlowKind,
  FlowStatus,
  Found,
  FoundKind,
  GitCommandError,
  GitError,
  GitOutput,
  GraphOverlay,
  GraphPaintRequest,
  GraphView,
  GraphProgress,
  GraphRow,
  Head,
  Hook,
  HookOverview,
  HookRun,
  HookSource,
  HookState,
  Hunk,
  SplitBlock,
  SplitFile,
  SplitPart,
  SplitPreview,
  Segment,
  Span,
  LineEnding,
  LineVersion,
  MergeOptions,
  MergeResolved,
  MergeToolFinished,
  MergeToolOutcome,
  OctopusOptions,
  OpenModule,
  ConflictContext,
  ConflictOperation,
  SolverData,
  SideName,
  SolverKind,
  SolverRegion,
  OperationChanged,
  Origin,
  RevealCommit,
  RepoWritten,
  NotificationClicked,
  LaunchRequest,
  LaunchPath,
  LaunchShow,
  Overlap,
  OverlapRow,
  PresetStatus,
  PatchRequest,
  RebaseOptions,
  RebaseProgress,
  Region,
  KeyBinding,
  RebaseStep,
  RefDate,
  ScanHit,
  ScanChunk,
  ContentMatch,
  SearchChunk,
  SearchScope,
  StashContents,
  WorktreeEntry,
  WorktreeBranch,
  WorktreeScanChunk,
  WorktreeSubmodules,
  UnpushedInSubmodule,
  RevisionCheck,
  RepoChanged,
  WatchLimited,
  BackendChanged,
  HostKeyAsk,
  HostKeyQuestion,
  RepoId,
  RepoOverview,
  RepoState,
  RepoStatus,
  WorkingState,
  RepoSummary,
  SafetyEntry,
  Signature,
  StashEntry,
  StashOptions,
  Submodule,
  SubmoduleState,
  Tag,
  TagRequest,
  TodoAction,
  TodoEntry,
  ToolContext,
  ToolRequest,
  ToolRun,
  TreeChanged,
  Whitespace,
  WorktreeFiles,
} from "./bindings";

/** Carries the raw `GitError` untouched so the dialog can show Git's own output (INV-05). */
export class CogitError extends Error {
  readonly detail: GitError;

  constructor(detail: GitError) {
    super(describeError(detail));
    this.name = "CogitError";
    this.detail = detail;
  }

}

/** What a store keeps as its `error`: a failure from the backend as it came, anything
    else wrapped as internal. */
export function toCogitError(err: unknown): CogitError {
  return err instanceof CogitError ? err : new CogitError({ kind: "internal", data: String(err) });
}

function describeError(error: GitError): string {
  switch (error.kind) {
    case "command":
      return `${error.data.command} failed with exit code ${error.data.exitCode ?? "unknown"}`;
    case "repoNotFound":
      return `Not a Git repository: ${error.data}`;
    case "repoMissing":
      return `The repository folder is no longer on disk: ${error.data}`;
    // A refusal says what is wrong in its own words; most are not about the repository.
    case "invalidState":
      return error.data;
    case "io":
      return `I/O error: ${error.data}`;
    case "gitNotFound":
      return `${error.data}
${GIT_NOT_FOUND_HINT}`;
    case "internal":
      return `Internal error: ${error.data}`;
    case "moduleUnavailable":
      return describeModuleProblem(error.data);
    case "configInvalid":
      return error.data.line === null
        ? `Git refused the config: ${error.data.message}`
        : `Git refused the config at line ${error.data.line}: ${error.data.message}`;
    case "cancelled":
      return `Canceled: ${error.data}`;
    case "unavailable":
      return error.data;
  }
}

/** The backend's wording, in the one place the frontend writes it (R-149). */
export function describeModuleProblem(problem: ModuleProblem): string {
  switch (problem.reason) {
    case "missing":
      return `Directory does not exist: ${problem.path}`;
    case "notInitialised":
      return `Submodule is not initialized: ${problem.path}`;
    case "danglingGitFile":
      return problem.foreign
        ? `The .git file of ${problem.path} points to ${problem.target}, which does not exist on this system — the path was written by another operating system.`
        : `The .git file of ${problem.path} points to ${problem.target}, which does not exist.`;
    case "notARepository":
      return `Not a Git repository: ${problem.path}: ${problem.detail}`;
  }
}

export async function findGitCandidates() {
  return unwrap(await commands.findGitCandidates());
}

export async function useGit(path: string) {
  unwrap(await commands.useGit(path));
}

export async function probeGit(path: string) {
  return unwrap(await commands.probeGit(path));
}

export async function getAppInfo() {
  return unwrap(await commands.appInfo());
}

/** `frontend` is the list the Vite build shipped; null under the dev server. */
export async function openThirdPartyLicences(frontend: string | null) {
  unwrap(await commands.openThirdPartyLicences(frontend));
}

export async function openRepository(path: string, onSsh?: () => void) {
  const [label] = await commands.backendLabels([path]);
  const read = async (credential: SignIn | null) => {
    const key = credential?.keyPath ? {
      host: credential.host, keyPath: credential.keyPath, passphrase: credential.secret, remember: credential.remember,
    } : null;
    return unwrap(await commands.openRepository(path, key));
  };
  if (sshHost(label) === null) return read(null);
  onSsh?.();
  const { signedIn } = await import("$stores/sign-in.svelte");
  return signedIn(read);
}

/** The repository on screen read again by id: listed or not, it stays as it was (R-543). */
export async function rereadRepository(repo: RepoId, background = false) {
  return unwrap(await commands.rereadRepository(repo, background));
}

export const EMPTY_QUERY: CommitQuery = {
  author: null,
  message: null,
  oidPrefix: null,
  since: null,
  until: null,
  path: null,
  visibleRefs: null,
};

/** The walk reports how far it got; the rows stay in Rust until `graphWindow` (R-193). */
export async function loadGraph(
  repo: RepoId,
  onProgress: (progress: GraphProgress) => void,
  query: CommitQuery = EMPTY_QUERY,
) {
  const channel = new Channel<GraphProgress>();
  channel.onmessage = onProgress;
  return unwrap(await commands.loadCommits(repo, query, channel));
}

/** `null` once a newer walk replaced `generation`. Rows are decoded when drawn (R-194). */
export async function graphWindow(repo: RepoId, generation: number, start: number, count: number) {
  return decodeBase64Window(unwrap(await commands.graphWindow(repo, generation, start, count)));
}

/** The Working Tree row of a merge in progress, laid out with the commits (07 §4). */
export async function graphWorkingTree(repo: RepoId, generation: number): Promise<import("./bindings").GraphRow | null> {
  return unwrap(await commands.graphWorkingTree(repo, generation));
}

export async function graphRows(repo: RepoId, generation: number, oids: string[]) {
  return unwrap(await commands.graphRows(repo, generation, oids));
}

export async function graphRowOf(repo: RepoId, generation: number, oid: string) {
  return unwrap(await commands.graphRowOf(repo, generation, oid));
}

/** Paint for a window of the rows: `null` once a newer walk replaced `generation`. */
export async function graphOverlay(
  repo: RepoId,
  generation: number,
  start: number,
  count: number,
  request: GraphPaintRequest,
) {
  return unwrap(await commands.graphOverlay(repo, generation, start, count, request));
}

/** Hits stream in as the walk finds them; the promise resolves with the total. `onStarted`
    gets the id `cancelOperation` stops the walk by, before the first hit. */
export async function scanForRepositories(
  path: string | null,
  maxDepth: number,
  onFound: (hit: ScanHit) => void,
  onStarted: (id: number) => void = () => {},
) {
  const channel = new Channel<ScanChunk>();
  channel.onmessage = (chunk) => {
    if (chunk.kind === "started") onStarted(chunk.id);
    else onFound(chunk.hit);
  };
  return unwrap(await commands.scanForRepositories(path, maxDepth, channel));
}

/** Matches stream in; the first chunk carries the id `cancelOperation` takes. */
export async function searchFileContents(
  repo: RepoId,
  query: string,
  isRegex: boolean,
  scope: SearchScope,
  onChunk: (chunk: SearchChunk) => void,
) {
  const channel = new Channel<SearchChunk>();
  channel.onmessage = onChunk;
  return unwrap(await commands.searchFileContents(repo, query, isRegex, scope, channel));
}

/** Stops the fetch, pull or push running as queue operation `operation` (an
    `OperationChanged` of kind fetch, pull or push in phase running): git is stopped, the
    call rejects with a `cancelled` error, the lane goes on. `false` — nothing to stop. */
export async function cancelNetwork(operation: number) {
  return unwrap(await commands.cancelNetwork(operation));
}

export async function answerHostKey(id: number, accept: boolean) {
  await commands.answerHostKey(id, accept);
}

export async function hostKeyQuestions() {
  return await commands.hostKeyQuestions();
}

export async function onHostKeyAsked(handler: (ask: HostKeyAsk) => void) {
  return await counted(events.hostKeyAsked.listen((event) => handler(event.payload)));
}

export async function onHostKeyWithdrawn(handler: (id: number) => void) {
  return await counted(events.hostKeyWithdrawn.listen((event) => handler(event.payload.id)));
}

/** `false` when the operation had already finished. */
export async function cancelOperation(id: number) {
  return commands.cancelOperation(id);
}

export async function aiKeyState(config: AiConfig) {
  return unwrap(await commands.aiKeyState(config));
}

export async function setAiKey(input: AiKeyInput) {
  return unwrap(await commands.setAiKey(input));
}

export async function removeAiKey(config: AiConfig) {
  return unwrap(await commands.removeAiKey(config));
}

export async function testAiProvider(config: AiConfig) {
  return unwrap(await commands.testAiProvider(config));
}

export async function generateCommitMessage(repo: RepoId, request: AiMessageRequest, receive: (chunk: AiChunk) => void) {
  const channel = new Channel<AiChunk>(receive);
  return unwrap(await commands.generateCommitMessage(repo, request, channel));
}

export async function commitTreeFiles(repo: RepoId, rev: string) {
  return unwrap(await commands.commitTreeFiles(repo, rev));
}

/** Files in a commit's tree, or in the index for `null`. */
export async function fileCount(repo: RepoId, rev: string | null) {
  return unwrap(await commands.fileCount(repo, rev));
}

const detailReads = new Map<string, Promise<import("./bindings").CommitDetails>>();

export async function commitMessages(repo: RepoId, oids: string[]) {
  return unwrap(await commands.commitMessages(repo, oids));
}

export async function commitDetails(repo: RepoId, rev: string) {
  if (!/^[0-9a-f]{40}$/.test(rev)) return unwrap(await commands.commitDetails(repo, rev));
  const key = `${repo}:${rev}`;
  const shared = detailReads.get(key);
  if (shared) return shared;
  const request = commands.commitDetails(repo, rev).then(unwrap);
  if (!detailReads.size) queueMicrotask(() => detailReads.clear());
  detailReads.set(key, request);
  return request;
}

export async function commitFiles(repo: RepoId, rev: string) {
  return unwrap(await commands.commitFiles(repo, rev));
}

export const DEFAULT_DIFF_OPTIONS: DiffOptions = {
  algorithm: "histogram",
  contextLines: 3,
  ignoreWhitespace: "none",
  wordDiff: true,
  detectMoves: true,
};

/** The desktop's UI font and the `families` installed (Linux). */
export async function fontFamilies() {
  return unwrap(await commands.fontFamilies());
}

export async function systemFont(families: string[]) {
  return unwrap(await commands.systemFont(families));
}

/** An unchanged or ignored file, whole; `limit` raises the text limit (Show anyway). */
export async function fileContent(repo: RepoId, spec: DiffSpec, path: string, limit: number | null) {
  return unwrap(await commands.fileContent(repo, spec, path, limit));
}

export async function diffPreview(repo: RepoId, spec: DiffSpec, path: string, options: DiffOptions) {
  return unwrap(await commands.diffPreview(repo, spec, path, options));
}

export async function diffFile(
  repo: RepoId,
  spec: DiffSpec,
  path: string,
  options: DiffOptions = DEFAULT_DIFF_OPTIONS,
) {
  return unwrap(await commands.diffFile(repo, spec, path, options));
}

export async function fetchTarget(repo: RepoId) {
  return unwrap(await commands.fetchTarget(repo));
}

export async function repoRefs(repo: RepoId) {
  return unwrap(await commands.repoRefs(repo));
}

export async function workingState(repo: RepoId) {
  return unwrap(await commands.workingState(repo));
}

export async function worktreeFiles(repo: RepoId, view: WorktreeView) {
  return unwrap(await commands.worktreeFiles(repo, view));
}

export async function stageSnapshot(repo: RepoId, paths: string[]) {
  return unwrap(await commands.stageSnapshot(repo, paths));
}

export async function stagePaths(repo: RepoId, paths: string[]) {
  return unwrap(await commands.stagePaths(repo, paths));
}

export async function stageAll(repo: RepoId, files: number) {
  return unwrap(await commands.stageAll(repo, files));
}

export async function unstagePaths(repo: RepoId, paths: string[]) {
  return unwrap(await commands.unstagePaths(repo, paths));
}

export async function addToGitignore(repo: RepoId, paths: string[]) {
  return unwrap(await commands.addToGitignore(repo, paths));
}

export async function discardPaths(repo: RepoId, paths: string[]) {
  return unwrap(await commands.discardPaths(repo, paths));
}

export async function createCommit(repo: RepoId, request: CommitRequest) {
  return unwrap(await commands.commit(repo, request));
}

export async function checkout(repo: RepoId, target: CheckoutTarget) {
  return unwrap(await commands.checkout(repo, target));
}

/** Stash, check out, apply the stash, as one operation of the lane (R-521, R-563). */
export async function switchWithAutostash(
  repo: RepoId,
  target: CheckoutTarget,
  message: string,
  dropAfterClean: boolean,
) {
  return unwrap(await commands.switchWithAutostash(repo, target, message, dropAfterClean));
}

export async function createBranch(
  repo: RepoId,
  name: string,
  start: string | null,
  switchTo: boolean,
) {
  return unwrap(await commands.createBranch(repo, name, start, switchTo));
}

export async function deleteBranch(repo: RepoId, name: string, force: boolean) {
  return unwrap(await commands.deleteBranch(repo, name, force));
}

export async function renameBranch(repo: RepoId, from: string, to: string, force: boolean) {
  return unwrap(await commands.renameBranch(repo, from, to, force));
}

export async function branchReflog(repo: RepoId, branch: string) {
  return unwrap(await commands.branchReflog(repo, branch));
}

export async function restoreBranch(repo: RepoId, branch: string, oid: string) {
  return unwrap(await commands.restoreBranch(repo, branch, oid));
}

/** `null` stops tracking: `git branch --unset-upstream`. */
export async function moveBranch(repo: RepoId, branch: string, oid: string) {
  return unwrap(await commands.moveBranch(repo, branch, oid));
}

export async function setUpstream(repo: RepoId, branch: string, upstream: string | null) {
  return unwrap(await commands.setUpstream(repo, branch, upstream));
}

export async function deleteRemoteBranch(repo: RepoId, remote: string, branch: string, credential: SignIn | null = null) {
  return unwrap(await commands.deleteRemoteBranch(repo, remote, branch, credential));
}

/** Fires when the watcher sees the repository change on disk; returns an unlisten fn. */
export async function onRepoChanged(handler: (change: RepoChanged) => void) {
  return await counted(events.repoChanged.listen((event) => handler(event.payload)));
}

/** The working tree is not watched (the OS refused it): the reason, raw. */
export async function onWatchLimited(handler: (event: WatchLimited) => void) {
  return await counted(events.watchLimited.listen((event) => handler(event.payload)));
}

/** An agent holding repositories is starting, started, failed to start or was lost. */
export async function onBackendChanged(handler: (event: BackendChanged) => void) {
  return await counted(events.backendChanged.listen((event) => handler(event.payload)));
}

export async function commandLog() {
  return await commands.commandLog();
}

export async function commandLogText(ids: number[]) {
  return await commands.commandLogText(ids);
}

/** The Errors window: opened, or shown when it already is. */
export async function openErrorsWindow() {
  return unwrap(await commands.openErrorsWindow());
}

export async function focusMainWindow() {
  return unwrap(await commands.focusMainWindow());
}

/** A system notification; a click focuses the main window and fires `notificationClicked`. */
export async function showNotification(title: string, body: string, repo: RepoId | null, failed: boolean) {
  return unwrap(await commands.showNotification(title, body, repo, failed));
}

/** A page that is not the main one reports a failed command; the main window queues it. */
export async function reportErrorEntry(entry: ErrorEntry) {
  await events.errorReported.emit(entry);
}

export async function onErrorReported(handler: (entry: ErrorEntry) => void) {
  return await counted(events.errorReported.listen((event) => handler(event.payload)));
}

/** The whole queue, main window to the Errors window. */
export async function publishErrorQueue(entries: ErrorEntry[]) {
  await events.errorQueue.emit(entries);
}

export async function onErrorQueue(handler: (entries: ErrorEntry[]) => void) {
  return await counted(events.errorQueue.listen((event) => handler(event.payload)));
}

export async function sendErrorsAction(action: ErrorAction, id: number | null = null) {
  await events.errorsAction.emit({ action, id });
}

export async function onErrorsAction(handler: (action: ErrorAction, id: number | null) => void) {
  return await counted(events.errorsAction.listen((event) => handler(event.payload.action, event.payload.id)));
}

/** One record in full. A notice carries its summary; this is where the output lives. */
export async function commandOutcome(id: number) {
  return await commands.commandOutcome(id);
}

/** Fires once per git command, whatever it did; the payload says how it went, not what
 *  it printed. */
export async function onCommandRecorded(handler: (event: CommandNotice) => void) {
  return await counted(events.commandRecorded.listen((event) => handler(event.payload)));
}

export async function safetyLog() {
  return await commands.safetyLog();
}


export async function listWorktrees(repo: RepoId) {
  return unwrap(await commands.worktrees(repo));
}

export async function worktreeHolding(repo: RepoId, branch: string) {
  return unwrap(await commands.worktreeHolding(repo, branch));
}

export async function addWorktree(repo: RepoId, path: string, branch: WorktreeBranch) {
  return unwrap(await commands.addWorktree(repo, path, branch));
}

export async function checkRevision(repo: RepoId, rev: string) {
  return unwrap(await commands.checkRevision(repo, rev));
}

export async function checkBranchName(repo: RepoId, name: string) {
  return unwrap(await commands.checkBranchName(repo, name));
}

export async function removeWorktree(repo: RepoId, path: string, force: boolean) {
  return unwrap(await commands.removeWorktree(repo, path, force));
}

export async function pruneWorktrees(repo: RepoId) {
  return unwrap(await commands.pruneWorktrees(repo));
}

export async function openWorktree(owner: RepoId, path: string) {
  return unwrap(await commands.openWorktree(owner, path));
}

/** The three stages answer on the channel as they finish; the first chunk carries the id
    `cancelOperation` stops the scan by. */
export async function scanWorktreeRemoval(
  repo: RepoId,
  path: string,
  onChunk: (chunk: WorktreeScanChunk) => void,
) {
  const channel = new Channel<WorktreeScanChunk>();
  channel.onmessage = onChunk;
  return unwrap(await commands.scanWorktreeRemoval(repo, path, channel));
}

export async function pruneWorktree(repo: RepoId, path: string) {
  return unwrap(await commands.pruneWorktree(repo, path));
}

export async function repairWorktree(repo: RepoId, path: string) {
  return unwrap(await commands.repairWorktree(repo, path));
}

export async function lockWorktree(repo: RepoId, path: string, reason: string | null) {
  return unwrap(await commands.lockWorktree(repo, path, reason));
}

export async function unlockWorktree(repo: RepoId, path: string) {
  return unwrap(await commands.unlockWorktree(repo, path));
}

export async function moveWorktree(repo: RepoId, path: string, to: string) {
  return unwrap(await commands.moveWorktree(repo, path, to));
}

export async function terminalChoices() {
  return await commands.terminalChoices();
}

export async function installCommandLineTool() {
  unwrap(await commands.installCommandLineTool());
}

export async function openInTerminal(path: string, terminal: string) {
  return unwrap(await commands.openInTerminal(path, terminal));
}

export async function stashSelection(repo: RepoId, paths: string[], message: string) {
  return unwrap(await commands.stashSelection(repo, paths, message));
}

export async function stashContents(repo: RepoId, index: number) {
  return unwrap(await commands.stashContents(repo, index));
}

export async function undoEntry(repo: RepoId, id: number) {
  return unwrap(await commands.undoEntry(repo, id));
}

export async function findObject(repo: RepoId, query: string, limit = 25) {
  return unwrap(await commands.findObject(repo, query, limit));
}

export async function conflictedPaths(repo: RepoId) {
  return unwrap(await commands.conflictedPaths(repo));
}

export async function conflictText(repo: RepoId, path: string) {
  return unwrap(await commands.conflictText(repo, path));
}

/** `stages` are those the sides on screen were read from; a conflict redone since is refused. */
export async function resolveConflict(
  repo: RepoId,
  path: string,
  side: ConflictSide,
  stages: ConflictStages | null = null,
) {
  return unwrap(await commands.resolveConflict(repo, path, side, stages));
}

export async function resolveConflictText(
  repo: RepoId,
  path: string,
  text: string,
  stages: ConflictStages | null = null,
) {
  return unwrap(await commands.resolveConflictText(repo, path, text, stages));
}

/** Edit: the file in a window of its own, or the window already editing it (F-722). */
export async function openEditorWindow(repo: RepoId, path: string) {
  return unwrap(await commands.openEditorWindow(repo, path));
}

/** The solver's Save: the working file only; the conflict stays until Mark Resolved. */
export async function saveConflictText(repo: RepoId, path: string, text: string, stages: ConflictStages | null = null) {
  return unwrap(await commands.saveConflictText(repo, path, text, stages));
}

export async function imageSides(repo: RepoId, spec: DiffSpec, path: string) {
  return unwrap(await commands.imageSides(repo, spec, path));
}

export async function blameFile(repo: RepoId, path: string, rev: string) {
  return unwrap(await commands.blame(repo, path, rev));
}

/** `rev` may be any revision; the window is titled with the commit it resolves to. */
export async function openBlameWindow(repo: RepoId, path: string, rev: string) {
  return unwrap(await commands.openBlameWindow(repo, path, rev));
}

export async function fileRevisions(repo: RepoId, path: string, rev: string) {
  return unwrap(await commands.fileRevisions(repo, path, rev));
}

export async function lineHistory(repo: RepoId, path: string, rev: string, line: number) {
  return unwrap(await commands.lineHistory(repo, path, rev, line));
}

export async function stageSelection(repo: RepoId, request: PatchRequest, reverse: boolean) {
  return unwrap(await commands.stageSelection(repo, request, reverse));
}

/** The submodules directly under `parent`; `""` is the repository itself. Read one node
 *  at a time: a tree nine deep must not cost nine reads before anyone expands anything. */
export async function listSubmodules(repo: RepoId, parent = "") {
  return unwrap(await commands.listSubmodules(repo, parent));
}

/** Opens a submodule from its node: the panels follow it, the list does not grow. */
export async function readGitConfig(repo: RepoId | null, scope: ConfigScope) {
  return unwrap(await commands.readGitConfig(repo === null ? null : repo.valueOf(), scope));
}

export async function writeGitConfig(
  repo: RepoId | null,
  scope: ConfigScope,
  text: string,
  crlf: boolean,
) {
  return unwrap(
    await commands.writeGitConfig(repo === null ? null : repo.valueOf(), scope, text, crlf),
  );
}

/** Preferences ▸ Network (F-942): proxy and TLS keys of the user's global Git config. */
export async function globalNetworkSettings() {
  return unwrap(await commands.globalNetworkSettings());
}

/** `null` or empty removes the key from the global config. */
export async function setGlobalNetworkSetting(key: string, value: string | null) {
  return unwrap(await commands.setGlobalNetworkSetting(key, value));
}

/** The repository and every submodule below it; read-only apart from a probe file. */
export async function trustDirectory(repo: RepoId) {
  return unwrap(await commands.trustDirectory(repo));
}

export async function repositoryHealth(repo: RepoId) {
  return unwrap(await commands.repositoryHealth(repo));
}

export async function exitOperations(active: boolean, update: boolean) {
  return unwrap(await commands.exitOperations(active, update));
}

export async function listOperations() {
  return unwrap(await commands.listOperations());
}

/** `key` is the node path from `owner`, the repository whose tree it is (R-149). */
export async function openSubmodule(owner: RepoId, key: string) {
  return unwrap(await commands.openSubmodule(owner, key));
}

export async function updateSubmodule(repo: RepoId, path: string, init: boolean) {
  return unwrap(await commands.updateSubmodule(repo, path, init));
}

export async function listRepositories() {
  return unwrap(await commands.repositories());
}

export async function closeRepository(repo: RepoId) {
  return unwrap(await commands.closeRepository(repo));
}

/** The repository the panels show, the only one watched (R-351). */
export async function showRepository(repo: RepoId | null) {
  unwrap(await commands.showRepository(repo));
}

export { lostCommits } from "./lost";

export async function cherryPick(repo: RepoId, commits: string[], autostash: boolean) {
  return unwrap(await commands.cherryPick(repo, commits, autostash));
}

export async function revertCommits(repo: RepoId, commits: string[]) {
  return unwrap(await commands.revert(repo, commits));
}

export async function rebaseOnto(repo: RepoId, options: RebaseOptions) {
  return unwrap(await commands.rebase(repo, options));
}

export async function removeIndexLock(repo: RepoId) {
  return unwrap(await commands.removeIndexLock(repo));
}

export async function skipOperation(repo: RepoId) {
  return unwrap(await commands.skipOperation(repo));
}

export async function isAncestor(repo: RepoId, ancestor: string, descendant: string) {
  return unwrap(await commands.isAncestor(repo, ancestor, descendant));
}

export async function mergeInto(repo: RepoId, options: MergeOptions, autostash: boolean) {
  return unwrap(await commands.merge(repo, options, autostash));
}

export async function mergeOctopus(repo: RepoId, options: OctopusOptions, autostash: boolean) {
  return unwrap(await commands.mergeOctopus(repo, options, autostash));
}

export async function remoteUrl(repo: RepoId, name: string) {
  return unwrap(await commands.remoteUrl(repo, name));
}

export async function otherRefs(repo: RepoId) {
  return unwrap(await commands.otherRefs(repo));
}

export async function refDates(repo: RepoId) {
  return unwrap(await commands.refDates(repo));
}

export async function listRemotes(repo: RepoId) {
  return unwrap(await commands.remotes(repo));
}

function progressChannel(onLine: (line: string) => void) {
  const channel = new Channel<string>();
  channel.onmessage = onLine;
  return channel;
}

export async function fetchRemote(repo: RepoId, remote: string, onLine: (line: string) => void, credential: SignIn | null = null) {
  return unwrap(await commands.fetch(repo, remote, credential, progressChannel(onLine)));
}

export async function pullRemote(
  repo: RepoId,
  remote: string,
  autostash: boolean,
  onLine: (line: string) => void,
  credential: SignIn | null = null,
) {
  return unwrap(await commands.pull(repo, remote, autostash, credential, progressChannel(onLine)));
}

export async function pushRemote(
  repo: RepoId,
  remote: string,
  force: boolean,
  onLine: (line: string) => void,
  credential: SignIn | null = null,
) {
  return unwrap(await commands.push(repo, remote, force, credential, progressChannel(onLine)));
}

export async function createTag(repo: RepoId, request: TagRequest) {
  return unwrap(await commands.createTag(repo, request));
}

export async function deleteTag(repo: RepoId, name: string) {
  return unwrap(await commands.deleteTag(repo, name));
}

export async function deleteRemoteTag(repo: RepoId, remote: string, name: string, credential: SignIn | null = null) {
  return unwrap(await commands.deleteRemoteTag(repo, remote, name, credential));
}

export async function listStashes(repo: RepoId) {
  return unwrap(await commands.stashes(repo));
}

export async function stashPush(repo: RepoId, options: StashOptions) {
  return unwrap(await commands.stashPush(repo, options));
}

export async function stashKeepingWorktree(repo: RepoId, message: string) {
  return unwrap(await commands.stashKeepingWorktree(repo, message));
}

/** `restoreIndex`: `--index`, the staged side comes back staged. */
export async function stashApply(repo: RepoId, oid: string, pop: boolean, restoreIndex = false) {
  return unwrap(await commands.stashApply(repo, oid, pop, restoreIndex));
}

/** Only `paths` of the stash; the stash stays listed (F-945). */
export async function stashApplyPaths(repo: RepoId, oid: string, paths: string[], restoreIndex: boolean) {
  return unwrap(await commands.stashApplyPaths(repo, oid, paths, restoreIndex));
}

export async function stashHunks(repo: RepoId, requests: PatchRequest[], message: string) {
  return unwrap(await commands.stashHunks(repo, requests, message));
}

export async function stashDrop(repo: RepoId, oid: string) {
  return unwrap(await commands.stashDrop(repo, oid));
}

export async function abortOperation(repo: RepoId) {
  return unwrap(await commands.abortOperation(repo));
}

export async function continueOperation(repo: RepoId) {
  return unwrap(await commands.continueOperation(repo));
}

export async function commandProblems() {
  return await commands.commandProblems();
}

export async function clearCommandLog() {
  await commands.clearCommandLog();
}

export function unwrap<T>(result: { status: "ok"; data: T } | { status: "error"; error: GitError }): T {
  if (result.status === "error") {
    throw new CogitError(result.error);
  }
  return result.data;
}

/** Runs a menu command by id the way a native menu event does (`dispatch_menu_command`). */
export async function runMenuCommand(id: string) {
  return await commands.menuCommand(id);
}

/** Fires when a native menu item is chosen; the payload is a palette command id. */
export async function onMenuCommand(handler: (id: string) => void) {
  return await counted(events.menuCommand.listen((event) => handler(event.payload)));
}

/** Windows wants to end the session and was told to wait for the queue (R-168). */
export async function onSessionEnding(handler: () => void) {
  return await counted(events.sessionEnding.listen(() => handler()));
}

/** The shipped accelerators, kept beside the menu they belong to. */
export async function defaultKeymap() {
  return await commands.defaultKeymap();
}

/** Rebuilds the native menu bar with the user's keys. */
export async function setKeymap(overrides: Record<string, string>) {
  return unwrap(await commands.setKeymap(overrides));
}

/** While on, the window's menu takes no key, so a shortcut it has can be recorded. */
export async function captureKeys(on: boolean) {
  await commands.captureKeys(on);
}

export async function modalOpen(open: boolean) {
  await commands.modalOpen(open);
}

/** Lands in the profile log beside the backend's own numbers (F-116). */
export async function reportTiming(label: string, ms: number, detail: string) {
  return await commands.reportTiming(label, ms, detail);
}

/** One renderer memory sample; `kind=mem` in the profile log (doc/14-profiling.md). */
export async function reportMemory(sample: RendererMemory) {
  return await commands.reportMemory(sample);
}

/** The settings document as JSON text; Rust owns the file (R-81). */
export async function readSettings(): Promise<string> {
  return unwrap(await commands.readSettings());
}

/** `user-theme.json` as JSON text; `{}` when there is none. */
export async function readUserTheme(): Promise<string> {
  return await commands.readUserTheme();
}

export async function writeSetting(key: string, value: string): Promise<null> {
  return unwrap(await commands.writeSetting(key, value));
}

export async function setMenuState(disabled: string[], checked: string[]) {
  return await commands.setMenuState(disabled, checked);
}

/** The three below take the remote URL: which host a token belongs to is the backend's rule. */
/** Cogit's password store: locked or not, and the sign-ins in it; never a secret (R-891). */
export async function credentialStore() {
  return unwrap(await commands.credentialStore());
}

/** `false`: not the master password. */
export async function checkUpdate() {
  const found = unwrap(await commands.checkUpdate());
  if (!found) return null;
  const [rid, version, currentVersion, body] = found;
  const { Update } = await import("@tauri-apps/plugin-updater");
  return new Update({ rid, version, currentVersion, body: body ?? undefined, rawJson: {} });
}

export async function revealCredential(entry: import("./bindings").KnownCredential, password: string) {
  return unwrap(await commands.revealCredential(entry.host, entry.keyPath !== null, password));
}

export async function unlockCredentials(password: string) {
  return unwrap(await commands.unlockCredentials(password));
}

/** `null`: no master password. */
export async function createCredentialStore(password: string | null) {
  return unwrap(await commands.createCredentialStore(password));
}

/** `false`: `current` is not the master password; nothing changed. */
export async function changeMasterPassword(current: string, next: string | null) {
  return unwrap(await commands.changeMasterPassword(current, next));
}

/** A forgotten master password: a new one, and every stored sign-in is deleted. */
export async function resetCredentialStore(password: string | null) {
  return unwrap(await commands.resetCredentialStore(password));
}

export async function sshKeys() {
  return unwrap(await commands.sshKeys());
}

export async function storeCredential(credential: SignIn) {
  return unwrap(await commands.storeCredential(credential));
}

export async function forgetCredential(host: string, ssh: boolean) {
  return unwrap(await commands.forgetCredential(host, ssh));
}

export async function forgetAllCredentials() {
  return unwrap(await commands.forgetAllCredentials());
}

export async function hostingAccounts() {
  return unwrap(await commands.hostingAccounts());
}

export async function addHostingAccount(account: NewHostingAccount) {
  return unwrap(await commands.addHostingAccount(account));
}

export async function checkHostingAccount(id: string) {
  return unwrap(await commands.checkHostingAccount(id));
}

export async function removeHostingAccount(id: string) {
  return unwrap(await commands.removeHostingAccount(id));
}

export async function hostingAccountFor(url: string) {
  return unwrap(await commands.hostingAccountFor(url));
}

export async function ciStatuses(repo: RepoId, targets: CiTarget[]) {
  return unwrap(await commands.ciStatuses(repo, targets));
}

export async function listHooks(repo: RepoId) {
  return unwrap(await commands.listHooks(repo));
}

export async function readHook(repo: RepoId, name: string) {
  return unwrap(await commands.readHook(repo, name));
}

export async function writeHook(repo: RepoId, name: string, body: string, expected: string) {
  return unwrap(await commands.writeHook(repo, name, body, expected));
}

export async function setHookEnabled(repo: RepoId, name: string, enabled: boolean) {
  return unwrap(await commands.setHookEnabled(repo, name, enabled));
}

export async function useHooksPath(repo: RepoId, path: string) {
  return unwrap(await commands.useHooksPath(repo, path));
}

/** A user command of Preferences ▸ Tools (F-954); a captured one returns when it ends. */
export async function runUserCommand(repo: RepoId, request: import("./bindings").ToolRequest) {
  return unwrap(await commands.runUserCommand(repo, request));
}

export async function previewUserCommand(repo: RepoId, request: import("./bindings").ToolRequest) {
  return unwrap(await commands.previewUserCommand(repo, request));
}

export async function repositoryTools(repo: RepoId) {
  return unwrap(await commands.repositoryTools(repo));
}

export async function trustRepositoryTools(repo: RepoId, hash: string) {
  return unwrap(await commands.trustRepositoryTools(repo, hash));
}

export async function importToolCommands(path: string) {
  return unwrap(await commands.importToolCommands(path));
}

export async function exportToolCommands(path: string, selection: import("./bindings").ToolDefinition[]) {
  return unwrap(await commands.exportToolCommands(path, selection));
}

export async function runHook(repo: RepoId, name: string) {
  return unwrap(await commands.runHook(repo, name));
}

export async function rollbackTo(repo: RepoId, rev: string, paths: string[]) {
  return unwrap(await commands.rollbackTo(repo, rev, paths));
}

/** The shared branches holding this commit; empty means rewriting it costs nobody. */
export async function protectingRefs(repo: RepoId, rev: string) {
  return unwrap(await commands.protectingRefs(repo, rev));
}

export async function isPublished(repo: RepoId, rev: string) {
  return unwrap(await commands.isPublished(repo, rev));
}

export async function unpushedCommits(repo: RepoId) {
  return unwrap(await commands.unpushedCommits(repo));
}

export async function isMergedIntoHead(repo: RepoId, rev: string) {
  return unwrap(await commands.isMergedIntoHead(repo, rev));
}

export async function deleteMergedBranches(repo: RepoId) {
  return unwrap(await commands.deleteMergedBranches(repo));
}

/** Branches ▸ merged marks, by squash and rebase too (F-949); a newer call stops this one. */
export async function branchMerges(repo: RepoId) {
  return unwrap(await commands.branchMerges(repo));
}

export async function splitOff(
  repo: RepoId,
  rev: string,
  paths: string[],
  message: string,
  splitFirst: boolean,
) {
  return unwrap(await commands.splitOff(repo, rev, paths, message, splitFirst));
}

export async function splitPreview(repo: RepoId, rev: string) {
  return unwrap(await commands.splitPreview(repo, rev));
}

export async function splitCommitBlocked(repo: RepoId, rev: string) {
  return unwrap(await commands.splitCommitBlocked(repo, rev));
}

export async function splitCommit(repo: RepoId, rev: string, parts: SplitPart[]) {
  return unwrap(await commands.splitCommit(repo, rev, parts));
}

export async function rebaseTodo(repo: RepoId, base: string) {
  return unwrap(await commands.rebaseTodo(repo, base));
}

export async function fixupInto(repo: RepoId, rev: string) {
  return unwrap(await commands.fixupInto(repo, rev));
}

export async function interactiveRebase(
  repo: RepoId,
  base: string,
  plan: TodoEntry[],
  paused: boolean,
) {
  return unwrap(await commands.interactiveRebase(repo, base, plan, paused));
}

export async function rebaseProgress(repo: RepoId) {
  return unwrap(await commands.rebaseProgress(repo));
}

/** The steps a running rebase has left, in a new order or with new verbs (F-745). */
export async function editRebaseTodo(repo: RepoId, steps: import("./bindings").RebaseStep[]) {
  return unwrap(await commands.editRebaseTodo(repo, steps));
}

export async function overlapWindow(repo: RepoId, base: string, window: string[]) {
  return unwrap(await commands.overlapWindow(repo, base, window));
}

export async function bypassLog(repo: RepoId) {
  return unwrap(await commands.bypassLog(repo));
}

/** Git-Flow, over ordinary git commands: the extension is not required (M5 T5.5). */
export async function flowStatus(repo: RepoId) {
  return unwrap(await commands.flowStatus(repo));
}

export async function flowInit(repo: RepoId, config: FlowConfig) {
  return unwrap(await commands.flowInit(repo, config));
}

export async function flowStart(repo: RepoId, kind: FlowKind, name: string) {
  return unwrap(await commands.flowStart(repo, kind, name));
}

export async function flowFinish(
  repo: RepoId,
  kind: FlowKind,
  name: string,
  tag: string | null,
) {
  return unwrap(await commands.flowFinish(repo, kind, name, tag));
}

/** The Conflict Solver for one file; `externalTool` starts the merge tool on it as it opens. */
export async function openSolverWindow(repo: RepoId, path: string, externalTool = false) {
  return unwrap(await commands.openSolverWindow(repo, path, externalTool));
}

export async function solverData(repo: RepoId, path: string) {
  return unwrap(await commands.solverData(repo, path));
}

/** `git add` of a working file settled outside the solver. */
export async function markConflictResolved(repo: RepoId, path: string) {
  return unwrap(await commands.markConflictResolved(repo, path));
}

/** Empty `program`: git's `merge.tool`. Returns once the tool is running. */
export async function launchMergeTool(repo: RepoId, path: string, program: string, args: string) {
  return unwrap(await commands.launchMergeTool(repo, path, program, args));
}

export async function cancelMergeTool(repo: RepoId, path: string) {
  return unwrap(await commands.cancelMergeTool(repo, path));
}

export async function mergeToolsRunning(repo: RepoId) {
  return unwrap(await commands.mergeToolsRunning(repo));
}

export async function onMergeToolFinished(handler: (event: MergeToolFinished) => void) {
  return await counted(events.mergeToolFinished.listen((event) => handler(event.payload)));
}

/** Told by the solver window once the resolution is written. The page emits it itself:
    nothing on the backend has to happen in between. */
export async function mergeResolved(repo: RepoId, path: string) {
  await events.mergeResolved.emit({ repo, path });
}

export async function onMergeResolved(handler: (event: MergeResolved) => void) {
  return await counted(events.mergeResolved.listen((event) => handler(event.payload)));
}

/** From the Commit window, after it wrote: the main one reads the repository again. */
export async function repoWritten(repo: RepoId) {
  await events.repoWritten.emit({ repo });
}

export async function onRepoWritten(handler: (event: RepoWritten) => void) {
  return await counted(events.repoWritten.listen((event) => handler(event.payload)));
}

/** From the Blame window: the main one selects the commit and scrolls the graph to it. */
export async function revealCommit(repo: RepoId, oid: string) {
  await events.revealCommit.emit({ repo, oid });
}

export async function onRevealCommit(handler: (event: RevealCommit) => void) {
  return await counted(events.revealCommit.listen((event) => handler(event.payload)));
}

/** The user clicked a system notification this window showed. */
export async function onNotificationClicked(handler: (event: NotificationClicked) => void) {
  return await counted(events.notificationClicked.listen((event) => handler(event.payload)));
}

/** What `cogit <path>`, `cogit log` and `cogit blame` asked for since the last call: this
    process's command line first, then each one another `cogit` handed over. */
export async function takeLaunchRequests() {
  return await commands.takeLaunchRequests();
}

/** Another `cogit` handed its command line over; `takeLaunchRequests` has it. */
export async function onLaunchRequested(handler: () => void) {
  return await counted(events.launchRequested.listen(() => handler()));
}

/** The three sides already merged into regions, for the four-panel merge view. */
export async function mergePreview(repo: RepoId, path: string) {
  return unwrap(await commands.mergePreview(repo, path));
}

/** The addresses on screen. Cheap enough to send on every scroll: it only moves the
    download queue and reads nothing. */
export async function avatarWindow(emails: string[]) {
  return unwrap(await commands.avatarWindow(emails));
}

/** The pictures these authors already have. Costs a file read each, so ask narrowly. */
export async function avatarsFor(authors: Author[]) {
  return unwrap(await commands.avatars(authors));
}

export async function importColors(path: string) {
  return unwrap(await commands.importColors(path));
}

export async function exportColors(path: string, text: string) {
  return unwrap(await commands.exportColors(path, text));
}

export async function clearAvatarCache() {
  return unwrap(await commands.clearAvatarCache());
}

export async function setAvatars(enabled: boolean) {
  return unwrap(await commands.setAvatars(enabled));
}

/** Fires when one author's picture has landed in the cache and the row can redraw. */
export async function onAvatarReady(handler: (event: AvatarReady) => void) {
  return await counted(events.avatarReady.listen((event) => handler(event.payload)));
}

/** Fires when a tracked operation starts or finishes; drives the toolbar spinner. */
export async function onOperationChanged(handler: (event: OperationChanged) => void) {
  return await counted(events.operationChanged.listen((event) => handler(event.payload)));
}

/** The platform's own menu; the call returns when it is shown, and the chosen id comes back
    as a `menu-command`. */
export async function popupContextMenu(items: ContextItem[], x: number, y: number) {
  // Not at once: a Windows menu opened within a few dozen milliseconds of the click, while
  // WebView2 still settled it, read the pointer a client-area offset off — the highlight
  // rows above it (R-776). A frame was not enough in Branches; 50 ms was, every time.
  await new Promise((resolve) => setTimeout(resolve, 50));
  if (OS === "linux") await secondaryReleased();
  return unwrap(await commands.popupContextMenu(withMenuKeys(items), x, y));
}

/** Closes the window this webview lives in. The close happens in Rust: a window
 *  operation issued from inside the webview is what R-86 is about. */
export async function closeThisWindow() {
  return unwrap(await commands.closeThisWindow());
}

/** Shows this window, held hidden until it had something to show (a diff window). */
export async function revealThisWindow() {
  return unwrap(await commands.revealThisWindow());
}

export async function openCompareWindow(url: string, title: string) {
  return unwrap(await commands.openCompareWindow(url, title));
}

export async function commitTemplate(repo: RepoId) {
  return unwrap(await commands.commitTemplate(repo));
}

export async function stageModes(repo: RepoId, changes: [string, boolean][]) {
  return unwrap(await commands.stageModes(repo, changes));
}

export async function stageMode(repo: RepoId, path: string, executable: boolean) {
  return unwrap(await commands.stageMode(repo, path, executable));
}

export async function listPresets(repo: RepoId) {
  return unwrap(await commands.listPresets(repo));
}

/** Saves the hook as it stands as a preset of the user's own. */
export async function exportPreset(
  repo: RepoId,
  hook: string,
  id: string,
  name: string,
  description: string,
) {
  return unwrap(await commands.exportPreset(repo, hook, id, name, description));
}

export async function removePreset(id: string) {
  return unwrap(await commands.removePreset(id));
}

export async function installPreset(repo: RepoId, id: string) {
  return unwrap(await commands.installPreset(repo, id));
}

/** Throws the selected lines away in the working tree. Destructive: confirm it first. */
export async function discardSelection(repo: RepoId, request: PatchRequest) {
  return unwrap(await commands.discardSelection(repo, request));
}

/** Every commit that changed lines `from..=to` of a file, newest first. */
export async function investigate(
  repo: RepoId,
  path: string,
  from: number,
  to: number,
  limit: number,
) {
  return unwrap(await commands.investigate(repo, path, from, to, limit));
}

export async function runMaintenance(repo: RepoId, task: MaintenanceTask, options: GcOptions, onLine: (line: string) => void) {
  const channel = new Channel<string>();
  channel.onmessage = onLine;
  return unwrap(await commands.runMaintenance(repo, task, options, channel));
}

export async function addToExclude(repo: RepoId, paths: string[]) {
  return unwrap(await commands.addToExclude(repo, paths));
}

export async function ignoreRules(repo: RepoId, paths: string[]) {
  return unwrap(await commands.ignoreRules(repo, paths));
}

export async function ignoreFiles(repo: RepoId, dir: string) {
  return unwrap(await commands.ignoreFiles(repo, dir));
}

export async function ignorePreview(repo: RepoId, drafts: IgnoreDraft[]) {
  return unwrap(await commands.ignorePreview(repo, drafts));
}

export async function saveIgnoreFile(repo: RepoId, draft: IgnoreDraft) {
  return unwrap(await commands.saveIgnoreFile(repo, draft));
}

export async function lfsFileStates(repo: RepoId, paths: string[]) {
  return unwrap(await commands.lfsFileStates(repo, paths));
}

export async function lfsLocks(repo: RepoId) {
  return unwrap(await commands.lfsLocks(repo));
}

export async function commitSignature(repo: RepoId, rev: string) {
  return unwrap(await commands.commitSignature(repo, rev));
}

export async function commitSignatures(repo: RepoId, oids: string[]) {
  return unwrap(await commands.commitSignatures(repo, oids));
}

export async function checkoutChangesModules(repo: RepoId, rev: string) {
  return unwrap(await commands.checkoutChangesModules(repo, rev));
}

export async function unportablePaths(repo: RepoId, rev: string) {
  return unwrap(await commands.unportablePaths(repo, rev));
}

export async function rerereStatus(repo: RepoId) {
  return unwrap(await commands.rerereStatus(repo));
}

export async function rerereForget(repo: RepoId, paths: string[]) {
  return unwrap(await commands.rerereForget(repo, paths));
}

export async function rangeDiff(repo: RepoId, before: string, after: string) {
  return unwrap(await commands.rangeDiff(repo, before, after));
}

export async function deleteRefs(repo: RepoId, request: import("./bindings").RefDeletion, credential: SignIn | null = null) {
  return unwrap(await commands.deleteRefs(repo, request, credential));
}

export async function worktreeLeftover(repo: RepoId, path: string) {
  return unwrap(await commands.worktreeLeftover(repo, path));
}

export async function deleteWorktreeLeftover(repo: RepoId, path: string) {
  return unwrap(await commands.deleteWorktreeLeftover(repo, path));
}

/** Ctrl+K: the Commit window for this repository. `root` keys the draft the inline Commit
    Message panel shares with it. */
export async function openCommitWindow(repo: RepoId, root: string, paths: string[] = []) {
  return unwrap(await commands.openCommitWindow(repo, root, paths));
}

export async function recentCommits(repo: RepoId, limit: number) {
  return unwrap(await commands.recentCommits(repo, limit));
}

export async function spellingMisspelled(languages: SpellLanguage[], words: string[], paths: string[] = []): Promise<string[]> {
  return unwrap(await commands.spellingMisspelled(languages, words, paths));
}

export async function spellingSuggestions(languages: SpellLanguage[], word: string, paths: string[] = []): Promise<string[]> {
  return unwrap(await commands.spellingSuggestions(languages, word, paths));
}

export async function setTaskbarState(signals: TaskbarSignals) {
  return await commands.setTaskbarState(signals);
}

export async function worktreeFolderProblem(path: string) {
  return unwrap(await commands.worktreeFolderProblem(path));
}
