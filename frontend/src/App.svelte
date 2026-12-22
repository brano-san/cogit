<script lang="ts">
  import Icon from "$components/common/Icon.svelte";
  import { tick, untrack } from "svelte";
  import { open as openFolderDialog } from "@tauri-apps/plugin-dialog";
  import { checkForUpdates, hasOpenChild, message, noSelfUpdateNote, oneCheckAtATime, type UpdateOutcome } from "$lib/updates";
  import { leaveRepositoryDialogs } from "$lib/leaving";
  import { retryOf } from "$lib/retry";
  import { isEmptyQuery, parseQuery } from "$lib/query";
  import { publishedOrAssume, publishedRewriteWarning } from "$lib/published";
  import { menuStatePusher } from "$lib/menu-state";
  import { MenuTarget } from "$lib/menu-target";
  import { branchNameProblem, optional, presetNameProblem, textProblem } from "$lib/names";
  import { finder } from "$stores/finder.svelte";
  import { THIRD_PARTY_FILE } from "$lib/third-party";

  import DiffPanel from "$components/panels/DiffPanel.svelte";
  import ReferencesPanel from "$components/panels/ReferencesPanel.svelte";
  import RefSortButtons from "$components/branch-tree/RefSortButtons.svelte";
  import SafetyJournal from "$components/layout/SafetyJournal.svelte";
  import RepositoriesPanel from "$components/panels/RepositoriesPanel.svelte";
  import RepositoryTabs from "$components/layout/RepositoryTabs.svelte";
  import RepoListActions from "$components/repo-tree/RepoListActions.svelte";
  import GraphPanel from "$components/panels/GraphPanel.svelte";
  import FilesPanel from "$components/panels/FilesPanel.svelte";
  import CommitPanel from "$components/panels/CommitPanel.svelte";
  import CommitDetailsPane from "$components/panels/CommitDetailsPane.svelte";
  import SplitOffDialog from "$components/file-list/SplitOffDialog.svelte";
  import SplitCommitDialog from "$components/file-list/SplitCommitDialog.svelte";
  import GraphHeader from "$components/graph/GraphHeader.svelte";
  import RebaseEditor from "$components/graph/RebaseEditor.svelte";
  import DropMenu from "$components/layout/DropMenu.svelte";
  import Panel from "$components/layout/Panel.svelte";
  import CommandPalette from "$components/layout/CommandPalette.svelte";
  import AboutDialog from "$components/common/AboutDialog.svelte";
  import ExitDialog from "$components/common/ExitDialog.svelte";
  import UnsavedDialog from "$components/common/UnsavedDialog.svelte";
  import { unsavedPrompt } from "$stores/unsaved-prompt.svelte";
  import ConfigEditor from "$components/common/ConfigEditor.svelte";
  import IgnoreEditor from "$components/layout/IgnoreEditor.svelte";
  import { parentDirs } from "$lib/ignore-editor";
  import Notifications from "$components/layout/Notifications.svelte";
  import SuccessToast from "$components/layout/SuccessToast.svelte";
  import { successToast } from "$stores/success-toast.svelte";
  import TooltipLayer from "$components/common/TooltipLayer.svelte";
  import { exitRows, type ExitAction, type ExitSource } from "$lib/exit";
  import { exitFlow } from "$stores/exit.svelte";
  import { describeSkipped } from "$lib/skipped";
  import { health } from "$stores/health.svelte";
  import HooksPanel from "$components/layout/HooksPanel.svelte";
  import FindObject from "$components/layout/FindObject.svelte";
  import CommandOutput from "$components/layout/CommandOutput.svelte";
  import { suppressNativeMenu } from "$lib/native-menu";
  import { suppressBrowserFind } from "$lib/browser-find";
  import { suppressBrowserNavigation } from "$lib/browser-navigation";
  import { findModuleRow, isModulePath, onOpenModule } from "$lib/module-open";
  import { commitRoute, editRoute, workingFileDoubleClick, type FileRoute } from "$lib/file-edit";
  import { onPushHead } from "$lib/push-head";
  import { onTreeChange } from "$lib/tree-sync";
  import { emptyStateVisible, footerRepository, panelView } from "$lib/repo-phase";
  import StartScreen from "$components/layout/StartScreen.svelte";
  import { flushTrace, startTracing, timed, trace } from "$lib/trace";
  import OutputPanel from "$components/layout/OutputPanel.svelte";
  import StateBanner from "$components/layout/StateBanner.svelte";
  import Splitter from "$components/layout/Splitter.svelte";
  import StatusBar from "$components/layout/StatusBar.svelte";
  import Toolbar from "$components/layout/Toolbar.svelte";
  import ScanDialog from "$components/repo-tree/ScanDialog.svelte";
  import CloneDialog from "$components/repo-tree/CloneDialog.svelte";
  import WelcomeDialog from "$components/layout/WelcomeDialog.svelte";
  import FirstRunWizard from "$components/layout/FirstRunWizard.svelte";
  import { finishFirstRun, type FirstRunChoices } from "$lib/first-run";
  import { welcome } from "$stores/welcome.svelte";
  import {
    filterRows,
    folderPlan,
    forgetMissing,
    missingPaths,
    mruRows,
    pathKey,
    shouldShowAtStartup,
    showsFilter,
    WELCOME_FORGET,
    WELCOME_FORGET_MISSING,
    type WelcomeAction,
  } from "$lib/welcome";
  import { folderKind, initRepository } from "$lib/ipc/clone";
  import { cloneWizard } from "$stores/clone.svelte";
  import { parentFolder, runClone } from "$lib/clone";
  import { cloneRepository, type CloneRequest } from "$lib/ipc/clone";
  import { repoSettings, submoduleOp } from "$lib/ipc/remote-ops";
  import { branchPrefix, effectiveRule, headBranch, repoRule } from "$lib/commit-prefix";
  import PromptDialog from "$components/layout/PromptDialog.svelte";
  import OpenRepositoryDialog from "$components/repo-tree/OpenRepositoryDialog.svelte";
  import { backendLabels, desktopBlock, submoduleOutline, repositoryKeys } from "$lib/ipc/repo-rows";
  import { backendKey, retryHost, sshHost, trackDisconnected, WSL_RETRY_MS } from "$lib/ssh-repositories";
  import SignInDialog from "$components/layout/SignInDialog.svelte";
  import HostingAccountDialog from "$components/layout/HostingAccountDialog.svelte";
  import MasterPasswordDialog from "$components/layout/MasterPasswordDialog.svelte";
  import HostKeyDialog from "$components/layout/HostKeyDialog.svelte";
  import StashDialogs from "$components/layout/StashDialogs.svelte";
  import GitMissingDialog from "$components/layout/GitMissingDialog.svelte";
  import { GitMissingStore } from "$stores/git-missing.svelte";
  import { gitReasonOf } from "$lib/git-missing";
  import RemoteOpsDialog from "$components/remote/RemoteOpsDialog.svelte";
  import RepoSettingsDialog from "$components/remote/RepoSettingsDialog.svelte";
  import SparseCheckoutDialog from "$components/repo-tree/SparseCheckoutDialog.svelte";
  import { sparseApply, type SparseChange } from "$lib/ipc/sparse";
  import ApplyPatchDialog from "$components/menus/ApplyPatchDialog.svelte";
  import { applyPatch } from "$lib/ipc/patches";
  import { patches } from "$stores/patches.svelte";
  import { remoteCommands, submoduleScope } from "$lib/remote-menu";
  import { remoteOps } from "$stores/remote-ops.svelte";
  import { remoteDialogs } from "$stores/remote-dialogs.svelte";
  import RemoveFilesDialog from "$components/file-list/RemoveFilesDialog.svelte";
  import IndexEditorDialog from "$components/file-list/IndexEditorDialog.svelte";
  import { openInvestigate } from "$lib/investigate/open";
  import { openReview } from "$lib/review-open";
  import WorktreesPanel from "$components/panels/WorktreesPanel.svelte";
  import { hasStale, linkedCount, othersToWatch, pruneAllButton, removable } from "$lib/worktree-list";
  import { repeatAfter, revisitDelay } from "$lib/revisit";
  import { fileFormat, shortOid } from "$lib/format";
  import { checkedIds, disabledIds, rememberCommand, type PaletteCommand } from "$lib/palette";
  import type { Context } from "$lib/availability";
  import { localRevision, reasonOf, refAt, splitMarked, targetsOf, commitWindowPaths, type MenuContext, type ToolbarFacts } from "$lib/toolbar";
  import { toolbar } from "$stores/toolbar.svelte";
  import { stashDialog } from "$stores/stash-dialog.svelte";
  import { settle, step } from "$lib/panel-focus";
  import { onMenuAction } from "$lib/child-window";
  import { editContext, installMacEditContext } from "$lib/mac-edit-context";
  import { installSelectAll, selectAllFromMenu } from "$lib/select-all";
  import { forgeSetting, needsPush, pullRequestFor, type Forge } from "$lib/pull-request";
  import { commitScope } from "$lib/commit-scope";
  import { activity, applyOperation, cancellable, trackCancellable, trackStarting, restartsLost } from "$lib/operations";
  import { measurer } from "$lib/timing";
  import { watchFrameStalls } from "$lib/frame-stalls";
  import { item as menuItem, refMenu, SEPARATOR, setMenuKeys } from "$lib/context-menu";
  import RefActions from "$components/menus/RefActions.svelte";
  import RefGroupActions from "$components/menus/RefGroupActions.svelte";
  import SelectionActions from "$components/menus/SelectionActions.svelte";
  import BisectActions from "$components/menus/BisectActions.svelte";
  import WorktreeActions from "$components/menus/WorktreeActions.svelte";
  import NetworkActions from "$components/menus/NetworkActions.svelte";
  import { bisectCommands } from "$lib/bisect";
  import { appCommands, PANEL_TITLES, tabAlternate, type AppCommandActions } from "$lib/app-commands";
  import { compareView } from "$stores/compare-view.svelte";
  import { confirmation } from "$stores/confirm.svelte";
  import { undoRewriteQuestion } from "$lib/undo-rewrite";
  import { isAncestor, tagMessage, undoRewrite, undoRewriteInfo } from "$lib/ipc/ref-ops";
  import { effective, withShortcuts } from "$lib/keymap";
  import { binName, foreign, ON_MAC, ON_WINDOWS, OS, primary } from "$lib/platform";
  import { pageCommand } from "$lib/page-accelerators";
  import { zoomStep } from "$lib/ui-metrics";
  import { uiMetricsStore } from "$stores/ui-metrics.svelte";
  import { menuCommandRuns, modals } from "$lib/modal-stack";
  import { commitBox } from "$stores/commit-box.svelte";
  import { aiSettings } from "$stores/ai-settings.svelte";
  import { generateMessageBlocker } from "$stores/ai-message.svelte";
  import { masterPassword } from "$stores/master-password.svelte";
  import { serviceInput } from "$lib/ai-config";
  import { isChange } from "$lib/stage-all";
  import { commitFileMenu, menuRows, modeSelection, worktreeFileMenu } from "$lib/file-menu";
  import { fileName, runFileMenuCommand, type FileActions, type FileScope } from "$lib/file-actions";
  import { listedMessage } from "$lib/file-dialogs";
  import * as fileMenus from "$lib/ipc/file-menus";
  import { desktop } from "$stores/desktop.svelte";
  import { groupChoices, parseRepoCommand, repoMenu } from "$lib/repo-menu";
  import { commitToolOutput, repositoryToolShortcuts, toolPaletteCommands, toolShortcuts, withTools, type UserCommand } from "$lib/user-commands";
  import { commitDraftKey } from "$lib/commit-draft";
  import { userTools } from "$stores/user-tools.svelte";
  import { listedName, listedRepos, type ListedRepo } from "$lib/repo-list";
  import { TODO_PREFIX, editedSteps, movedSteps, todoMenu } from "$lib/rebase-todo";
  import { rowSync, summaryPulse } from "$lib/repo-sync";
  import { removalQuestion, UNGROUPED } from "$lib/repo-groups";
  import { repoList } from "$stores/repo-list.svelte";
  import { compareUrl, diffWindowTitle } from "$lib/compare-params";
  import { askMerge } from "$lib/merge-choice";
  import { dropActions, nameOf, parseDrag, type DropAction, type DropActionId, type DragPayload } from "$lib/drop-target";
  import { diffSelectedCommand, showDropDiff } from "$lib/drop-diff";
  import { dragOver } from "$stores/drag-over.svelte";
  import { moveEntry, planPublished } from "$lib/rebase-plan";
  import { splitRequest } from "$lib/split-off";
  import { splitCommitRequest, type SplitCommitRequest } from "$lib/split-commit";
  import { readsAgain } from "$lib/file-view";
  import { abortAction, bannerQuestion, stateBanner, type BannerAction } from "$lib/repo-state";
  import { runCheckout } from "$lib/checkout-flow";
  import { toolBlocked, commandProblem } from "$lib/user-commands";
  import { chooseTool, comparisonRequest } from "$lib/file-tools";
  import { autostashDialog } from "$stores/autostash-dialog.svelte";
  import { networkDialog } from "$stores/network-dialog.svelte";
  import { refActivation, type CheckoutRequest } from "$lib/ref-checkout";
  import { foundStep } from "$lib/found";
  import { revealRef } from "$lib/ref-reveal";
  import { applyPreferences, preferencesOpener, type ApplyHost } from "$lib/preferences-apply";
  import { capFraction, commitHeightAfterDrag, floorFraction, PANELS, bottomPaneAfterDrag, type PanelId } from "$lib/perspectives";
  import { DIFF_PANEL_MIN_HEIGHT_PX, GRAPH_PANEL_MIN_HEIGHT, GRAPH_PANEL_MIN_HEIGHT_PX, graphPanelMinWidth } from "$lib/graph-panel";
  import { closeStep, holdsPanels, reopenClick, repoClick } from "$lib/repo-click";
  import { cycleTab, neighborAfterClose, tabsToClose } from "$lib/repository-tabs";
  import { ModuleInitialiser, moduleClick } from "$lib/module-init";
  import { moduleRoot, shownRowRoot, updateModule } from "$lib/module-tree";
  import { moduleForest } from "$stores/module-forest.svelte";
  import { answerMergeResolved } from "$lib/merge-save";
  import { browserSources, start as startMemoryProbe } from "$lib/mem-probe";
  import { liveListeners } from "$lib/listener-count";
  import type { Settings } from "$lib/settings";
  import {
    checkout,
    listHooks,
    rangeDiff,
    runMaintenance,
    addToExclude,
    ignoreRules,
    checkUpdate,
    checkoutChangesModules,
    unportablePaths,
    abortOperation,
    continueOperation,
    createBranch,
    getAppInfo,
    openThirdPartyLicences,
    addToGitignore,
    ignoreFiles,
    closeThisWindow,
    interactiveRebase,
    isPublished,
    protectingRefs,
    rebaseProgress,
    editRebaseTodo,
    cherryPick,
    createTag,
    moveBranch,
    setUpstream,
    rebaseTodo,
    rollbackTo,
    splitOff,
    splitPreview,
    splitCommit,
    splitCommitBlocked,
    diffFile as readSplitDiff,
    DEFAULT_DIFF_OPTIONS,
    switchWithAutostash as runSwitchWithAutostash,
    commitFiles as readCommitFiles,
    mergeInto,
    stashSelection,
    onMenuCommand,
    openInTerminal,
    rereadRepository,
    terminalChoices,
    openRepository,
    openSubmodule,
    updateSubmodule,
    listSubmodules,
    openWorktree,
    exitOperations,
    cancelNetwork,
    readGitConfig,
    writeGitConfig,
    reportMemory,
    reportTiming,
    commitTemplate,
    openCommitWindow,
    runMenuCommand,
    stageMode,
    stageModes,
    openSolverWindow,
    openCompareWindow,
    popupContextMenu,
    resolveConflict,
    setMenuState,
    rebaseOnto,
    skipOperation,
    removeIndexLock,
    showRepository,
    probeGit,
    findGitCandidates,
    useGit,
    type AppInfo,
    type RepoId,
    type WorkingState,
    type SplitPart,
    openErrorsWindow,
    modalOpen,
    openEditorWindow,
    takeLaunchRequests,
  } from "$lib/ipc";
  import { openBlame } from "$lib/blame-window";
  import { ShownRepository } from "$lib/shown-repository";
  import { commit } from "$stores/commit.svelte";
  import { commitTree } from "$stores/commit-tree.svelte";
  import { conflicts } from "$stores/conflicts.svelte";
  import { worktree } from "$stores/worktree.svelte";
  import { runMutation, type MutationContext } from "$lib/mutation";
  import { worktrees } from "$stores/worktrees.svelte";
  import { diff } from "$stores/diff.svelte";
  import { errors } from "$stores/errors.svelte";
  import { issueLinks } from "$stores/issue-links.svelte";
  import { errorWindow } from "$stores/error-window.svelte";
  import { notices } from "$stores/notices.svelte";
  import { FETCH_MODULES, FIX_GIT, PRUNE_WORKTREES, RUN_GC, gcOptions } from "$lib/health";
  import { HealthActions } from "$stores/health-actions.svelte";
  import { BannerActionGuard } from "$stores/banner-actions.svelte";
  import { hooksNote, pendingHooks } from "$lib/pending-hooks";
  import { output } from "$stores/output.svelte";
  import { taskbar } from "$stores/taskbar.svelte";
  import { operationNotices } from "$stores/op-notify.svelte";
  import { network } from "$stores/network.svelte";
  import { recovery } from "$stores/recovery.svelte";
  import { safety } from "$stores/safety.svelte";
  import { stashes } from "$stores/stashes.svelte";
  import { submodules } from "$stores/submodules.svelte";
  import { moduleMemory } from "$stores/module-memory.svelte";
  import { repoPulse } from "$stores/repo-pulse.svelte";
  import { repoMenuRow } from "$stores/menu-row.svelte";
  import { graph } from "$stores/graph.svelte";
  import { hooks } from "$stores/hooks.svelte";
  import { avatars } from "$stores/avatars.svelte";
  import { ciStatus } from "$stores/ci-status.svelte";
  import { prompt } from "$stores/prompt.svelte";
  import { session } from "$stores/session.svelte";
  import { flow } from "$stores/flow.svelte";
  import { droppedRepositories, openDropped } from "$lib/drop-open";
  import { runLaunch } from "$lib/launch";
  import { connect } from "$lib/wiring";
  import { commitFailureTitle } from "$lib/commit-draft";
  import { EVERYTHING } from "$lib/disk-change";
  import { runDiskPass } from "$lib/disk-pass";
  import { DiskPasses } from "$lib/disk-refresh";
  import { clear as freshen, mark as markStale } from "$lib/staleness";
  import { unsavedSummary } from "$lib/unsaved";
  import { foldActions } from "$lib/fold-actions";
  import { diffEdit } from "$stores/diff-edit.svelte";
  import { overlap } from "$stores/overlap.svelte";
  import { settings } from "$stores/settings.svelte";
  import { workingTreeFiles } from "$lib/window-layout";
  import { layout, resizeLeftColumn, resetWindowLayout, setWindowLayout } from "$stores/layout.svelte";
  import { repoGroups } from "$stores/repo-groups.svelte";
  import { repository } from "$stores/repository.svelte";
  import { filesView } from "$stores/files-view.svelte";
  import { scan } from "$stores/scan.svelte";
  import { refs } from "$stores/refs.svelte";
  import { stashView } from "$stores/stash-view.svelte";
  import { buildRefTree, defaultTagOrder, visibleTips, type RefNode, type RefTreeInput } from "$lib/ref-nodes";
  import { keptIfSameFields, sameGraphRefs } from "$lib/same-data";
  import { withTracked } from "$lib/selected-refs";

  const measure = measurer((label, ms, detail) => void reportTiming(label, ms, detail));

  /** Maximising acts on the panel the pointer last entered; there is no focus ring yet. */
  let focused = $state<PanelId>("graph");

  $effect(() => {
    const landed = settle(focused, (panel) => layout.visible(panel));
    if (landed !== focused) focused = landed;
  });

  // Ctrl+A goes to the panel in focus (the one with the underlined header); behind a modal, to nothing.
  $effect(() => installMacEditContext(window, focused === "files" ? "files" : null));
  $effect(() => onMenuAction(window, (action) => {
    if (action === "edit-undo" && focused === "files" && !editContext("files", document.activeElement, modals.any).nativeUndo) {
      void discardFromToolbar(targetsOf("discard", toolbarFacts));
    }
  }));
  $effect(() => installSelectAll(window, () => (modals.any ? "modal" : focused)));
  // Under a modal the window's menu claims only Exit's key, so Ctrl+Enter reaches the dialog.
  // Sent once on start too: a reloaded page must not inherit a modal that is gone.
  $effect(() => {
    modals.onchange = (open) => void modalOpen(open);
    void modalOpen(modals.any);
    return () => (modals.onchange = null);
  });
  let running = $state.raw<Map<number, string>>(new Map());
  /** The Worktrees header has no room for Add… and Prune All… beside its title. */
  let worktreesFolded = $state(false);
  /** Network operations whose git the footer's Cancel can stop, oldest first. */
  let networkOps = $state.raw<number[]>([]);
  const gitMissing = new GitMissingStore({
    probe: probeGit,
    candidates: findGitCandidates,
    apply: useGit,
    save: (path) => settings.set("gitPath", path),
  });
  let info = $state<AppInfo | null>(null);
  /** The last update check this session, for the line in About. */
  let lastUpdate = $state.raw<UpdateOutcome | null>(null);
  let updateProgress = $state<string | null>(null);
  let opening = $state(false);
  let scanOpen = $state(false);
  let markedFiles = $state.raw<string[]>([]);
  /** The same ticks by the title of the list they are in: Unstaged, Staged. */
  let markedBySection = $state.raw<Record<string, string[]>>({});
  /** The rows of the list the Files panel shows, as it counts them itself. */
  let filesCount = $state<number | undefined>(undefined);
  type RepoMenuSubject =
    | { kind: "repository"; root: string; overview: import("$lib/ipc").RepoOverview | null }
    | {
        kind: "submodule";
        root: string;
        row: import("$lib/module-tree").ModuleRow;
        /** The repository it belongs to, when that is not the one the panels own. */
        top?: string;
      };
  /** Not bound to the repository on screen: the menu names a row of the list. */
  const repoMenuTarget = new MenuTarget<RepoMenuSubject>();
  let terminals = $state.raw<{ id: string; label: string }[]>([]);
  const groupMenuTarget = new MenuTarget<string>();
  let markedRepos = $state.raw<string[]>([]);
  let journalOpen = $state(false);
  let journalBusy = $state(false);
  let paletteOpen = $state(false);
  let SettingsPanel = $state.raw<typeof import("$components/layout/SettingsPanel.svelte").default>();
  let settingsOpen = $state(false);
  let repoSettingsOpen = $state(false);
  let sparseOpen = $state(false);
  let ignoreEdit = $state<{ repo: import("$lib/ipc").RepoId; dir: string } | null>(null);
  let finderOpen = $state(false);
  let recentCommands = $state<string[]>([]);
  let dropMenu = $state.raw<{
    actions: DropAction[];
    source: DragPayload;
    target: DragPayload;
    x: number;
    y: number;
  } | null>(null);
  let progress = $state.raw<import("$lib/ipc").RebaseProgress | null>(null);
  let rebaseOpen = $state(false);
  let rebaseBase = $state("");
  let rebasePlan = $state.raw<import("$lib/ipc").TodoEntry[]>([]);
  let rebaseBusy = $state(false);
  let rebasePaused = $state(false);
  /** A commit the plan rewrites is on a remote: the editor warns about the force-push. */
  let rebasePublished = $state(false);
  let template = $state<string | null>(null);
  /** Repository ▸ Settings' own commit prefix rule, over Preferences' (F-943). */
  let prefixOverride = $state.raw<ReturnType<typeof repoRule>>({ pattern: null, template: null });
  let hostingOverride = $state<Forge | null>(null);
  const commitPrefix = $derived(
    branchPrefix(
      effectiveRule(
        { pattern: settings.current.commitPrefixPattern, template: settings.current.commitPrefixTemplate },
        prefixOverride,
      ),
      headBranch(repository.current?.head),
    ),
  );
  /** The commit Split Off is open on, as it was when it opened. */
  let split = $state.raw<import("$lib/split-off").SplitRequest | null>(null);
  /** Which shared branches hold a commit, once asked. Answering costs a graph walk per
      remote ref, so it is asked when the user opens a menu, not on every selection. */
  let protection = $state.raw<ReadonlyMap<string, readonly string[]>>(new Map());
  const protectedBy = $derived(protection.get(commit.oid ?? "") ?? []);
  /** Whether a commit is on the checked-out branch, once asked; same lifetime as `protection`. */
  let headness = $state.raw<ReadonlyMap<string, boolean>>(new Map());
  const onHead = $derived(headness.get(commit.oid ?? "") ?? true);

  /** Help ▸ Check for Updates, and the start-up check when the setting is on. The
      plugin is loaded on demand: nobody pays for the updater until it is wanted. */
  const runUpdateCheck = oneCheckAtATime(async (quiet) => {
    const note = noSelfUpdateNote(info);
    if (note) {
      if (!quiet()) notices.inform("Check for Updates", note);
      return;
    }
    const { relaunch } = await import("@tauri-apps/plugin-process");
    lastUpdate = await checkForUpdates(
      {
        check: checkUpdate,
        relaunch,
        confirm: (outcome) =>
          confirmation.ask({ title: "Check for Updates", message: message(outcome), confirm: "Install" }),
        report: (outcome) =>
          outcome.kind === "failed"
            ? notices.message(message(outcome), "Check for Updates")
            : notices.inform("Check for Updates", message(outcome)),
        mayInstall: () => mayInstallUpdate(),
        resume: () => resumeProbes(true),
        progress: (label) => (updateProgress = label),
      },
      { quiet, automatic: () => settings.current.autoUpdate && settings.current.autoInstall },
    );
  });

  async function learnProtection(oid: string): Promise<readonly string[]> {
    const id = repository.current?.repo;
    if (!id) return [];
    if (!headness.has(oid)) {
      void isAncestor(id, oid, "HEAD")
        .catch(() => true)
        .then((on) => (headness = new Map(headness).set(oid, on)));
    }
    const known = protection.get(oid);
    if (known) return known;
    const refs = await protectingRefs(id, oid).catch(() => [] as string[]);
    protection = new Map(protection).set(oid, refs);
    return refs;
  }
  /** Panels a disk event has outdated; cleared as each reload lands. */
  let stale = $state.raw<ReadonlySet<PanelId>>(new Set());
  let splitBusy = $state(false);
  let splitting = $state.raw<(SplitCommitRequest & { repo: RepoId }) | null>(null);
  let splittingBusy = $state(false);
  let splitReason = $state<string | null>("Checking commit eligibility…");
  $effect(() => {
    const summary = repository.current;
    const oid = commit.oid;
    if (!paletteOpen || !summary || !oid) return;
    let pending = true;
    splitReason = "Checking commit eligibility…";
    void splitCommitBlocked(summary.repo, oid).then(
      (reason) => { if (pending) splitReason = reason; },
      () => { if (pending) splitReason = "Could not check the commit"; },
    );
    return () => { pending = false; };
  });
  let refFilter = $state("");
  let repoFilter = $state("");
  let repositoriesPanel: RepositoriesPanel | undefined = $state();
  const tabMenuTarget = new MenuTarget<string>();
  const activeTabRoot = $derived(
    worktrees.ownerRoot ?? (submodules.open !== null ? submodules.ownerRoot : null) ?? repository.current?.root ?? null,
  );
  const canCycleRepositoryTabs = $derived(session.repositories.length > (activeTabRoot ? 1 : 0));
  let dropping = $state(false);
  let fileMask = $state("");

  /** Startup, not a reaction: everything here runs once.

      Wrapped in `untrack` as a whole rather than read by read. `activate()` writes the
      session back, and anything this effect touches that the session feeds — including
      `session.repositories`, which the closed rows are made from — makes the
      effect depend on its own write and re-enter `open_repository` about a hundred times
      a second (R-93). Untracking one getter at a time only moves the problem to the next
      caller down. */
  // D4: leaving a commit drops the file that was open in it, so the tick in Files and the
  // panel beside it always agree (doc/12-risks.md, R-138).
  commit.onchange = () => {
    diff.clear();
    compareView.clear();
    // A stash outranks a commit in Files; picking a commit in the graph leaves it.
    stashView.clear();
    conflicts.closeUnlessUnsaved();
  };

  $effect(() => {
    untrack(() => {
      startTracing();
      trace("startup", "the window is running");
      uiMetricsStore.logRendered();
      watchFrameStalls(window, (message) => trace("frames", message, "warn"));
      // Nothing in a Git client is a web page (R-127), nor has the browser's find bar.
      suppressNativeMenu(document);
      suppressBrowserFind(window);
      suppressBrowserNavigation(window);
      taskbar.start();
      const infoRead = getAppInfo()
        .then((result) => {
          info = result;
          if (result.legacyNote) notices.inform("Earlier settings left behind", result.legacyNote);
        })
        .catch((err) => errors.report(err, "Could not read the application info"));
      void remoteOps.detectLfs();
      const settingsRead = Promise.all([settings.load(), layout.load()]).then(async () => {
        if (settings.current.askMaster) void masterPassword.beforeUse().catch(err => errors.report(err, "Could not unlock the password store"));
        diff.whitespace = settings.current.ignoreWhitespace;
        layout.switch(settings.current.startupPerspective);
        // Only after the settings are read: the tick is what permits the network call.
        // And after the info: a portable build never checks.
        // Off the critical path: the probe has its own 5 s timeout and nothing waits for it.
        void gitMissing.check(settings.current.gitPath);
        await infoRead;
        if (settings.current.autoUpdate && settings.current.firstRunDone) void runUpdateCheck(true);
      });
      void settings.loadBindings();
      void health.loadIgnored();
      void toolbar.load();
      void networkDialog.load();
      void terminalChoices().then((found) => (terminals = found));
      // The last session's repositories come back closed, as Close Repository leaves them:
      // nothing is read, watched or locked until a row is opened (R-770).
      for (const root of session.repositories) repoList.closed(root);
      repository.markReady();
      void settingsRead
        .catch(() => {})
        .then(async () => {
          allowLaunches();
          await runLaunches();
          // What the command line asked for is on screen: Welcome would only cover it.
          if (!settings.current.firstRunDone) firstRun = true;
          else if (!launched) welcomeAtStart();
        });
    });
  });

  const fractions = $derived(layout.fractions);
  /** `--commit-panel-min` plus the splitter, in the same CSS pixels. */
  const COMMIT_MIN_PX = 126;
  /** What Files keeps above the Commit Message panel: a pane's minimum and the splitter. */
  const FILES_MIN_PX = 95;
  let filesColumnHeight = $state(0);
  /** `--worktrees-panel-min` plus the splitter. */
  const WORKTREES_MIN_PX = 65;
  const OUTPUT_MIN_PX = 96;
  const OUTPUT_ROOM_PX = 300;
  let outputDrag = $state<{ from: number; raw: number; collapsed: boolean } | null>(null);

  function dragOutput(d: number) {
    const from = outputDrag?.from ?? fractions.outputHeight;
    const top = windowHeight > 0 ? 1 - OUTPUT_ROOM_PX / windowHeight : 1;
    const raw = Math.max(0, Math.min(top, (outputDrag?.raw ?? fractions.outputHeight) - d));
    const collapsed = raw * windowHeight < OUTPUT_MIN_PX / 2;
    outputDrag = { from, raw, collapsed };
    if (collapsed) return;
    layout.set("outputHeight", floorFraction(raw, windowHeight, OUTPUT_MIN_PX));
  }

  function endOutputDrag() {
    if (outputDrag?.collapsed) {
      layout.set("outputHeight", outputDrag.from);
      output.open = false;
    }
    outputDrag = null;
  }
  let windowHeight = $state(0);
  let leftColumnHeight = $state(0);
  let reposColumnEl = $state<HTMLDivElement | null>(null);
  /** The Repositories and Worktrees panes' minimums together: below them Worktrees slid
      under Branches, header and all, so the splitter stops there. */
  const reposColumnMinPx = () => (reposColumnEl ? parseFloat(getComputedStyle(reposColumnEl).minHeight) || 0 : 0);
  const graphMin = graphPanelMinWidth();
  let graphPane = $state<HTMLDivElement | null>(null);
  let topRowWidth = $state(0);
  let rightAreaHeight = $state(0);
  let rightAreaWidth = $state(0);
  let filesColumnEl = $state<HTMLDivElement>();
  const diffBeside = $derived(layout.arrangement.diff === "beside" && rightAreaWidth >= 680);

  function resizeDiff(delta: number) {
    const extent = diffBeside ? rightAreaWidth : rightAreaHeight;
    const filesWidth = filesColumnEl ? parseFloat(getComputedStyle(filesColumnEl).minWidth) || 0 : 0;
    const minimum = diffBeside
      ? (filesColumn ? filesWidth : 0) + (shown.graph ? graphMinPx() : 0)
      : shown.graph ? GRAPH_PANEL_MIN_HEIGHT_PX : 0;
    const fraction = floorFraction(fractions.topRow + delta, extent, minimum);
    layout.set("topRow", capFraction(fraction, extent, diffBeside ? 180 : DIFF_PANEL_MIN_HEIGHT_PX));
  }
  let workspaceWidth = $state(0);
  /** The Graph panel's CSS minimum in pixels, so the splitters stop where the panel does. */
  const graphMinPx = () => (graphPane ? parseFloat(getComputedStyle(graphPane).minWidth) || 0 : 0);
  const shown = $derived({
    repositories: layout.visible("repositories"),
    refs: layout.visible("refs"),
    graph: layout.visible("graph"),
    files: layout.visible("files"),
    commit: layout.visible("commit"),
    diff: layout.visible("diff"),
    worktrees: layout.visible("worktrees"),
  });
  const reposColumn = $derived(shown.repositories || shown.worktrees);
  const leftColumn = $derived(reposColumn || shown.refs);
  const repo = $derived(repository.current);
  let activeDesktopBlock = $state<string | null>(null);
  $effect(() => {
    const root = repo?.root;
    let current = true;
    activeDesktopBlock = root ? "Checking the repository location" : null;
    if (root) void desktopBlock(root).then((reason) => { if (current) activeDesktopBlock = reason; })
      .catch((err) => { if (current) activeDesktopBlock = String(err); });
    return () => { current = false; };
  });
  const aiService = $derived(serviceInput(settings.current.ai));
  $effect(() => {
    void aiService;
    void masterPassword.revision;
    void untrack(() => aiSettings.refresh(settings.current.ai));
  });
  /** HEAD's branch for `${branch}` of a user command; null on a detached HEAD (F-954). */
  const toolBranch = $derived(headBranch(repo?.head));
  const sharedToolFile = $derived(repo ? userTools.files.get(repo.repo) : null);
  const sharedTools = $derived(userTools.commandsIn(sharedToolFile));
  $effect(() => {
    const id = repo?.repo;
    if (id) void userTools.load(id);
  });
  $effect(() => {
    if (paletteOpen && repo) void userTools.load(repo.repo);
  });
  const lastUndo = $derived(safety.lastFor(repo?.repo ?? null));
  /** One field for every panel that depends on an open repository. The panel decides
      from it both what its header counts and what its body says (R-119). */
  const panelState = $derived(panelView(repository.phase));
  /** The banner belongs to whatever repository the panels are showing, and a submodule
      opened from the tree is a different case from one the user checked out (R-130). */
  const banner = $derived(
    repo ? stateBanner(repo.state, repo.indexLock, submodules.open !== null, loadedSubject) : null,
  );
  const tracked = $derived(repository.localBranches.find((b) => b.isHead));
  /** The staged rows the Files list shows; null until it has said. */
  let shownStaged = $state.raw<string[] | null>(null);
  const scope = $derived(commitScope(worktree.staged, fileMask, shownStaged, settings.current.filterCase));
  /** The subject of a commit the graph has loaded: the bisect banner names its commits. */
  function loadedSubject(oid: string): string | null {
    const at = graph.loadedIndexOf(oid);
    return at === null ? null : (graph.rowAt(at)?.commit.summary ?? null);
  }
  /** The subject of HEAD's commit titles the pull request; the graph has it loaded. */
  const headSummary = $derived.by(() => {
    const oid = repo && repo.head.kind !== "unborn" ? repo.head.oid : null;
    const at = graph.loadedIndexOf(oid);
    return at === null ? null : (graph.rowAt(at)?.commit.summary ?? null);
  });
  const prPlan = $derived(
    pullRequestFor({ remoteUrl: network.url, branch: tracked, title: headSummary, host: hostingOverride }),
  );
  const prUrl = $derived("url" in prPlan ? prPlan.url : null);
  const prReason = $derived("reason" in prPlan ? prPlan.reason : undefined);

  const onWorkingTree = $derived(repo != null && workingTreeFiles(layout.activeLayout, commit.oid));
  const filesColumn = $derived(shown.files || (shown.commit && onWorkingTree));
  const topRow = $derived(shown.graph || filesColumn);

  $effect(() => {
    void commit.oid;
    diff.clear();
  });

  /** The id, not the object: a status refresh replaces `repository.current`, and reading
      the object here reloaded the working tree after every mutation that had just done so. */
  const currentRepo = $derived(repository.current?.repo);
  $effect(() => {
    const id = currentRepo;
    if (id && commit.oid === null) void worktree.load(id);
  });

  // Every failure that carries raw Git output goes to the dialog; INV-05 says the user
  // sees exactly what Git said, not a summary of it.
  $effect(() => errors.report(worktree.error, "Could not read the working tree"));
  // A listed folder deleted from disk is a question, not an error: remove it or keep it.
  $effect(() => {
    const failed = repository.error;
    // Untracked: the answer closes the repository, and a re-run would ask again.
    untrack(() => errors.report(failed, "Could not load the repository"));
  });
  // An open that only took long: its timeout notice does not outlive the success.
  $effect(() => {
    const slow = repository.recovered;
    if (slow) notices.withdraw("Could not load the repository", slow.message);
  });
  $effect(() => errors.report(commit.error, "Could not load the commit"));
  $effect(() => errors.report(diff.error, "Could not show the diff", diff.path ?? undefined));
  $effect(() => errors.report(graph.error, "Could not load the graph"));
  $effect(() => errors.report(hooks.error, hooks.failure ?? "Could not read the hooks"));
  $effect(() => errors.report(compareView.error, "Could not compare the commits"));
  $effect(() => errors.report(stashView.error, "Could not open the stash"));

  // Every change to the list — Drop in References, a pop, `git stash drop` in a terminal —
  // ends here, so the Files panel never lists a stash that is gone.
  $effect(() => {
    const entries = stashes.entries;
    untrack(() => {
      if (stashView.forgetIfGone(entries)) diff.clear();
    });
  });

  /** Refreshed with the rest of the state after every mutation, so the stack follows
      Continue and Abort; a reactive version fired on each loading toggle. */
  async function refreshProgress() {
    const id = repository.current?.repo;
    const epoch = repository.epoch;
    const found = id ? await rebaseProgress(id).catch(() => null) : null;
    if (repository.epoch === epoch) progress = found;
  }

  const mutation: MutationContext = {
    repo: () => repository.current?.repo ?? null,
    epoch: () => repository.epoch,
    report: (err) => errors.report(err, "Could not change the working tree"),
    loadWorktree: (id) => worktree.load(id, true),
    after: (paths, state) => afterMutation(paths, state),
  };
  diff.useMutation(mutation);

  /** See `runMutation`; `readsBack` for a worktree-store write that reads the list itself. */
  async function mutate(
    step: (repo: import("$lib/ipc").RepoId) => Promise<unknown>,
    paths: string[] = [],
    readsBack = false,
    repo?: import("$lib/ipc").RepoId,
  ): Promise<boolean> {
    return runMutation(mutation, step, paths, readsBack, repo);
  }

  /** For a change `mutate` did not make: resolving a conflict, an Undo from the journal,
      a submodule update. `afterMutation` leaves the working tree to its callers, and the
      watcher is quiet right after our own writes, so the file list would stay as it was. */
  async function afterWorkingTreeChange(paths: string[] = []) {
    const id = repository.current?.repo;
    const state = id ? await worktree.load(id, true) : null;
    await afterMutation(paths, state);
  }

  /** `state`: the counters from a file-list read made just before, so one walk serves both.
      `before`: what the lost commits wait for besides this refresh — the graph, on open. */
  async function afterMutation(
    paths: string[] = [],
    state: WorkingState | null = null,
    rereadDiff = true,
    before: Promise<unknown> = Promise.resolve(),
    refsMoved = true,
    activation?: ReturnType<typeof submodules.own>,
  ) {
    void diff.afterWrite(paths, rereadDiff);
    const id = repository.current?.repo;
    const epoch = repository.epoch;
    const conflicted = state && id ? repository.applyState(id, state) : await repository.refreshStatus();
    // Another repository took the panels during a slow status read: the reads below would
    // start after its own and, being newer, put this one's stashes and remotes in its place.
    if (repository.epoch !== epoch) return;
    // One store that cannot read must not cancel the others, nor the diff and the graph
    // after them.
    const settled = await Promise.allSettled([
      id && refsMoved ? stashes.refresh(id) : Promise.resolve(),
      id && refsMoved ? network.refresh(id) : Promise.resolve(),
      // A checkout anywhere, in Branches or a terminal, moves which flow branch HEAD is on.
      id && refsMoved ? flow.refresh(id) : Promise.resolve(),
      submodules.refresh(activation),
      id ? conflicts.refresh(id, conflicted ?? undefined) : Promise.resolve(),
      output.refreshProblems(),
      safety.refresh(),
      refreshProgress(),
      loadTemplate(),
      output.open ? output.refresh() : Promise.resolve(),
    ]);
    const failed = settled.find((result) => result.status === "rejected");
    if (failed) errors.report(failed.reason, "Could not refresh after a change");
    // Last and not waited for: the first scan of a repository's objects can take seconds
    // on a cold disk and competes for the same cores, while nothing an open or a mutation
    // finishes needs the lost commits (R-731).
    if (id && refsMoved) {
      void before
        .catch(() => undefined)
        .then(() => recovery.refresh(id))
        .catch((err) => errors.report(err, "Could not read the lost commits"));
    }
  }

  /** What every command rule reads (issue 2). One object, one definition. */
  const commands = $derived<Context>({
    repository: repo !== null,
    remote: Boolean(network.primary),
    selection: markedFiles.length > 0,
    changes: worktree.total > 0,
    staged: worktree.staged.length > 0,
    commit: commit.oid !== null,
    branch: tracked !== undefined,
    undo: lastUndo !== null,
    file: diff.path !== null,
  });

  const headOid = $derived(repo && repo.head.kind !== "unborn" ? repo.head.oid : null);

  $effect(() => {
    void toolbar.checkMerged(currentRepo, commit.oid, headOid);
  });

  /** What the toolbar's rules read; recomputed on every selection change (task #31). */
  const stageable = $derived(worktree.unstaged.filter(isChange));
  const quietFiles = $derived(worktree.found.concat(worktree.unstaged.filter((file) => !isChange(file))));
  const toolbarFacts = $derived<ToolbarFacts>({
    repository: repo !== null,
    remote: Boolean(network.primary),
    onWorkingTree: onWorkingTree && (layout.arrangement.files === "worktree" || stashView.contents === null),
    ...splitMarked({
      marked: markedFiles,
      unstaged: stageable,
      staged: worktree.staged,
      unchanged: quietFiles,
      bySection: markedBySection,
    }),
    unstaged: stageable.map((file) => file.path),
    staged: worktree.staged.map((file) => file.path),
    commit: commit.oid,
    head: headOid,
    branch: repo?.head.kind === "branch",
    detached: repo?.head.kind === "detached",
    upstream: Boolean(tracked?.upstream),
    merged: toolbar.merged,
    stashes: stashes.entries.length,
    undo: lastUndo !== null,
  });

  let networkActions = $state<ReturnType<typeof NetworkActions>>();
  const toolbarMenus = $derived<MenuContext>({
    remotes: network.remotes,
    current: networkActions?.currentPullRemote() ?? null,
    prefs: toolbar.prefs,
    detached: repo?.head.kind === "detached",
  });

  /** What Remote ▸ LFS ▸ Lock and Submodule act on: the ticked files, or the one in Diff. */
  const pickedFiles = $derived(markedFiles.length > 0 ? markedFiles : diff.path ? [diff.path] : []);
  let toolLine = $state.raw<{ repo: RepoId; file: string; spec: typeof diff.shownSpec; line: number } | null>(null);
  const toolContext = $derived<import("$lib/ipc").ToolContext | null>(
    repo ? {
      file: diff.path ?? pickedFiles[0] ?? null,
      commit: commit.oid,
      commit2: commit.otherOid,
      branch: toolBranch,
      files: pickedFiles,
      line: focused === "diff" && toolLine?.repo === repo.repo && toolLine.file === diff.path && toolLine.spec === diff.shownSpec ? toolLine.line : null,
    } : null,
  );
  const remoteActions = remoteOps.actions({
    files: () => pickedFiles,
    changed: afterRefChange,
    synchronize: () => void networkActions?.syncNow(),
    addRemote: () => (remoteDialogs.adding = true),
    repoSettings: () => (repoSettingsOpen = true),
  });

  /** The palette shows each command's keys as the menu has them (11 §12, rule 5). */
  const menuKeys = $derived(effective(settings.bindings, settings.keymap));
  const personalToolKeys = $derived(settings.bindings.length ? toolShortcuts(settings.current.userCommands, menuKeys) : {});
  const repositoryToolKeys = $derived(settings.bindings.length && sharedToolFile?.trusted
    ? repositoryToolShortcuts(sharedTools, settings.current.userCommands, menuKeys) : {});
  const userToolKeys = $derived({ ...personalToolKeys, ...repositoryToolKeys });
  const userToolBindings = $derived(Object.keys(userToolKeys).map((id) => ({ id, label: id, section: "Tools", defaultAccelerator: null, onBar: false })));
  const alternateTabBindings = $derived(settings.bindings.filter((entry) => tabAlternate(entry.id)));
  $effect(() => setMenuKeys(menuKeys));

  /** One action per command id: the palette, the native menu and the toolbar run these. */
  const actions: AppCommandActions = {
    open: () => void pickRepository(),
    "open-ssh": () => void pickRepository(true),
    clone: () => void openCloneWizard(),
    fetch: () => void networkActions?.run("fetch"),
    pull: () => networkActions?.openPull(),
    "pull-defaults": () => networkActions?.pullNow(),
    push: () => networkActions?.openPush(),
    "push-defaults": () => networkActions?.run("push"),
    stash: stashAll,
    "stash-selection": () => stashSelected(),
    tag: () => void refActions?.addTag(null),
    stage: () => stage(targetsOf("stage", toolbarFacts)),
    unstage: () => unstage(targetsOf("unstage", toolbarFacts)),
    commit: () => void commitBox.commit(),
    "commit-amend": () => void commitBox.commit(true),
    "commit-window": () => {
      const current = repository.current;
      if (current) void openCommitWindow(current.repo, current.root, commitWindowPaths(toolbarFacts));
    },
    "commit-message": () => void commitBox.focus(),
    "generate-commit-message": () => void commitBox.generate(),
    undo: () => undo(),
    output: () => output.toggle(),
    "zoom-in": () => void settings.set("uiZoom", zoomStep(settings.current.uiZoom, 1)),
    "zoom-out": () => void settings.set("uiZoom", zoomStep(settings.current.uiZoom, -1)),
    "zoom-reset": () => void settings.set("uiZoom", zoomStep(settings.current.uiZoom, 0)),
    "copy-path": () => void copyText(diff.path ?? ""),
    "copy-branch": () => void copyText(tracked?.name ?? ""),
    "review-branch": () => {
      const repo = repository.current?.repo;
      if (repo !== undefined && tracked) {
        void openReview(repo, tracked.fullName).catch((err) => errors.report(err, "Could not open Review Branch"));
      }
    },
    "copy-sha": () => void copyText(commit.oid ?? ""),
    "rebase-i": () => void openRebase(),
    "flow-init": () => void runFlow(() => flow.init(repo!.repo)),
    flowStart: (kind) => askFlowStart(kind),
    "flow-finish": () => askFlowFinish(),
    "split-off": () => void openSplit(),
    "split-commit": () => void openSplitCommit(),
    rollback: () => void rollbackFiles([]),
    close: () => void closeCurrent(),
    refresh: () => {
      for (const kind of EVERYTHING) diskPasses.add(kind);
      void health.recheck().catch(err => errors.report(err, "Could not check repository health"));
    },
    branch: () => void runBannerAction("createBranch"),
    "reset-layout": () => layout.reset(),
    windowLayout: setWindowLayout,
    "window-layout-reset": resetWindowLayout,
    "tab-next": () => cycleRepositoryTab(1),
    "tab-previous": () => cycleRepositoryTab(-1),
    selectRepositoryTab: (index) => {
      const root = session.repositories[index];
      if (root) selectTab(root);
    },
    overlap: () => overlap.toggle(),
    avatars: () =>
      void settings.apply({
        ...settings.current,
        avatars: settings.current.avatars === "gravatar" ? "off" : "gravatar",
      }),
    hooks: () => {
      const id = repository.current?.repo;
      if (id) void hooks.show(id);
    },
    "perspective-main": () => selectPerspective("main"),
    "perspective-review": () => selectPerspective("review"),
    "maximize-panel": () => layout.toggleMaximized(focused),
    "worktree-add": () => worktreeActions?.openAdd(),
    "worktree-remove": () => {
      const entry = worktrees.current;
      if (removable(entry)) worktreeActions?.remove(entry);
    },
    "worktree-prune": () => void worktreeActions?.pruneAll(),
    "sparse-checkout": () => (sparseOpen = repository.current !== null),
    "resolve-conflicts": () => openSolverAt(conflicts.path ?? conflicts.paths[0]),
    "undo-rewrite": () => void undoLastRewrite(),
    "range-diff": () => void showRangeDiff(),
    "maintenance-gc": () => void runNoticeAction({ id: RUN_GC, label: "Run gc…", targets: [] }),
    "apply-patch": () => (patches.applying = true),
    togglePanel: (panel) => layout.togglePanel(panel),
    windowSize: (id) => void runMenuCommand(id).catch((err) => errors.report(err, "Could not resize the window")),
    palette: () => {
      if (commit.oid) void learnProtection(commit.oid);
      paletteOpen = true;
    },
    "check-updates": () => void runUpdateCheck(),
    "edit-config-repository": () => void openConfig("repository"),
    "edit-config-user": () => void openConfig("user"),
    "edit-ignore": () => openIgnore(repository.current?.repo ?? null, ""),
    exit: () => {
      // No window is being closed by hand, so the dialog must not say one is.
      exitFlow.fromCommand();
      // Closed in Rust (R-86): the webview is not allowed `window.close`, and the refusal
      // was silent — Exit from the menu, Alt+X and the palette did nothing (R-190).
      void closeThisWindow().catch(() => exitFlow.takeSource());
    },
    about: () => (aboutOpen = info !== null),
    settings: () => openSettings(),
    find: () => (finderOpen = true),
    pr: () => void openPullRequest(),
    scan: () => openScan(),
    journal: () => {
      journalOpen = true;
      void safety.refresh();
    },
    "fetch-all": () => void networkActions?.fetchAll(markedRepos),
    "reveal-log": () => void revealLog(),
    "copy-pr": () => {
      if (prUrl) void import("@tauri-apps/plugin-clipboard-manager").then((m) => m.writeText(prUrl));
    },
    blame: () => void showBlame(),
    "diff-wrap": () => void settings.set("diffWrap", !settings.current.diffWrap),
    abort: () => {
      const action = abortAction(banner);
      if (action) void runBannerAction(action);
    },
  };

  function selectPerspective(id: "main" | "review") {
    setWindowLayout("standard");
    layout.switch(id);
  }

  const palette = $derived<PaletteCommand[]>([
    ...appCommands(
      {
        context: commands,
        toolbar: toolbarFacts,
        lastUndo: lastUndo !== null,
        aiMessageReason: worktree.loading
          ? "Wait for the staged changes to load"
          : generateMessageBlocker(worktree.staged.length, settings.current.ai, aiSettings.at(settings.current.ai), commitBox.generating),
        diffPath: diff.path,
        branch: tracked !== undefined,
        commitOid: commit.oid,
        flow: { initialised: flow.status.initialised, current: Boolean(flow.current) },
        protectedBy,
        onHead,
        splitCommitBlocked: splitReason,
        worktrees: { removable: removable(worktrees.current), stale: hasStale(worktrees.entries) },
        conflicts: conflicts.paths.length,
        prReason,
        logPath: Boolean(info?.logPath),
        banner,
        openCount: repository.openRepos.length,
        repositoryTabCount: session.repositories.length,
        canCycleTabs: canCycleRepositoryTabs,
        windowLayout: layout.activeLayout,
      },
      actions,
    ),
    ...bisectCommands(repo?.state, (action) => bisectActions?.command(action)),
    diffSelectedCommand(reloadGraph),
    ...toolPaletteCommands(settings.current.userCommands, toolContext, runPaletteTool, activeDesktopBlock, personalToolKeys),
    ...toolPaletteCommands(sharedTools, toolContext, runPaletteTool, activeDesktopBlock, repositoryToolKeys, sharedToolFile?.trusted),
    ...remoteCommands(
      {
        repository: repo !== null,
        remote: Boolean(network.primary),
        changes: worktree.total > 0,
        submodules: submoduleScope({
          children: submodules.children,
          open: submodules.open,
          selected: pickedFiles,
        }).choices.length,
        lfs: remoteOps.lfs,
        files: pickedFiles,
        syncBlocked: reasonOf("sync", toolbarFacts),
      },
      remoteActions,
    ),
  ]);

  async function openPullRequest() {
    const url = prUrl;
    if (!url) return;
    if (tracked && needsPush(tracked)) {
      // Cancel opens nothing; Copy Pull Request Link is there for a form without the push.
      const push = await confirmation.ask({
        title: "Create Pull Request",
        message:
          tracked.upstream === null
            ? `${tracked.name} is not on the remote yet, so the form would have nothing to compare. Push it, then open the form?`
            : `${tracked.name} has ${tracked.pushAhead ?? tracked.ahead} commit(s) the remote has not seen. Push them, then open the form?`,
        confirm: "Push and Open",
      });
      if (!push) return;
      await networkActions?.run("push");
    }
    await fileMenus.openExternal(url);
  }

  async function runFind(text: string) {
    await finder.run(repository.current?.repo ?? null, text).catch((err) => errors.report(err, "Could not search"));
  }

  function pickFound(item: import("$lib/ipc").Found) {
    finderOpen = false;
    const id = repository.current?.repo;
    if (!id) return;
    const step = foundStep(
      item,
      commit.oid !== null,
      (path) =>
        worktree.staged.some((file) => file.path === path) && !worktree.unstaged.some((file) => file.path === path),
    );
    if (step?.kind === "file") void openDiff(step.path);
    if (step?.kind === "worktree" || step?.kind === "staged") {
      // A stash in Files would sit beside a diff of the working tree.
      if (stashView.contents !== null) stashView.clear();
      void (step.kind === "staged" ? openStagedDiff(step.path) : openWorktreeDiff(step.path));
    }
    if (step?.kind === "reveal") {
      stashView.clear();
      void commit.select(id, step.oid);
      graph.requestReveal(step.oid);
    }
  }

  /** A command picked in the palette; one from the menu bar or its keys is not a recent
      command of the palette. */
  function runCommand(command: PaletteCommand, fromPalette = true) {
    paletteOpen = false;
    if (fromPalette) recentCommands = rememberCommand(recentCommands, command.id);
    command.run();
  }

  function runPaletteTool(command: UserCommand) {
    if (repo && toolContext) void userTools.run(command, repo.repo, toolContext);
  }

  // Accords that appear in the native menu are owned by it: handling them here too
  // would run the command twice for one keypress.
  /** True while the keystroke belongs to whatever the user is typing in. */
  function typing(event: KeyboardEvent): boolean {
    const target = event.target;
    if (!(target instanceof HTMLElement)) return false;
    return (
      target.isContentEditable ||
      target instanceof HTMLInputElement ||
      target instanceof HTMLTextAreaElement ||
      target instanceof HTMLSelectElement
    );
  }

  function runPageShortcut(event: KeyboardEvent, tabOnly = false): boolean {
    if (modals.any || event.defaultPrevented) return false;
    const userTool = tabOnly || event.repeat ? null : pageCommand(event, userToolBindings, userToolKeys, { windows: false, mac: ON_MAC });
    if (ON_WINDOWS && userTool === null) return false;
    const bindings = tabOnly ? alternateTabBindings : settings.bindings;
    const command = userTool ?? pageCommand(event, bindings, menuKeys, { windows: false, mac: ON_MAC });
    if (command === null) return false;
    event.preventDefault();
    if (tabOnly) event.stopPropagation();
    void runMenuCommand(command).catch((err) => errors.report(err, "Could not run the shortcut"));
    return true;
  }

  function onkeydown(event: KeyboardEvent) {
    // A dialog, the palette and Find Object close on their own Esc; nothing behind a modal
    // answers a key (11 §1).
    if (modals.any) return;

    // A menu key the native menu does not hold here (Ctrl+K, F5 off Windows): the same path a
    // menu click takes. A field or panel that took the key first keeps it.
    if (runPageShortcut(event)) return;
    if (foreign(event, ON_MAC)) return;

    if (event.key === "Escape" && !event.defaultPrevented && !typing(event) && compareView.showing(commit.oid)) {
      event.preventDefault();
      commit.showDetails();
      return;
    }

    // F6 walks the panels. Ctrl+Tab is left to the window: the menu agent owns the
    // accelerators, and browsers and hosts both claim that pair (issue 15). A diff with the
    // focus has already taken F6 for its next change, in the capture phase (11 §7).
    if (event.key === "F6") {
      if (event.defaultPrevented) return;
      event.preventDefault();
      focused = step(focused, (panel) => layout.visible(panel), event.shiftKey ? -1 : 1);
      return;
    }

    // Discard is Ctrl+Z in Files alone; everywhere else Ctrl+Z is the field's undo (11 §4).
    if (primary(event, ON_MAC) && !event.shiftKey && !event.altKey && event.code === "KeyZ") {
      if (focused === "files" && !typing(event)) {
        event.preventDefault();
        void discardFromToolbar(targetsOf("discard", toolbarFacts));
      }
      return;
    }
  }

  /** What Cancel goes back to. Taken when the dialog opens, not when it closes: by the
      time it closes, everything has already been applied and saved (R-122). */
  let settingsAtOpen = $state.raw<Settings | null>(null);
  let toolbarAtOpen: readonly string[] = [];
  let keymapAtOpen: import("$lib/keymap").Keymap = {};
  /** The page Preferences opens on: right-click on the toolbar lands on Toolbar. */
  let settingsStart = $state<string | undefined>(undefined);

  const openSettings = preferencesOpener(
    async () => SettingsPanel ?? (await import("$components/layout/SettingsPanel.svelte")).default,
    () => settingsOpen || modals.any,
    (panel, page) => {
      SettingsPanel = panel;
      settingsAtOpen = { ...settings.current };
      toolbarAtOpen = toolbar.layout;
      keymapAtOpen = { ...settings.keymap };
      settingsStart = page;
      settingsOpen = true;
    },
    err => errors.report(err, "Could not open Preferences"),
  );

  async function revertSettings() {
    const before = settingsAtOpen;
    settingsOpen = false;
    await toolbar.setLayout(toolbarAtOpen);
    const git = settings.current.gitPath;
    await applySettings(before ?? settings.current, keymapAtOpen);
    if (before && before.gitPath !== git) await switchGit(before.gitPath);
  }

  /** Preferences ▸ Git executable while Cogit runs: the backend probes it and refuses one
      that does not work, keeping the git in use; what was read from the old git (version in
      About, LFS, the missing / too-old check) is read again. */
  async function switchGit(path: string) {
    try {
      await useGit(path);
    } catch (err) {
      errors.report(err, "Could not switch to that Git");
      return;
    }
    // Saved only now that it is accepted; Preferences never saves the field itself.
    if (settings.current.gitPath !== path) await settings.set("gitPath", path);
    void gitMissing.check(path);
    void remoteOps.detectLfs();
    void getAppInfo()
      .then((result) => (info = result))
      .catch((err) => errors.report(err, "Could not read the application info"));
  }

  const preferencesHost: ApplyHost = {
    current: () => settings.current,
    apply: (next) => settings.apply(next),
    keymap: () => settings.keymap,
    setKeymap: (keymap) => settings.setKeymap(keymap),
    rebuiltMenu: () => pushMenuState(true),
    repo: () => repository.current?.repo ?? null,
    diff,
  };

  function applySettings(next: Settings, keymap: import("$lib/keymap").Keymap) {
    return applyPreferences(next, keymap, preferencesHost);
  }

  // The watcher is the only way Cogit learns about work done in a terminal alongside it.
  // One `git commit` arrives as four events, so they are collected and answered once, and
  // never while the answer to the last burst is still reading.
  const SETTLE_MS = 120;
  // A stream that never pauses for SETTLE_MS is still answered this often.
  const MAX_WAIT_MS = 1_000;
  const diskPasses = new DiskPasses(
    SETTLE_MS,
    MAX_WAIT_MS,
    (kinds, arrived) => applyDiskChanges(kinds, arrived),
    (err) => errors.report(err, "Could not refresh after a change on disk"),
  );

  function onDiskChange(change: import("$lib/ipc").RepoChanged) {
    if (change.kind === "refs") {
      const moved = repository.openRepos.find((entry) => entry.repo.valueOf() === change.repo.valueOf());
      if (moved) repoPulse.refsMoved(moved.root);
    }
    const id = repository.current?.repo;
    if (!id || id.valueOf() !== change.repo.valueOf()) {
      const left = repository.openRepos.find((entry) => entry.repo.valueOf() === change.repo.valueOf());
      if (left) repoPulse.changed(left.root);
      return;
    }
    if (change.kind !== "hooks") stale = markStale(stale, change.kind);
    diskPasses.add(change.kind);
  }

  let startingBackends = $state<string[]>([]);
  const agentRestarts = new Map<string, number>();

  const reconnecting = new Map<string, symbol>();
  let disconnected = $state.raw<ReadonlySet<string>>(new Set());

  async function reconnectHost(host: string) {
    const key = backendKey(host);
    if (reconnecting.has(key)) return;
    const attempt = Symbol();
    reconnecting.set(key, attempt);
    const wsl = host.startsWith("WSL: ");
    try {
      await retryHost(async () => {
        if (reconnecting.get(key) !== attempt) return;
        const entries = repository.openRepos;
        const active = repository.current;
        const affected = active && !entries.some((entry) => entry.repo === active.repo) ? [...entries, active] : entries;
        const labels = (await backendLabels(affected.map((entry) => entry.root))).map(backendKey);
        if (wsl && !labels.includes(key)) {
          const roots = repoList.list.closed;
          const hosts = await backendLabels(roots);
          const root = roots[hosts.map(backendKey).indexOf(key)];
          if (root && [...disconnected].some((label) => backendKey(label) === key)) await submoduleOutline(root);
          return;
        }
        for (const [index, entry] of affected.entries()) {
          if (labels[index] !== key) continue;
          if (!repository.openRepos.some((open) => open.repo === entry.repo) && repository.current?.repo !== entry.repo) continue;
          await rereadRepository(entry.repo, true);
        }
        const shown = repository.current?.repo;
        if (shown && affected.some((entry, index) => entry.repo === shown && labels[index] === key)) {
          for (const kind of EVERYTHING) diskPasses.add(kind);
        }
      }, wsl ? WSL_RETRY_MS : undefined);
    } catch (err) {
      notices.report(err, `Could not reconnect to ${host}. Refresh (F5) to retry.`);
    } finally {
      if (reconnecting.get(key) === attempt) reconnecting.delete(key);
    }
  }

  function onBackendChanged(event: import("$lib/ipc").BackendChanged) {
    startingBackends = trackStarting(startingBackends, event);
    disconnected = trackDisconnected(disconnected, event);
    if (event.host.startsWith("WSL: ")) {
      if (event.state.state === "started") reconnecting.delete(backendKey(event.host));
      if (event.state.state === "failed" || event.state.state === "lost") void reconnectHost(event.host);
    }
    if (event.state.state !== "lost") return;
    if (sshHost(event.host)) {
      void reconnectHost(event.host);
      return;
    }
    const now = Date.now();
    if (restartsLost(agentRestarts, event.host, now)) {
      agentRestarts.set(event.host, now);
      setTimeout(() => {
        for (const kind of EVERYTHING) diskPasses.add(kind);
      }, 1000);
      return;
    }
    notices.report(
      { kind: "unavailable", data: `${event.state.reason}
It was restarted less than a minute ago. Refresh (F5) starts it again.` },
      `Cogit lost its agent in ${event.host}`,
    );
  }

  function onWatchLimited(event: import("$lib/ipc").WatchLimited) {
    notices.inform(
      "Working Tree Not Watched",
      `Changes made outside Cogit appear only after a refresh (F5). On Linux this is usually the inotify limit: raise fs.inotify.max_user_watches.

${event.error}`,
    );
  }

  async function applyDiskChanges(
    kinds: ReadonlySet<import("$lib/ipc").ChangeKind>,
    arrived: () => ReadonlySet<import("$lib/ipc").ChangeKind>,
  ) {
    await runDiskPass(
      {
        repo: () => repository.current?.repo ?? null,
        epoch: () => repository.epoch,
        workingFiles: () => onWorkingTree,
        refreshRefs: () => repository.refreshRefs(),
        resetProtection: () => {
          protection = new Map();
          headness = new Map();
        },
        hooksOpen: () => hooks.open,
        refreshHooks: (id) => void hooks.refresh(id),
        loadWorktree: (id) => worktree.load(id, true),
        refreshWorktrees: (id) => void worktrees.refresh(id),
        // `refreshDiff` follows and reads the diff itself.
        afterMutation: (state, refsMoved) => afterMutation([], state, false, Promise.resolve(), refsMoved),
        refreshDiff: () => diff.refreshFromDisk(),
        reselectCommit: (id) => {
          if (commit.oid) void commit.select(id, commit.oid);
        },
        loadGraph: (id) => graph.load(id, graph.query),
        // What changed again while the pass read stays marked for the pass after it.
        freshened: (panels) => (stale = freshen(stale, panels, arrived())),
        report: (line) => trace("disk", line),
      },
      kinds,
    );
  }

  function filterGraph(query: import("$lib/ipc").CommitQuery) {
    const id = repository.current?.repo;
    if (!id) return;
    // A commit picked among the matches stays picked, and the whole history opens at it.
    const keep = isEmptyQuery(query) && !isEmptyQuery(graph.query) ? commit.oid : null;
    if (!keep) {
      commit.clear();
      diff.clear();
    }
    void graph.load(id, query, keep ?? undefined);
  }

  async function stage(paths: string[]) {
    await mutate((id) => worktree.stage(id, paths), paths, true);
  }

  async function unstage(paths: string[]) {
    await mutate((id) => worktree.unstage(id, paths), paths, true);
  }

  async function ignore(paths: string[]) {
    await mutate((id) => addToGitignore(id, paths), paths);
  }

  async function ignoreLocally(paths: string[]) {
    await mutate((id) => addToExclude(id, paths), paths);
  }

  async function whyIgnored(paths: string[]) {
    const id = repository.current?.repo;
    if (!id) return;
    try {
      const rules = await ignoreRules(id, paths);
      const lines = rules.map((rule) =>
        rule.source ? `${rule.path}: ${rule.source}:${rule.line}: ${rule.pattern}` : `${rule.path}: not ignored`,
      );
      notices.inform("Why Ignored", lines.join("\n"));
    } catch (err) {
      errors.report(err, "Could not check the ignore rules");
    }
  }

  function discardQuestion(paths: string[]) {
    const what = paths.length === 1 ? paths[0] : `${paths.length} files`;
    const modules = paths.filter((path) => rowFile(path).mode === "submodule");
    if (modules.length === 0) return `Discard the changes in ${what}? Undo can bring them back.`;
    const named = modules.length === 1 ? `Submodule ${modules[0]}` : `${modules.length} submodules`;
    return `Discard the changes in ${what}? ${named} will be reset to the commit this repository records; Undo cannot move it back.`;
  }

  async function discard(paths: string[]) {
    const id = repository.current?.repo;
    if (!id) return;
    const confirmed = await confirmation.ask({
      title: "Discard",
      message: listedMessage(discardQuestion(paths), paths),
      confirm: "Discard",
      warning: true,
    });
    if (!confirmed || repository.current?.repo !== id) return;
    await mutate((repo) => worktree.discard(repo, paths), paths, true, id);
  }

  /** Toolbar Discard asks in the app's own modal, focus on Cancel (R-255). */
  async function discardFromToolbar(paths: string[]) {
    const id = repository.current?.repo;
    if (!id || paths.length === 0) return;
    const go = await confirmation.ask({
      title: "Discard Changes",
      message: discardQuestion(paths),
      confirm: "Discard",
      warning: true,
    });
    if (go && repository.current?.repo === id) await mutate((repo) => worktree.discard(repo, paths), paths, true, id);
  }

  /** To the Recycle Bin, from the menu and the list's own Delete button alike (#40). */
  async function deleteFromDisk(paths: string[]) {
    const id = repository.current?.repo;
    if (!id || paths.length === 0) return;
    const what = paths.length === 1 ? paths[0] : `${paths.length} files`;
    const bin = `the ${binName(OS)}`;
    const confirmed = await confirmation.ask({
      title: "Delete",
      message: listedMessage(`Move ${what} to ${bin}?`, paths),
      confirm: "Delete",
      warning: true,
    });
    if (!confirmed || repository.current?.repo !== id) return;
    await mutate((repo) => fileMenus.moveToTrash(repo, paths), paths, false, id);
  }

  /** False when nothing was committed: the box keeps the message for another try. */
  async function commitStaged(message: string, amend: boolean, noVerify: boolean): Promise<boolean> {
    const id = repository.current?.repo;
    // An empty list would commit every staged file, the hidden ones included.
    if (!id || scope.empty) return false;

    if (amend && (await publishedOrAssume(isPublished(id, "HEAD")))) {
      const go = await confirmation.ask({
        title: "Amend a Published Commit",
        message:
          "This commit is already on a remote. Amending it gives it a new id, so the branch " +
          "will need a force-push and anyone who pulled it will have to reset. Continue?",
        confirm: "Amend",
        warning: true,
      });
      if (!go) return false;
    }

    if (scope.empty) return false;
    if (scope.paths) {
      const confirmed = await confirmation.ask({
        title: "Commit What You See",
        message: `${
          scope.paths.length === 1
            ? `Commit only ${scope.paths[0]}?`
            : listedMessage(`Commit only these ${scope.paths.length} files?`, scope.paths)
        }\n\n${scope.warning}.`,
        confirm: "Commit",
        warning: true,
      });
      if (!confirmed) return false;
    }
    const epoch = repository.epoch;
    const startedIn = repository.current?.root ?? "";
    if (!noVerify) await announceHooks(id, "commit");
    try {
      await worktree.commit(id, message, amend, noVerify, scope.paths ?? []);
    } catch (err) {
      // A hook's refusal: the message stays in the box for another try.
      errors.report(err, commitFailureTitle(startedIn, repository.current?.root));
      return false;
    } finally {
      runningHooks = undefined;
    }
    if (repository.epoch !== epoch) return true;
    diff.clear();
    await repository.refreshRefs();
    await afterMutation();
    void graph.load(id, graph.query);
    return true;
  }

  /** The Commit window committed: what this window's own commit reloads, but the message.
      The file list too: here no `worktree.commit` read it back, so it kept the staged files. */
  async function afterCommitElsewhere(id: RepoId) {
    diff.clear();
    await repository.refreshRefs();
    await afterWorkingTreeChange();
    void graph.load(id, graph.query);
  }

  /** A fetch moves only remote-tracking refs: the refs and the graph are read again, the
      selected commit and the open diff stay. Which commits are published may have changed. */
  async function afterFetch(worked: RepoId) {
    const id = repository.current?.repo;
    if (!id || worked !== id) return;
    const epoch = repository.epoch;
    protection = new Map();
    headness = new Map();
    await repository.refreshRefs();
    if (repository.epoch !== epoch) return;
    await afterMutation();
    if (repository.epoch !== epoch) return;
    void graph.load(id, graph.query);
  }

  /** Repository ▸ Sparse Checkout (F-955): the working tree changes as on a checkout. */
  async function applySparse(id: RepoId, change: SparseChange) {
    sparseOpen = false;
    try {
      await sparseApply(id, change);
    } catch (err) {
      errors.report(err, "Could not change the sparse checkout");
    }
    await afterRefChange(id);
    // The row's "sparse" mark is read with the list.
    void repository.refreshList().catch((err) => errors.report(err, "Could not read the repository list"));
  }

  /** `worked` is the repository the change was made in; once the panels show another,
      reloading them would clear that one's selection and diff for nothing. */
  async function afterRefChange(worked: RepoId) {
    const id = repository.current?.repo;
    if (!id || worked !== id) return;
    const epoch = repository.epoch;
    commit.clear();
    diff.clear();
    await repository.refreshRefs();
    if (repository.epoch !== epoch) return;
    void graph.load(id, graph.query);
    const state = await worktree.load(id, true);
    if (repository.epoch !== epoch) return;
    await afterMutation([], state);
  }

  let refTreeBefore: Omit<RefTreeInput, "collapsed" | "filter"> | null = null;
  const refTreeData = $derived((refTreeBefore = keptIfSameFields(refTreeBefore, {
    head: repo?.head,
    branches: repo?.branches ?? [],
    tags: repo?.tags ?? [],
    stashes: stashes.entries,
    lost: recovery.lost,
    others: refs.others,
    showPseudoRefs: settings.current.refsShowPseudoRefs,
    remoteUrls: refs.urls,
    remotes: network.remotes,
    tagSeparator: repo?.tagGroupSeparator,
  })));
  const treeTags = $derived(refTreeData.tags);
  const tagSeparator = $derived(refTreeData.tagSeparator);
  const defaultTags = $derived(defaultTagOrder(treeTags, tagSeparator));
  const refTreeBase = $derived({ ...refTreeData, defaultTags });
  const refTreeInput = $derived({ ...refTreeBase, collapsed: refs.collapsed, filter: refFilter });

  // A heading that arrives after the open — stashes, lost commits — arrives folded (R-154).
  $effect(() => {
    const nodes = buildRefTree({ ...refTreeBase, collapsed: new Set(), filter: "" });
    untrack(() => refs.know(nodes));
  });

  /** Ticking a box changes which tips the walk starts from, so the graph is rebuilt.
      The ticks live on the graph store, so a later search keeps them. */
  async function reloadGraph() {
    const id = repo?.repo;
    if (!id) return;
    const watch = measure("reload-graph");
    const nodes = buildRefTree({ ...refTreeInput, filter: "", collapsed: new Set() });
    const ticked = settings.current.graphIncludeTracked
      ? withTracked(refs.visible, repo?.branches ?? [])
      : refs.visible;
    graph.visibleRefs = visibleTips(nodes, ticked);
    await graph.load(id, graph.query);
    watch.stop(`${graph.walkedTotal} commits`);
  }

  // Include Tracked Remote Branches changes the tips the walk starts from (F-561).
  let trackedWalked = untrack(() => settings.current.graphIncludeTracked);
  $effect(() => {
    const on = settings.current.graphIncludeTracked;
    if (on === trackedWalked) return;
    trackedWalked = on;
    untrack(() => void reloadGraph());
  });

  /** A click on the text selects the ref and centres the graph on its tip. A stash is not
      a commit the user chose, so it takes over the Files panel instead (T5.2). */
  function selectRef(node: RefNode) {
    const id = repo?.repo;
    if (!id) return;

    if (node.kind === "stash") {
      commit.clear();
      diff.clear();
      void stashView.select(id, Number(node.id.slice("stash:".length)));
      return;
    }

    stashView.clear();
    if (!node.oid) return;
    void commit.select(id, node.oid);
    void revealRef(node.oid, {
      inWalk: async (oid) => (await graph.indexOf(oid)) !== null,
      reveal: (oid) => graph.requestReveal(oid),
    });
  }

  /** One side of a stash part against the commit it was taken from. */
  async function openStashDiff(part: "worktree" | "index" | "untracked", path: string) {
    const id = repo?.repo;
    const spec = stashView.spec(part);
    if (!id || !spec || !(await conflicts.leave()) || repo?.repo !== id) return;
    void diff.load(id, spec, path);
  }

  /** The merge on screen gives way to any other file, asking first if sides are picked. */
  async function openCompareDiff(path: string) {
    if (await conflicts.leave()) compareView.open(path);
  }

  /** A double click in Branches (item 40): HEAD does nothing, a folder folds in the tree. */
  function activateRef(node: RefNode) {
    const action = refActivation(node);
    if (action === "checkout") refActions?.checkOutNode(node);
    else if (action === "apply-stash") refActions?.applyStashNode(node);
    else if (action === "recover") {
      const found = recovery.lost.find((row) => row.oid === node.oid);
      if (found) void recoverCommit(found);
    }
  }

  /** The Checkout dialog's choice (item 40), with the question about a worktree that has
      the branch and the offer to stash what is in the way (`lib/checkout-flow.ts`). */
  function treeRev(target: import("$lib/ipc").CheckoutTarget): string {
    switch (target.kind) {
      case "branch":
        return target.name;
      case "commit":
        return target.oid;
      case "newBranch":
        return target.start;
      case "fastForward":
        return target.to;
    }
  }

  async function checkOut(request: CheckoutRequest) {
    const id = repository.current?.repo;
    if (!id) return;
    await runCheckout(request, {
      elsewhere: (branch) => heldElsewhere(id, branch),
      checkout: (target) => checkout(id, target),
      allowModules: async (target) => !settings.current.warnModules ||
        !(await checkoutChangesModules(id, treeRev(target))) ||
        confirmation.ask({ title: "Submodule Configuration Changes", message: "This checkout changes .gitmodules and submodule.recurse is enabled. Continue?", confirm: "Check Out", warning: true }),
      unportable: (target) => unportablePaths(id, treeRev(target)),
      confirm: (message) => confirmation.ask({ title: "Unsupported File Names", message, confirm: "Check Out", warning: true }),
      ask: (question) => autostashDialog.ask(question),
      autostash: (target, message, drop) => runSwitchWithAutostash(id, target, message, drop),
      report: (err, title) => errors.report(err, title),
      inform: (title, body) => notices.inform(title, body),
      after: () => afterRefChange(id),
    });
  }

  /** True when another worktree has the branch: the user was asked about that one instead. */
  async function heldElsewhere(id: RepoId, branch: string): Promise<boolean> {
    const elsewhere = await worktrees.holding(id, branch);
    if (!elsewhere || elsewhere.missing) return false;
    const go = await confirmation.ask({
      title: "Branch Is in Another Worktree",
      message: `${branch} is checked out in the worktree at ${elsewhere.path}. Switch to it?`,
      confirm: "Switch",
    });
    // A worktree of this repository opens in the panels, as a double-click in Worktrees
    // does; activating its folder made it a repository of its own in the list (R-184).
    const row = worktrees.entries.find((entry) => entry.path === elsewhere.path);
    if (go && repository.current?.repo === id) {
      if (row || activeDesktopBlock) await openWorktreeRow(row ?? elsewhere, id);
      else await activate(elsewhere.path);
    }
    return true;
  }

  async function undo() {
    const id = repository.current?.repo;
    if (!id) return;
    let undone;
    try {
      undone = await safety.undoShown(id);
    } catch (err) {
      errors.report(err, "Could not undo");
      await afterRefChange(id);
      return;
    }
    if (undone) await afterRefChange(id);
  }

  async function showBlame() {
    const id = repository.current?.repo;
    const path = diff.path;
    if (!id || !path) return;
    await openBlame(id, path, commit.oid ?? "HEAD").catch((err) =>
      errors.report(err, "Could not open blame"),
    );
  }

  async function stageLines(keys: ReadonlySet<string>, reverse: boolean) {
    const path = diff.shownPath;
    if (!path) return;
    await mutate(() => diff.stageLines(keys, reverse), [path]);
  }

  async function refreshSubmodule(row: import("$lib/module-tree").ModuleRow) {
    const init = row.module.state === "notInitialised";
    // A nested module is updated by the repository that owns it, which is the submodule
    // above it in the tree, not the one at the top.
    const owner =
      row.parent === "" ? submodules.owner : ((await openedModule(row.parent))?.repo ?? null);
    if (!owner) return;
    await submodules.update(owner, row.path, init).catch((err) => errors.report(err, "Could not update the submodule"));
    await afterWorkingTreeChange();
  }

  /** Opens a submodule in the panels without listing it as a repository of its own
      (doc/12-risks.md, R-109). The tree keeps showing it where it is, and the tree is
      the one thing not forgotten, because it is what the click came from. */
  /** The submodule whose open is under way, by key: the clicks of a double-click. */
  let moduleOpening: string | null = null;
  /** The same for a submodule of a repository the panels do not own, by root and key. */
  let foreignOpening: string | null = null;

  async function openModule(row: import("$lib/module-tree").ModuleRow, foreign: import("$lib/ipc").RepoSummary | null = null) {
    const epoch = repository.epoch;
    const offer = async () => {
      if (!foreign) return offerInitialise(row.key);
      if (await askInitialize(row.key) && repository.epoch === epoch) await updateForeignModule(foreign.root, row, true);
    };
    const step = moduleClick(row.module.state, {
      key: row.key,
      // A worktree of the submodule opened from Worktrees leaves `open` as it was.
      shown: !foreign && worktrees.ownerRoot === null ? submodules.open : null,
      opening: foreign ? null : moduleOpening,
    });
    if (step === "offer") {
      await offer();
      return;
    }
    if (step === "stay") return;
    moduleOpening = row.key;
    try {
      const opened = await openedModule(row.key, foreign?.repo ?? submodules.owner, offer);
      // Clicked somewhere else meanwhile: taking the submodule now would overtake that.
      if (!opened || repository.epoch !== epoch) return;
      await submodules.enter(foreign, row.key, leaveEditors, async () => {
        if (foreign) repository.keep(foreign);

        // Everything except the tree: it belongs to the repository in the list, and the click
        // came from it (doc/12-risks.md, R-129).
        forgetPanelsKeepingTheTree();
        worktrees.ownerRoot = null;
        if (submodules.ownerRoot !== null) moduleMemory.openModule(moduleRoot(submodules.ownerRoot, row.key));
        repository.keep();
        repository.adopt(opened);
        if (health.checkedRepo !== submodules.owner) {
          const owner = repository.openRepos.find(entry => entry.repo === submodules.owner);
          checkHealth(owner ?? opened);
        }
        refs.adopt(opened.root, buildRefTree({ ...refTreeInput, filter: "", collapsed: new Set() }));
        void reloadGraph();
        void refs.loadUrls(opened.repo);
        void worktrees.refresh(opened.repo);
        await afterMutation();
      });
    } finally {
      if (moduleOpening === row.key) moduleOpening = null;
    }
  }

  /** A submodule of a listed repository the panels do not own, open or closed (R-352): the
      repository is opened without taking the panels, its tree becomes the full one, and
      the submodule takes the panels. Clicking the repository afterwards comes back to it. */
  async function openForeignModule(root: string, row: import("$lib/module-tree").ModuleRow) {
    const target = `${root}\n${row.key}`;
    if (foreignOpening === target) return;
    foreignOpening = target;
    try {
      const epoch = repository.epoch;
      let owner: import("$lib/ipc").RepoSummary;
      try {
        owner = await openRepository(root);
      } catch (err) {
        errors.report(err, "Could not open the repository");
        return;
      }
      if (repository.epoch !== epoch) return;
      await openModule(row, owner);
      void repository.refreshList();
    } finally {
      if (foreignOpening === target) foreignOpening = null;
    }
  }

  /** A closed row of Repositories: opened once, however many clicks arrive meanwhile. */
  function reopen(root: string) {
    const phase = repository.phase;
    if (reopenClick(root, phase.kind === "opening" ? phase.root : null) === "open") void activate(root);
  }

  /** Update of a submodule in the light tree of a repository the panels do not own: its
      repository opens into the list, the panels and the tree they own stay as they are. */
  async function updateForeignModule(top: string, row: import("$lib/module-tree").ModuleRow, init: boolean) {
    try {
      const owner = await openRepository(top);
      // A nested module is updated by the submodule above it.
      const parent = row.parent === "" ? owner.repo : (await openSubmodule(owner.repo, row.parent)).repo;
      await updateSubmodule(parent, row.path, init);
    } catch (err) {
      errors.report(err, "Could not update the submodule");
    }
    moduleForest.forget(top);
    void repository.refreshList().catch((err) => errors.report(err, "Could not read the repository list"));
  }

  /** From the Diff panel, where a submodule that was never checked out says so. */
  async function initSubmoduleAt(path: string) {
    await mutate((id) => submodules.update(id, path, true));
  }

  /** The repository behind a node of the submodule tree, opened but not listed. The key
      is from the tree's owner, not from whichever submodule the panels show: that mix-up
      is what made every submodule after the first one fail (R-149). */
  async function openedModule(key: string, owner = submodules.owner, offer = () => offerInitialise(key)) {
    if (!owner) return null;
    try {
      return await openSubmodule(owner, key);
    } catch (err) {
      const detail = (err as { detail?: import("$lib/ipc").GitError }).detail;
      if (detail?.kind === "moduleUnavailable" && detail.data.reason === "notInitialised") {
        await offer();
        return null;
      }
      errors.report(err, "Could not open the submodule");
      return null;
    }
  }

  const healthActions = new HealthActions({
    current: () => repository.current,
    report: (err, title) => errors.report(err, title),
    inform: (title, body) => notices.inform(title, body),
    success: (message) => successToast.show(message),
    async refresh(owner, affected, action) {
      if (action === FETCH_MODULES && submodules.owner === owner) await submodules.refresh();
      const shown = repository.current?.repo;
      if (shown === undefined || !affected.includes(shown)) return;
      if (action === RUN_GC) await Promise.all([stashes.refresh(shown), recovery.refresh(shown), safety.refresh()]);
      else if (action === PRUNE_WORKTREES) await worktrees.refresh(shown);
    },
  });

  function runNoticeAction(action: import("$lib/health").HealthAction) {
    if (action.id !== FIX_GIT) return void healthActions.run(action);
    const problem = notices.current;
    if (problem) gitMissing.reopen(gitReasonOf(problem.body), () => notices.withdraw(problem.title, problem.body));
  }

  /** Never changes the repository unasked: the answer is a question (R-149). */
  const askInitialize = (key: string) =>
      confirmation.ask({
        title: "Submodule is not initialized",
        message: `Submodule ${key} is not initialized. Initialize and check it out now?`,
        confirm: "Initialize",
      });
  const initialiser = new ModuleInitialiser({
    owner: () => submodules.owner,
    ask: askInitialize,
    update: async (key) => {
      const row = submodules.rows.find((entry) => entry.key === key);
      if (row) await refreshSubmodule(row);
    },
  });

  function offerInitialise(key: string) {
    if (!submodules.rows.some((entry) => entry.key === key)) return Promise.resolve();
    return initialiser.offer(key);
  }

  async function recoverCommit(lost: import("$lib/ipc").CommitRow) {
    const id = repository.current?.repo;
    if (!id) return;
    const name = await prompt.ask({
      title: "Recover Commit",
      refName: true,
      label: "Branch name for the recovered commit",
      value: "recovered",
      confirm: "Create Branch",
      validate: (value) => branchNameProblem(value, repository.localBranches.map((entry) => entry.name)),
    });
    if (!name) return;
    try {
      await createBranch(id, name, lost.oid, false);
    } catch (err) {
      errors.report(err, "Could not recover the commit");
      return;
    }
    await afterRefChange(id);
  }

  /** Toolbar Merge and Rebase act on the selection in Graph or Branches (task #31). */
  async function mergeSelected() {
    const id = repository.current?.repo;
    const oid = commit.oid;
    if (!id || !oid) return;
    const source = refAt(oid, repo?.branches ?? [], repo?.tags ?? []);
    const way = await askMerge(id, source, repository.localBranches.find((branch) => branch.isHead)?.name ?? "HEAD");
    if (!way) return;
    try {
      await mergeInto(id, { source, noFastForward: way.noFastForward, squash: false, message: null }, settings.current.autoStash);
    } catch (err) {
      errors.report(err, "Could not merge");
    }
    await afterRefChange(id);
  }

  async function rebaseSelected() {
    const id = repository.current?.repo;
    const oid = commit.oid;
    if (!id || !oid) return;
    try {
      await rebaseOnto(id, { onto: refAt(oid, repo?.branches ?? [], repo?.tags ?? []), autostash: settings.current.rebaseAutoStash });
    } catch (err) {
      errors.report(err, "Could not rebase");
    }
    await afterRefChange(id);
  }

  /** ORIG_HEAD is where the last merge, rebase or reset started: a different action from the
      journal's Undo, which reverses what Cogit itself recorded. */
  async function undoLastRewrite() {
    const id = repository.current?.repo;
    if (!id) return;
    try {
      const question = undoRewriteQuestion(await undoRewriteInfo(id));
      if ("refused" in question) {
        await confirmation.ask({ title: "Undo Last Merge / Rebase / Reset", message: question.refused, confirm: "OK" });
        return;
      }
      const go = await confirmation.ask({
        title: "Undo Last Merge / Rebase / Reset",
        message: question.message,
        confirm: "Undo",
        warning: question.warning,
      });
      if (!go) return;
      await undoRewrite(id);
    } catch (err) {
      errors.report(err, "Could not undo the last merge, rebase or reset");
    }
    await afterRefChange(id);
  }

  /** git range-diff ORIG_HEAD...HEAD: each commit before a rebase or amend next to what it became (E1). */
  async function showRangeDiff() {
    const id = repository.current?.repo;
    if (!id) return;
    try {
      output.show(await rangeDiff(id, "ORIG_HEAD", "HEAD"));
    } catch (err) {
      errors.report(err, "Could not compare before and after the rewrite");
    }
  }

  let runningHooks = $state<string | undefined>(undefined);

  /** Named in the footer while the step runs; git itself writes their output to the journal. */
  async function announceHooks(id: import("$lib/ipc").RepoId, stage: "commit" | "push") {
    const overview = await listHooks(id).catch(() => null);
    runningHooks = hooksNote(pendingHooks(overview, stage));
  }

  /** The Stash dialog: a name and Stash All, + Keep Index or + Keep Working Tree (#29). */
  async function stashAll() {
    if (diffEdit.saveShortcut()) return;
    const id = repository.current?.repo;
    if (!id) return;
    const choice = await stashDialog.create();
    if (choice === null) return;
    await stashes
      .save(id, choice)
      .then(() => afterRefChange(id))
      .catch((err) => errors.report(err, "Could not stash"));
  }

  /** Everything, no dialog, Git's own message. */
  async function quickStashAll() {
    const id = repository.current?.repo;
    if (!id) return;
    await stashes
      .save(id, { mode: "all", message: "" })
      .then(() => afterRefChange(id))
      .catch((err) => errors.report(err, "Could not stash"));
  }

  /** Only these files; everything else stays in the working tree (T5.3). With `confirm`,
      the list is shown first. The toolbar and the file menu both come here (#29). */
  async function stashPaths(paths: string[], confirm = true) {
    const id = repository.current?.repo;
    if (!id || paths.length === 0) return;
    const message = confirm ? await stashDialog.selection(paths) : "";
    if (message === null) return;
    await stashSelection(id, paths, message)
      .then(() => afterRefChange(id))
      .catch((err) => errors.report(err, "Could not stash"));
  }

  function stashSelected(confirm = true) {
    return stashPaths(targetsOf("stash-selection", toolbarFacts), confirm);
  }

  /** Toolbar Apply Stash (#30). A conflicted apply still changed the working tree, so the
      panels reload either way; Git's output reaches the notification window. */
  async function applyNewestStash() {
    const id = repository.current?.repo;
    const newest = stashes.entries.find((entry) => entry.index === 0);
    if (!id || !newest) return;
    await stashes
      .apply(id, newest.oid, false)
      .catch((err) => errors.report(err, "Could not apply stash@{0}"));
    await afterRefChange(id);
  }

  const bannerAction = new BannerActionGuard();

  function runBannerAction(action: BannerAction) {
    return bannerAction.run(() => applyBannerAction(action)).catch(err => errors.report(err, "Could not refresh the repository"));
  }

  async function applyBannerAction(action: BannerAction) {
    if (bisectActions?.claims(action)) return bisectActions.banner(action);
    const id = repository.current?.repo;
    const state = repository.current?.state;
    if (!id || !state) return;
    const question = bannerQuestion(action, state);
    if (question && !(await confirmation.ask(question))) return;
    if (repository.current?.repo !== id) return;
    try {
      if (action === "abort") await abortOperation(id);
      if (action === "continue") await continueOperation(id);
      if (action === "skip") await skipOperation(id);
      if (action === "deleteLock") await removeIndexLock(id);
      if (action === "createBranch") {
        const name = await prompt.ask({
          title: "Create Branch",
          refName: true,
          label: "Name for the new branch at this commit",
          confirm: "Create Branch",
          validate: (value) => branchNameProblem(value, repository.localBranches.map((entry) => entry.name)),
        });
        if (!name || repository.current?.repo !== id) return;
        await createBranch(id, name, null, true);
      }
    } catch (err) {
      errors.report(err, action === "createBranch" ? "Could not create the branch" : `Could not ${action}`);
      // A Continue or Skip that stopped on the next step's conflicts moved the operation on.
      if (action !== "continue" && action !== "skip") return;
    }
    await afterRefChange(id);
  }

  /** A working tree row's file: from Unstaged first, as the Files list shows it. An
      unchanged submodule is listed as a plain file; Repositories knows it. */
  function rowFile(path: string) {
    const row = [...worktree.unstaged, ...worktree.staged, ...worktree.found].find((file) => file.path === path);
    const known = submodules.children.get(submodules.open ?? "") ?? [];
    const module = isModulePath(path, [worktree.unstaged, worktree.staged]) || known.some((each) => each.path === path);
    return { status: row?.status ?? "modified", mode: module ? ("submodule" as const) : (row?.mode ?? "plain") };
  }

  function rowPlace(path: string) {
    return {
      unstaged: worktree.unstaged.some((file) => file.path === path),
      headExists: repository.current?.head?.kind !== "unborn",
    };
  }

  function refusal(route: FileRoute): string | null {
    return route.kind === "refused" ? route.reason : null;
  }

  /** Where a row's Edit, double-click or Enter goes (`editRoute`, `openRoute`). */
  function follow(path: string, route: FileRoute) {
    const id = repository.current?.repo;
    if (!id) return;
    switch (route.kind) {
      case "editor":
        return void openEditorWindow(id, path).catch((err) => errors.report(err, "Could not open the editor"));
      case "compare":
        return void openComparison(id, path, route.spec);
      case "solver":
        return openSolverAt(path);
      case "module":
        return void openModuleAt(path);
      case "refused":
        return;
    }
  }

  /** Double-click or Enter on a Working Tree row: the side of the list it is in. */
  function openRow(path: string, side: "worktree" | "index", doubleClick: boolean) {
    const mode = doubleClick ? settings.current.fileDoubleClick : "open";
    const changed = mode === "stage" && (side === "index" ? worktree.staged : worktree.unstaged)
      .some((file) => file.path === path);
    const action = workingFileDoubleClick(rowFile(path), side, mode, changed);
    if (action.kind === "stage") return void stage([path]);
    if (action.kind === "unstage") return void unstage([path]);
    follow(path, action);
  }

  /** Double-click opens the file in its own window, which survives a webview reload. A
      submodule has no lines to compare: it opens, as its row in Repositories does (R-537). */
  function openInWindow(path: string, spec: import("$lib/ipc").DiffSpec | null) {
    const id = repository.current?.repo;
    // A conflicted file has three sides: it opens in the Conflict Solver, not in a diff.
    if (id && conflicts.paths.includes(path)) {
      openSolverAt(path);
      return;
    }
    if (!id || !spec) return;
    if (isModulePath(path, [worktree.unstaged, worktree.staged, commit.files, compareView.files])) {
      void openModuleAt(path);
      return;
    }
    void openComparison(id, path, spec);
  }

  async function openComparison(id: number, path: string, requested: import("$lib/ipc").DiffSpec, external = false, oldPath: string | null = null) {
    const { diffRules, diffExternalTool, diffExternalToolArgs, compareWorking } = settings.current;
    const { spec, oldPath: renamed } = comparisonRequest(requested, path, worktree, compareWorking, headOid !== null);
    const rule = await chooseTool(diffRules, path);
    if (rule === null || repository.current?.repo !== id) return;
    try {
      if (rule ? rule.kind === "builtin" : !external) {
        await openCompareWindow(compareUrl(id, path, spec), diffWindowTitle(path));
      } else {
        const args = rule?.kind === "viewer" ? (rule.args.includes("{file}") ? rule.args : rule.args + " {file}") : rule?.args ?? diffExternalToolArgs;
        if (rule?.kind === "viewer" && !rule.program.trim()) throw new Error("Choose a viewer program in Preferences.");
        await fileMenus.launchDiffTool(id, spec, path, oldPath ?? renamed, rule?.program ?? diffExternalTool, args);
      }
    } catch (err) {
      errors.report(err, "Could not open the comparison");
    }
  }

  /** The Conflict Solver for one file, a window of its own; `externalTool` also starts the
      merge tool in it. */
  function openSolverAt(path: string | undefined, externalTool = false) {
    const id = repository.current?.repo;
    if (!id || !path) return;
    void openSolverWindow(id, path, externalTool).catch((err) =>
      errors.report(err, "Could not open the Conflict Solver"),
    );
  }

  /** The submodule at `path` of the repository the panels show, opened in them. */
  async function openModuleAt(path: string) {
    const owner = submodules.owner;
    if (owner === null) return;
    const row = await findModuleRow(submodules.children, submodules.open, path, (parent) =>
      listSubmodules(owner, parent),
    ).catch((err) => {
      errors.report(err, "Could not open the submodule");
      return null;
    });
    if (row) await openModule(row);
  }

  // A compare window that was asked for a submodule hands it over and closes (R-537).
  $effect(() =>
    onOpenModule((request) => {
      if (repository.current?.repo.valueOf() === request.repo.valueOf()) void openModuleAt(request.path);
    }),
  );

  // Commit and Push hands the push here once committed: the toolbar's Push, then a refresh.
  $effect(() =>
    onPushHead((request) => {
      const overview = repository.openRepos.find((entry) => entry.repo.valueOf() === request.repo.valueOf());
      if (repository.current?.repo.valueOf() === request.repo.valueOf()) void networkActions?.run("push");
      else if (overview) void networkActions?.syncListed({ kind: "repository", root: overview.root, overview }, "push");
      else notices.inform("Nothing pushed", "Committed, but the repository is no longer open, so nothing was pushed.");
    }),
  );

  // A compare window staged, unstaged or discarded lines: read the lists again.
  $effect(() =>
    onTreeChange((change) => {
      if (repository.current?.repo.valueOf() === change.repo.valueOf()) {
        void afterWorkingTreeChange([change.path]);
      }
    }),
  );

  async function openDiff(path: string) {
    const id = repository.current?.repo;
    const oid = commit.oid;
    if (!id || !oid) return;
    const spec = { kind: "commitVsParent", oid } as const;
    if (diff.shows(spec, path)) return;
    if (!(await conflicts.leave()) || commit.oid !== oid) return;
    void diff.load(id, spec, path);
  }

  async function openStagedDiff(path: string) {
    const id = repository.current?.repo;
    if (!id) return;
    if (diff.shows({ kind: "indexVsHead" }, path)) return;
    if (!(await conflicts.leave()) || repository.current?.repo !== id) return;
    void diff.load(id, { kind: "indexVsHead" }, path);
  }

  async function openWorktreeDiff(path: string) {
    const id = repository.current?.repo;
    if (!id) return;
    // A conflicted file has three sides; a two-sided diff of it says nothing useful.
    if (conflicts.paths.includes(path)) {
      if (conflicts.path === path || !(await leaveEditors())) return;
      if (repository.current?.repo !== id) return;
      diff.clear();
      void conflicts.open(id, path);
      return;
    }
    // A second click is not a toggle: it would fight the double-click that opens a window (#7).
    if (diff.shows({ kind: "workTreeVsIndex" }, path)) return;
    if (!(await conflicts.leave()) || repository.current?.repo !== id) return;
    const watch = measure("open-diff");
    void diff.load(id, { kind: "workTreeVsIndex" }, path).then(() => watch.stop(path));
  }

  /** Clearing everything the old repository put on screen — except the submodule tree,
      which belongs to the repository in the list and outlives the panels (R-129). */
  function forgetPanelsKeepingTheTree(keepWorktrees = false) {
    commit.clear();
    commitTree.clear();
    diff.clear();
    worktree.clear();
    stashes.clear();
    network.clear();
    recovery.clear();
    conflicts.clear();
    stashView.clear();
    flow.clear();
    if (!keepWorktrees) worktrees.clear();
    refs.clear();
    compareView.clear();
    protection = new Map();
    headness = new Map();
    // A path or author filter names the last repository's history, not the next one's.
    graph.query = parseQuery("");
  }

  function forgetPanels() {
    forgetPanelsKeepingTheTree();
    submodules.clear();
  }

  /** The root of the repository now on screen, or null when this open lost to a newer
      one or failed. */
  async function activate(root: string): Promise<string | null> {
    const existing = repository.openRepos.find((entry) => entry.root === root);
    if (existing) return selectRepository(existing);
    return openInPanels(root);
  }

  async function openInPanels(root: string): Promise<string | null> {
    const story = `open:${root}`;
    trace(story, "activate: panels cleared");
    if (!(await leaveEditors())) return null;
    const shownBefore = repository.current?.repo;
    forgetPanels();
    worktrees.ownerRoot = null;
    const watch = measure("open-repository");
    const wasOpen = new Set(repository.openRepos.map((entry) => entry.root));
    if (!(await repository.open(root))) {
      trace(story, "activate: overtaken by a newer open, leaving the panels to it");
      return null;
    }
    const opened = repository.current;
    trace(story, `activate: repository.current is ${opened ? opened.name : "null"}`);
    if (opened) {
      refs.adopt(opened.root, buildRefTree({ ...refTreeInput, filter: "", collapsed: new Set() }));
      // One opened anew shows its submodules (R-546).
      if (!wasOpen.has(opened.root)) moduleMemory.opened(opened.root);
      const activation = submodules.own(opened.repo, opened.root);
      checkHealth(opened);
      session.setActive(opened.root);
      session.opened(opened.root);
      const graphShown = timed(story, "graph", () => reloadGraph());
      void refs.loadUrls(opened.repo);
      void worktrees.refresh(opened.repo);
      await tick();
      const files = worktree.load(opened.repo);
      await Promise.all([
        timed(story, "repository list", () => repository.refreshList()),
        timed(story, "everything else", async () => afterMutation([], await files, true, graphShown, true, activation)),
      ]);
      trace(story, "activate: done");
    } else {
      trace(story, "activate: nothing opened, graph cleared");
      graph.clear();
    }
    watch.stop(`${repository.current?.branches.length ?? 0} refs`);
    const shownNow = repository.current?.repo;
    if (shownNow !== undefined && shownNow === shownBefore && onWorkingTree) void worktree.load(shownNow, true);
    // A failed open leaves the previous repository on screen.
    return repository.error ? null : (repository.current?.root ?? null);
  }

  /** What the panels show, as a row of Repositories sees it. */
  function panelsNow(): import("$lib/repo-click").RepoClickState {
    const phase = repository.phase;
    return {
      shown: repository.current?.repo ?? null,
      opening: phase.kind === "opening" ? phase.root : null,
      moduleOwner: submodules.open !== null ? submodules.owner : null,
      worktreeOwner: worktrees.ownerRoot,
    };
  }

  /** A click in the Repositories list (#50): the one on screen reloads nothing, the owner
      of the submodule or worktree on screen comes back from what was kept, keeping its
      submodule tree, and only another repository goes through a full open. */
  async function selectRepository(entry: import("$lib/ipc").RepoOverview): Promise<string | null> {
    const step = repoClick(entry, { ...panelsNow(), kept: repository.kept(entry.root) });
    trace(`open:${entry.root}`, `repository click: ${step}`);
    if (step === "open") return openInPanels(entry.root);
    else if (step === "return") await comeBack(entry.root);
    return repository.current?.root === entry.root ? entry.root : null;
  }

  function checkHealth({ repo, root, name }: Pick<import("$lib/ipc").RepoSummary, "repo" | "root" | "name">) {
    void health.check(repo, root, name).catch(err => errors.report(err, "Could not check repository health"));
  }

  async function comeBack(root: string) {
    if (!(await leaveEditors())) return;
    const story = `open:${root}`;
    const ownTree = submodules.ownerRoot === root;
    if (ownTree) forgetPanelsKeepingTheTree();
    else forgetPanels();
    worktrees.ownerRoot = null;
    submodules.open = null;
    const watch = measure("switch-repository");
    if (!repository.switchTo(root)) {
      trace(story, "switch: nothing kept, opening");
      await openInPanels(root);
      return;
    }
    const opened = repository.current;
    if (!opened) return;
    worktree.restore(opened.repo);
    const epoch = repository.epoch;
    trace(story, "switch: showing what was kept, checking it");
    refs.adopt(opened.root, buildRefTree({ ...refTreeInput, filter: "", collapsed: new Set() }));
    const activation = ownTree ? undefined : submodules.own(opened.repo, opened.root);
    checkHealth(opened);
    session.setActive(opened.root);
    session.opened(opened.root);
    void refs.loadUrls(opened.repo);
    void worktrees.refresh(opened.repo);
    await repository.check(async () => {
      const graphShown = reloadGraph();
      await tick();
      const files = worktree.load(opened.repo);
      await repository.refreshRefs();
      if (repository.epoch !== epoch) return;
      const now = repository.current;
      if (now && !sameGraphRefs(opened, now)) void reloadGraph();
      const state = await files;
      if (repository.epoch !== epoch) return;
      await afterMutation([], state, true, graphShown, true, activation);
    });
    watch.stop(`${repository.current?.branches.length ?? 0} refs`);
    trace(story, "switch: done");
  }

  /** Restores a past version into the working tree; HEAD stays where it is. */
  async function rollbackFiles(paths: string[]) {
    const id = repository.current?.repo;
    const rev = commit.oid;
    if (!id || !rev) return;
    const what = paths.length > 0 ? paths.join(", ") : "every file";
    const go = await confirmation.ask({
      title: "Roll Back",
      message: `Restore ${what} as it was in ${shortOid(rev)}? The changes in the working tree are stashed first, so Undo can bring them back.`,
      confirm: "Roll Back",
      warning: true,
    });
    if (!go) return;
    await mutate((repo) => rollbackTo(repo, rev, paths), paths);
  }

  function oidOfDrag(item: DragPayload, commitOnly = false): string | undefined {
    if (item.kind === "commit") return item.id;
    if (item.kind === "tag") return repo?.tags.find((tag) => tag.name === item.id && (!commitOnly || tag.pointsToCommit))?.oid;
    const kind = item.kind === "branch" ? "local" : "remote";
    return repo?.branches.find((branch) => branch.kind === kind && branch.name === item.id)?.oid;
  }

  function onRefDrop(sourceText: string, targetText: string, x: number, y: number) {
    dragOver.target = null;
    const source = parseDrag(sourceText);
    const target = parseDrag(targetText);
    if (!source || !target) return;
    if (source.kind === "step" || target.kind === "step") {
      if (source.kind === "step" && target.kind === "step") moveStep(Number(source.id), Number(target.id));
      return;
    }
    const head = repository.localBranches.find((branch) => branch.isHead)?.name ?? null;
    const actions = dropActions(source, target, {
      head,
      oidOf: oidOfDrag,
      upstreamOf: (name) => repository.localBranches.find((branch) => branch.name === name)?.upstream ?? null,
    });
    if (source.kind === target.kind && source.id === target.id) return;
    dropMenu = { actions, source, target, x, y };
  }

  function moveStep(from: number, to: number) {
    const repoId = repository.current?.repo;
    const steps = progress ? movedSteps(progress.todo, from, to) : null;
    if (!repoId || !steps) return;
    void editRebaseTodo(repoId, steps)
      .catch((err) => errors.report(err, "Could not change the rebase plan"))
      .then(() => refreshProgress());
  }

  const DROP_FAILURE: Record<Exclude<DropActionId, "diff">, string> = {
    merge: "Could not merge",
    rebase: "Could not rebase",
    squash: "Could not squash",
    reorder: "Could not move the commit",
    setUpstream: "Could not set the upstream",
    moveBranch: "Could not move the branch",
    moveTag: "Could not move the tag",
    cherryPick: "Could not cherry-pick",
  };

  async function runDropAction(action: DropAction) {
    const menu = dropMenu;
    dropMenu = null;
    const id = repository.current?.repo;
    if (!id || !menu || action.disabled) return;

    if (action.id === "diff") {
      return showDropDiff(action.subject, action.object, reloadGraph, [menu.source, menu.target]);
    }

    if (action.id === "squash" || action.id === "reorder") {
      await replan(action, action.subject, action.object);
      return;
    }

    if (action.destructive) {
      const moves = action.id === "moveBranch" || action.id === "moveTag";
      const go = await confirmation.ask({
        title: moves ? "Move Reference" : "Rewrite History",
        message: moves
          ? `${action.title}? Commits only it pointed at are left without a name.`
          : `${action.title}. This rewrites history. Continue?`,
        confirm: moves ? "Move" : "Rewrite",
        warning: true,
      });
      if (!go) return;
    }

    const revision = (name: string) => localRevision(name, repo?.branches ?? [], repo?.tags ?? []);
    try {
      if (action.id === "merge") {
        const source = revision(action.subject);
        const way = await askMerge(id, source, action.object);
        if (!way) return;
        await mergeInto(id, { source, noFastForward: way.noFastForward, squash: false, message: null }, settings.current.autoStash);
      } else if (action.id === "rebase") {
        await rebaseOnto(id, { onto: revision(action.object), autostash: settings.current.rebaseAutoStash });
      } else if (action.id === "setUpstream") {
        await setUpstream(id, action.subject, action.object);
      } else if (action.id === "moveBranch") {
        await moveBranch(id, action.subject, action.object);
      } else if (action.id === "moveTag") {
        const message = await tagMessage(id, action.subject);
        await createTag(id, { name: action.subject, target: action.object, message, force: true });
      } else if (action.id === "cherryPick") {
        await cherryPick(id, [action.subject], settings.current.autoStash);
      }
    } catch (err) {
      errors.report(err, DROP_FAILURE[action.id]);
    }
    await afterRefChange(id);
  }

  /** Squash and reorder are both one interactive rebase with a two-line plan. */
  async function replan(action: DropAction, source: string, target: string) {
    const id = repository.current?.repo;
    if (!id) return;
    const base = await mergeBaseOf(id, source, target);
    if (base === null) return;

    let plan;
    try {
      plan = await rebaseTodo(id, base);
    } catch (err) {
      errors.report(err, "Could not plan the rebase");
      return;
    }

    const from = plan.findIndex((entry) => entry.oid === source);
    const onto = plan.findIndex((entry) => entry.oid === target);
    if (from < 0 || onto < 0) {
      errors.message("Both commits have to be on the current branch above their common parent.", "Could not move the commit");
      return;
    }

    let moved = moveEntry(plan, from, onto < from ? onto + 1 : onto);
    if (action.id === "squash") {
      moved = moved.map((entry) =>
        entry.oid === source ? { ...entry, action: "squash" as const } : entry,
      );
    }

    rebaseBase = base;
    rebasePlan = moved;
    rebasePublished = await planPublished(plan, (oid) => publishedOrAssume(isPublished(id, oid)));
    rebaseOpen = true;
  }

  /** The parent of the older of the two, so the plan covers both. */
  async function mergeBaseOf(id: RepoId, a: string, b: string): Promise<string | null> {
    try {
      const plan = await rebaseTodo(id, `${a}^`);
      if (plan.some((entry) => entry.oid === b)) return `${a}^`;
      return `${b}^`;
    } catch {
      errors.message("Both commits have to be on the current branch.", "Could not move the commit");
      return null;
    }
  }

  /** Opens the plan editor for everything after the selected commit. */
  async function openRebase() {
    const id = repository.current?.repo;
    const rev = commit.oid;
    if (!id || !rev) return;
    try {
      rebasePlan = await rebaseTodo(id, rev);
    } catch (err) {
      errors.report(err, "Could not start the interactive rebase");
      return;
    }
    if (rebasePlan.length === 0) {
      errors.message("This commit is the tip; there is nothing after it to rebase.", "Could not start the interactive rebase");
      return;
    }
    rebaseBase = rev;
    const plan = rebasePlan;
    rebasePublished = await planPublished(plan, (oid) => publishedOrAssume(isPublished(id, oid)));
    rebaseOpen = true;
  }

  async function runRebase() {
    const id = repository.current?.repo;
    if (!id) return;
    rebaseBusy = true;
    try {
      await interactiveRebase(id, rebaseBase, rebasePlan, rebasePaused);
      rebaseOpen = false;
    } catch (err) {
      errors.report(err, "Could not rebase");
    } finally {
      rebaseBusy = false;
    }
    await afterRefChange(id);
  }

  /** A real OS menu, not an HTML popup: the chosen id comes back as a menu command. */
  /** A step a running rebase has left (F-745): its verb or its place, chosen from a menu. */
  const todoMenuTarget = new MenuTarget<number>(() => repository.epoch);
  async function todoContext(step: number, x: number, y: number) {
    if (!progress) return;
    todoMenuTarget.ask()(step);
    await popupContextMenu(todoMenu(progress.todo, step), x, y).catch(() => {});
  }

  function runTodoCommand(id: string): boolean {
    const repo = repository.current?.repo;
    if (!id.startsWith(TODO_PREFIX)) return false;
    const step = todoMenuTarget.value;
    const steps = progress && step !== null ? editedSteps(progress.todo, step, id) : null;
    if (!repo || !steps) return true;
    void editRebaseTodo(repo, steps)
      .catch((err) => errors.report(err, "Could not change the rebase plan"))
      .then(() => refreshProgress());
    return true;
  }

  async function commitContext(oid: string, x: number, y: number) {
    const id = repository.current?.repo;
    if (!id) return;
    void learnProtection(oid);
    await refActions?.commitContext(oid, x, y);
  }

  const refMenuTarget = new MenuTarget<RefNode>(() => repository.epoch);
  let refActions = $state<ReturnType<typeof RefActions>>();
  let refGroupActions = $state<ReturnType<typeof RefGroupActions>>();
  let selectionActions = $state<ReturnType<typeof SelectionActions>>();
  let bisectActions = $state<ReturnType<typeof BisectActions>>();
  let worktreeActions = $state<ReturnType<typeof WorktreeActions>>();
  const fileMenuTarget = new MenuTarget<{ scope: FileScope; section: "worktree" | "index" | "commit" }>(() => repository.epoch);
  let aboutOpen = $state(false);
  let configEdit = $state.raw<{
    scope: import("$lib/ipc").ConfigScope;
    /** The repository the text was read from; saving writes there, not to the shown one. */
    repo: import("$lib/ipc").RepoId | null;
    file: import("$lib/ipc").ConfigFile;
    problem: { line: number | null; message: string } | null;
    saving: boolean;
  } | null>(null);

  function openIgnore(repo: import("$lib/ipc").RepoId | null, dir: string) {
    if (repo !== null) ignoreEdit = { repo, dir };
  }

  async function openIgnoreNear(path: string) {
    const id = repository.current?.repo;
    if (!id) return;
    for (const dir of parentDirs(path)) {
      const files = await ignoreFiles(id, dir).catch(() => []);
      if (dir === "" || files[0]?.exists) return openIgnore(id, dir);
    }
  }

  async function openConfig(scope: import("$lib/ipc").ConfigScope) {
    const id = scope === "repository" ? (repository.current?.repo ?? null) : null;
    if (scope === "repository" && id === null) return;
    const epoch = repository.epoch;
    try {
      const file = await readGitConfig(id, scope);
      // Left for another repository while reading: the dialog would show a stale file.
      if (scope === "repository" && repository.epoch !== epoch) return;
      configEdit = { scope, repo: id, file, problem: null, saving: false };
    } catch (err) {
      errors.report(err, "Could not read the Git config");
    }
  }

  /** Git reads the text back before it is written; a refusal keeps the dialog open on
      the line it named. The config changes remotes and core.*, so the rest is re-read. */
  async function saveConfig(text: string) {
    const edit = configEdit;
    if (!edit) return;
    configEdit = { ...edit, saving: true };
    try {
      await writeGitConfig(edit.repo, edit.scope, text, edit.file.crlf);
    } catch (err) {
      const detail = (err as { detail?: import("$lib/ipc").GitError }).detail;
      if (detail?.kind === "configInvalid") {
        configEdit = { ...edit, saving: false, problem: detail.data };
        return;
      }
      configEdit = { ...edit, saving: false };
      errors.report(err, "Could not save the Git config");
      return;
    }
    configEdit = null;
    if (repository.current && (edit.repo === null || edit.repo === repository.current.repo)) {
      await repository.refresh();
      await afterMutation();
    }
  }

  /** Right-clicking a ticked row acts on the whole tick of its list; right-clicking any
      other row acts on that one, which is what every file manager does. */
  function fileScope(path: string, section?: string): string[] {
    const ticked = section === undefined ? markedFiles : (markedBySection[section] ?? []);
    return ticked.includes(path) ? [...ticked] : [path];
  }

  void desktop.load();
  // Refresh after of a user command: the repository shown is read again; another one is
  // read when it is shown next (F-954).
  userTools.onRefresh(async (id) => {
    if (repository.current?.repo !== id) return;
    await repository.refresh();
    await afterMutation();
  });

  async function insertToolMessage(id: RepoId, stdout: string, replace: boolean) {
    if (!commitToolOutput("", stdout, false, false)) return;
    const target = repository.openRepos.find((entry) => entry.repo === id);
    if (!target) {
      notices.inform("Commit message is unavailable", "The repository was closed. The command output is in the log.");
      return;
    }
    const key = commitDraftKey(target.root);
    if (repository.current?.repo === id) await commitBox.focus();
    const read = () => {
      const field = repository.current?.repo === id ? commitBox.currentDraft() : null;
      if (field?.key === key) return field;
      return { text: localStorage.getItem(key) ?? "", write: (message: string) => localStorage.setItem(key, message) };
    };
    const original = read().text;
    const ask = replace && original !== "";
    if (ask && !await confirmation.ask({
      title: "Replace Commit Message",
      message: `Replace the current commit message for ${target.name} with the command output?`,
      confirm: "Replace",
      warning: true,
    })) return;
    const draft = read();
    if (replace && draft.text !== original) {
      notices.inform("Commit message changed", "The command output is in the log.");
      return;
    }
    draft.write(commitToolOutput(draft.text, stdout, replace, ask));
  }

  userTools.onMessage(insertToolMessage);
  $effect(() => userTools.receiveLineMenus());

  function diffLineContext(line: number, _side: "left" | "right", event: MouseEvent) {
    const id = repository.current?.repo;
    const file = diff.shownPath;
    if (id && file) void userTools.lineMenu(id, { file, commit: commit.oid, branch: null, line }, event);
  }

  function pickToolLine(line: number | null) {
    const id = repository.current?.repo;
    const file = diff.shownPath;
    toolLine = id && file && line !== null ? { repo: id, file, spec: diff.shownSpec, line } : null;
  }

  /** `section` is the list the row sits in: "Staged" is the index, the rest the working
      tree (#40). A commit's files get their own menu (#41). */
  async function fileContext(
    path: string,
    event: MouseEvent,
    section?: string,
    rows: readonly import("$lib/ipc").FileEntry[] = [],
  ) {
    const id = repository.current?.repo;
    if (!id) return;
    const { clientX: x, clientY: y } = event;
    const paths = fileScope(path, section);
    const epoch = repository.epoch;
    const keep = fileMenuTarget.ask();
    const block = await desktopBlock(repository.current!.root);
    if (repository.current?.repo !== id || epoch !== repository.epoch) return;
    const info = desktop.info;

    if (!onWorkingTree) {
      const { hits } = menuRows(paths, rows, commit.files);
      const rowOf = (each: string) => hits.get(each);
      const statuses = paths.map((each) => rowOf(each)?.status ?? "modified");
      const clicked = rowOf(path);
      const scope: FileScope = { path, paths, statuses, rev: commit.oid, oldPath: clicked?.oldPath ?? null };
      const items = commitFileMenu({
        status: clicked?.status ?? "modified",
        count: paths.length,
        desktopBlock: block,
        onDisk: true,
        fileManager: info.fileManager,
      });
      const tools = await userTools.menus("file", id, { file: path, files: paths, commit: commit.oid, branch: toolBranch }, block);
      if (keep({ scope, section: "commit" })) await popupContextMenu(withTools(items, ...tools), x, y).catch(() => {});
      return;
    }

    const index = section === "Staged";
    const own = index ? worktree.staged : worktree.unstaged;
    const selected = menuRows(paths, own, index ? worktree.unstaged : worktree.staged, worktree.found);
    const statuses = paths.map((each) => selected.hits.get(each)?.status ?? "modified");
    const oldPath = selected.hits.get(path)?.oldPath ?? null;
    const target: FileScope = { path, paths, statuses, rev: null, oldPath };
    const side = index ? "index" : "worktree";
    const items = worktreeFileMenu({
      section: side,
      statuses,
      staged: index ? selected.inFirst : selected.inSecond,
      unstaged: index ? selected.inSecond : selected.inFirst,
      fileManager: info.fileManager,
      desktopBlock: block,
      editBlocked: refusal(editRoute(rowFile(path), rowPlace(path))),
      modeChanged: selected.hasModeChange(worktree.unstaged),
    });
    const tools = await userTools.menus("file", id, { file: path, files: paths, commit: null, branch: toolBranch }, block);
    if (keep({ scope: target, section: side })) await popupContextMenu(withTools(items, ...tools), x, y).catch(() => {});
  }

  function runFileCommand(id: string): boolean {
    const target = fileMenuTarget.value;
    const root = repository.current?.root;
    if (target === null || !root || !id.startsWith("file-")) return false;
    return runFileMenuCommand(id, target.scope, fileActions, { root, separator: activeDesktopBlock ? "/" : desktop.info.separator });
  }

  /** Where each file menu command lands; most are the panel's own actions. */
  const fileActions: FileActions = {
    openFile: (path) => {
      const current = repository.current;
      const context = { file: path, files: [path], commit: null, branch: toolBranch };
      const tool = settings.current.userCommands.find(cmd => cmd.openFiles && cmd.patterns.trim() &&
        cmd.places.includes("file") && !commandProblem(cmd) && !toolBlocked(cmd, context));
      if (current && tool) return void userTools.run(tool, current.repo, context);
      void onDesktop((root) => fileMenus.openOnDesktop(`${root}/${path}`), "Could not open the file");
    },
    openVersion: (path, rev) => void withRepo((id) => fileMenus.openReadOnly(id, rev, path), "Could not open the file"),
    reveal: (path) => void onDesktop((root) => fileMenus.revealOnDesktop(`${root}/${path}`), "Could not reveal the file"),
    showChanges: (path) => openInWindow(path, fileSpec(path)),
    edit: (path) => follow(path, editRoute(rowFile(path), rowPlace(path))),
    compareWithWorkTree: (path, rev) => openInWindow(path, { kind: "commitVsWorkTree", oid: rev }),
    diffTool: (path, oldPath) => void openDiffTool(path, oldPath),
    externalEditor: (path) =>
      void onDesktop(
        (root) =>
          fileMenus.openInEditor(
            `${root}/${path}`,
            null,
            settings.current.externalEditor,
            settings.current.externalEditorArgs,
          ),
        "Could not open the file in the external editor",
      ),
    log: (path) => filterGraph({ ...graph.query, path }),
    blame: (path) => void blameOne(path),
    solver: (path) => openSolverAt(path),
    externalTool: (path) => openSolverAt(path, true),
    investigate: (path) => investigateFile(path),
    commit: (paths) => void commitFiles(paths),
    stash: (paths) => void stashPaths(paths),
    stage: (paths) => void stage(paths),
    stageMode: (paths) => void stageModeOnly(paths),
    unstage: (paths) => void unstage(paths),
    indexEditor: (path) => void openIndexEditor(path),
    move: (path) => void askMove(path),
    resolve: (paths, side) => void mutate(async (id) => {
      for (const path of paths) await resolveConflict(id, path, side);
    }, paths),
    ignore: (paths) => void ignore(paths),
    ignoreLocally: (paths) => void ignoreLocally(paths),
    whyIgnored: (paths) => void whyIgnored(paths),
    editIgnore: (path) => void openIgnoreNear(path),
    discard: (paths) => void discard(paths),
    remove: (paths) => (removingFiles = paths),
    trash: (paths) => void deleteFromDisk(paths),
    saveAs: (path, rev) => void saveVersionAs(path, rev),
    applyChange: (path, oldPath, rev, reverse) => void applyFileChange(path, oldPath, rev, reverse),
    savePatch: (paths) => void withRepo((id) => patches.saveChanges(id, paths, fileMenuTarget.value?.section === "index"), "Could not save the patch"),
    copyPatch: (paths) => void withRepo((id) => patches.copyChanges(id, paths, fileMenuTarget.value?.section === "index"), "Could not copy the patch"),
    copy: (text) => void copyText(text),
    setFlag: (paths, flag, on) => void mutate((id) => fileMenus.setIndexFlag(id, paths, flag, on), paths),
  };

  /** What a double-click on that row shows: the side of the diff its list stands for. */
  function fileSpec(path: string): import("$lib/ipc").DiffSpec | null {
    const section = fileMenuTarget.value?.section;
    if (section === "commit") return commit.oid ? { kind: "commitVsParent", oid: commit.oid } : null;
    const staged = worktree.staged.some((file) => file.path === path);
    return section === "index" && staged ? { kind: "indexVsHead" } : { kind: "workTreeVsIndex" };
  }

  /** `git difftool` on the side of the file the Files pane shows (F-944). */
  async function openDiffTool(path: string, oldPath: string | null) {
    const spec = fileSpec(path);
    if (!spec) return;
    const id = repository.current?.repo;
    if (id) await openComparison(id, path, spec, true, oldPath);
  }

  async function withRepo(step: (id: import("$lib/ipc").RepoId) => Promise<unknown>, failure: string) {
    const id = repository.current?.repo;
    if (!id) return;
    await step(id).catch((err) => errors.report(err, failure));
  }

  async function onDesktop(step: (root: string) => Promise<unknown>, failure: string) {
    const root = repository.current?.root;
    if (!root) return;
    await step(root).catch((err) => errors.report(err, failure));
  }

  /** A working-tree file is investigated as it is on disk, a file of a commit at that commit. */
  function investigateFile(path: string) {
    const id = repository.current?.repo;
    if (!id) return;
    void openInvestigate(id, path, commit.oid ?? null).catch((err) =>
      errors.report(err, "Could not open Investigate"),
    );
  }

  /** Commit… from a file row: the Commit window (Ctrl+K) with those files ticked. */
  function commitFiles(paths: string[]) {
    const current = repository.current;
    if (current) void openCommitWindow(current.repo, current.root, paths);
  }

  let indexEditing = $state.raw<{
    path: string;
    /** The repository the sides were read from; saving writes there. */
    repo: import("$lib/ipc").RepoId;
    sides: import("$lib/ipc/file-menus").IndexEditorSides;
    saving: boolean;
    failed?: boolean;
  } | null>(null);

  async function openIndexEditor(path: string) {
    const id = repository.current?.repo;
    if (!id) return;
    const epoch = repository.epoch;
    try {
      const sides = await fileMenus.indexEditorSides(id, path);
      if (repository.epoch !== epoch) return;
      indexEditing = { path, repo: id, sides, saving: false };
    } catch (err) {
      errors.report(err, "Could not read the file for the Index Editor");
    }
  }

  async function saveIndexEditor(edited: { index: string | null; worktree: string | null }) {
    const open = indexEditing;
    if (!open || open.saving) return;
    const saving = { ...open, saving: true };
    indexEditing = saving;
    const saved = await mutate(
      (id) => fileMenus.saveIndexEditor(id, open.path, edited.index, edited.worktree, open.sides),
      [open.path],
      false,
      open.repo,
    );
    if (indexEditing === saving) indexEditing = saved ? null : { ...open, saving: false, failed: true };
  }

  async function reloadIndexEditor() {
    const open = indexEditing;
    if (!open || open.saving) return;
    if (!(await confirmation.ask({
      title: "Reload Index Editor",
      message: "Discard both drafts and reload this file from the index and working tree?",
      confirm: "Reload",
      warning: true,
    })) || indexEditing !== open) return;
    const loading = { ...open, saving: true };
    indexEditing = loading;
    try {
      const sides = await fileMenus.indexEditorSides(open.repo, open.path);
      if (indexEditing === loading) indexEditing = { ...open, sides, saving: false, failed: false };
    } catch (err) {
      if (indexEditing === loading) indexEditing = open;
      errors.report(err, "Could not reload the Index Editor");
    }
  }

  async function askMove(path: string) {
    const target = await prompt.ask({
      title: "Move or Rename",
      label: "New path, relative to the repository",
      value: path.replace(/\/+$/, ""),
      confirm: "Move",
      validate: (value) => {
        const next = value.trim().replace(/\\/g, "/");
        if (next === "") return "Enter a path.";
        if (next.startsWith("/") || /^[A-Za-z]:/.test(next) || next.split("/").includes("..")) {
          return "Stay inside the repository.";
        }
        return next === path.replace(/\/+$/, "") ? "That is where it is now." : null;
      },
    });
    if (target === null) return;
    const to = target.trim().replace(/\\/g, "/");
    await mutate((id) => fileMenus.movePath(id, path, to), [path, to]);
  }

  let removingFiles = $state.raw<string[] | null>(null);

  // Everything here was asked or opened about the repository on screen. Answered after
  // the panels moved on (a folder dropped on the window, Ctrl+O), it acted on the next
  // one: Discard in B, A's config saved over B's.
  $effect(() =>
    repository.onLeave(() => {
      leaveRepositoryDialogs();
      stale = new Set();
      // The Commit box seeds an empty draft from it, under the next repository's key.
      template = null;
      prefixOverride = { pattern: null, template: null };
      hostingOverride = null;
      issueLinks.clear();
      if (configEdit?.scope === "repository") configEdit = null;
      indexEditing = null;
      removingFiles = null;
      dropMenu = null;
      repoSettingsOpen = false;
      sparseOpen = false;
      rebaseOpen = false;
      split = null;
      finderOpen = false;
    }),
  );

  async function removeFiles(paths: string[], deleteLocal: boolean) {
    removingFiles = null;
    await mutate((id) => fileMenus.removeFromRepository(id, paths, deleteLocal), paths);
  }

  async function saveVersionAs(path: string, rev: string) {
    const id = repository.current?.repo;
    if (!id) return;
    const { save } = await import("@tauri-apps/plugin-dialog");
    const target = await save({ title: `Save ${fileName(path)} from ${shortOid(rev)}`, defaultPath: fileName(path) });
    if (!target) return;
    await fileMenus.saveBlob(id, rev, path, target).catch((err) => errors.report(err, "Could not save the file"));
  }

  /** Cherry-Pick and Revert of one file's change: a patch applied with a three-way
      fallback, so the result is in the working tree and the index to review. */
  async function applyFileChange(path: string, oldPath: string | null, rev: string, reverse: boolean) {
    await mutate((id) => fileMenus.applyCommitFile(id, rev, path, oldPath, reverse), [path]);
  }

  /** Blame of any row in Files, in the Blame window like every other entry point. */
  async function blameOne(path: string) {
    const id = repository.current?.repo;
    if (!id) return;
    await openBlame(id, path, commit.oid ?? "HEAD").catch((err) =>
      errors.report(err, "Could not open blame"),
    );
  }

  async function refContext(node: RefNode, x: number, y: number) {
    if (refActions?.claims(node)) {
      await refActions.branchesContext(node, x, y);
      return;
    }
    if (refGroupActions?.claims(node)) {
      await refGroupActions.context(node, x, y);
      return;
    }
    const items = refMenu({ kind: node.kind });
    if (items.length === 0) return;
    refMenuTarget.ask()(node);
    await popupContextMenu(items, x, y).catch(() => {});
  }


  /** Every flow step ends the same way: refresh what the panels show, or report why not. */
  async function runFlow(step: () => Promise<void>) {
    try {
      await step();
    } catch (err) {
      errors.report(err, "Could not run the git-flow step");
    }
    await repository.refresh();
    await afterWorkingTreeChange();
    await reloadGraph();
  }

  async function askFlowStart(kind: import("$lib/ipc").FlowKind) {
    const id = repository.current?.repo;
    if (!id) return;
    const name = await prompt.ask({
      title: `Start a ${kind}`,
      refName: true,
      label: "Name",
      confirm: "Start",
      validate: (value) => branchNameProblem(value, repository.localBranches.map((entry) => entry.name)),
    });
    if (name === null) return;
    await runFlow(() => flow.start(id, kind, name));
  }

  async function askFlowFinish() {
    const id = repository.current?.repo;
    if (!id) return;
    const branch = await flow.headNow(id);
    if (repository.current?.repo !== id) return;
    if (!branch) {
      errors.message("HEAD is not on a Git-Flow branch.", "Could not finish the branch");
      return;
    }
    if (branch.kind === "feature") {
      const develop = flow.status.config.develop;
      const go = await confirmation.ask({
        title: `Finish ${branch.full}`,
        message: `Merge ${branch.full} into ${develop} and delete it?`,
        confirm: "Finish",
        warning: true,
      });
      if (go) await runFlow(() => flow.finish(id, branch.kind, branch.name, null));
      return;
    }
    const tag = await prompt.ask({
      title: `Finish ${branch.full}`,
      refName: true,
      label: "Tag for the release, or empty for none",
      value: branch.name,
      confirm: "Finish",
      validate: optional,
    });
    if (tag === null) return;
    await runFlow(() => flow.finish(id, branch.kind, branch.name, tag.trim() || null));
  }

  async function askAddGroup() {
    const name = await prompt.ask({ title: "Add a group", label: "Name", confirm: "Add", validate: textProblem });
    if (name !== null) repoGroups.add(name);
  }

  async function groupContext(id: string, x: number, y: number) {
    groupMenuTarget.ask()(id);
    await popupContextMenu(
      [
        { id: "group-open", label: "Open Repository here…", enabled: true, separator: false },
        { id: "", label: "", enabled: false, separator: true },
        { id: "group-rename", label: "Rename this group…", enabled: true, separator: false },
        { id: "group-remove", label: "Delete this group", enabled: true, separator: false },
      ],
      x,
      y,
    ).catch(() => {});
  }

  /** Returns true when the id belonged to a group heading and was handled here. */
  function runGroupCommand(id: string): boolean {
    const target = groupMenuTarget.value;
    if (target === null) return false;

    if (id === "group-open") {
      // Opened and filed in one step, so a fresh group is not a dead end (issue 7).
      // Cancelled, the repository already on screen is not the one to file there.
      void pickRepository().then((root) => {
        if (root) repoGroups.assign(root, target);
      });
      return true;
    }
    if (id === "group-rename") {
      void prompt
        .ask({
          title: "Rename group",
          label: "Name",
          value: repoGroups.groups.names[target] ?? "",
          confirm: "Rename",
          validate: textProblem,
        })
        .then((name) => {
          if (name !== null) repoGroups.rename(target, name);
        });
      return true;
    }
    if (id === "group-remove") {
      void confirmation
        .ask({
          title: "Delete Group",
          message: removalQuestion(repoGroups.groups, target),
          confirm: "Delete",
          warning: true,
        })
        .then((yes) => {
          if (yes) repoGroups.remove(target);
        });
      return true;
    }
    return false;
  }

  /** Like a submodule: the panels switch to it, the Repositories tree stays (R-184). */
  async function openWorktreeRow(entry: import("$lib/ipc").WorktreeEntry, owner = worktrees.repo) {
    const listed = repository.current?.root ?? null;
    if (!owner || entry.missing || entry.isCurrent) return;
    const epoch = repository.epoch;
    let opened;
    try {
      opened = await openWorktree(owner, entry.path);
    } catch (err) {
      errors.report(err, "Could not open the worktree");
      return;
    }
    if (repository.epoch !== epoch) return;
    const ownerRoot = worktrees.ownerRoot ?? listed;
    const same = (a: string, b: string | null) =>
      b !== null && a.replaceAll("\\", "/") === b.replaceAll("\\", "/");
    if (!(await leaveEditors())) return;
    forgetPanelsKeepingTheTree(true);
    worktrees.ownerRoot = same(opened.root, ownerRoot) ? null : ownerRoot;
    worktrees.selected = entry.path;
    repository.keep();
    repository.adopt(opened);
    checkHealth(opened);
    refs.adopt(opened.root, buildRefTree({ ...refTreeInput, filter: "", collapsed: new Set() }));
    void reloadGraph();
    void refs.loadUrls(opened.repo);
    void worktrees.refresh(opened.repo);
    await afterMutation();
  }

  /** A row of the Repositories list, open or closed (#36). */
  function repoContext(row: ListedRepo, x: number, y: number) {
    return repoMenuRow.hold(row.root, () => showRepoMenu(row, x, y));
  }

  async function showRepoMenu(row: ListedRepo, x: number, y: number) {
    const info = desktop.info;
    const keep = repoMenuTarget.ask();
    const block = await desktopBlock(row.root);
    const active = row.overview !== null && repo?.repo.valueOf() === row.overview.repo.valueOf();
    // What the row itself shows: a closed row knows it is missing only from its pulse.
    const { missing } = rowSync({
      overview: row.overview,
      owned: active,
      pulse: repoPulse.pulses.get(row.root),
      fetchFailed: false,
    });
    const items = repoMenu(
      {
        kind: "repository",
        active,
        open: row.overview !== null,
        missing,
        desktopBlock: block,
        pinned: row.pinned,
        group: repoGroups.groups.of[row.root] ?? UNGROUPED,
        groups: groupChoices(repoGroups.groups),
      },
      info,
      menuKeys,
    );
    const tools = await userTools.menus("repository", row.overview?.repo ?? null, {
      file: null,
      commit: null,
      branch: active ? toolBranch : (row.overview?.branch ?? null),
    }, block);
    if (!keep({ kind: "repository", root: row.root, overview: row.overview })) return;
    await popupContextMenu(withTools(items, ...tools), x, y).catch(() => {});
  }

  /** A submodule node: the same menu, with the four list-only items explained away. */
  async function moduleContext(
    row: import("$lib/module-tree").ModuleRow,
    x: number,
    y: number,
    foreign?: string,
  ) {
    const top = foreign ?? submodules.ownerRoot;
    if (!top) return;
    await repoMenuRow.hold(moduleRoot(top, row.key), () => showModuleMenu(row, x, y, top, foreign));
  }

  async function showModuleMenu(
    row: import("$lib/module-tree").ModuleRow,
    x: number,
    y: number,
    top: string,
    foreign?: string,
  ) {
    const info = desktop.info;
    const open = foreign === undefined && submodules.open === row.key;
    const keep = repoMenuTarget.ask();
    const items = repoMenu(
      {
        kind: "submodule",
        active: open,
        open,
        missing: false,
        pinned: false,
        group: UNGROUPED,
        groups: [],
        desktopBlock: await desktopBlock(top),
        module: row.module,
      },
      info,
      menuKeys,
    );
    if (!keep({ kind: "submodule", root: `${top}/${row.key}`, row, top: foreign })) return;
    await popupContextMenu(items, x, y).catch(() => {});
  }

  /** Returns true when the id belonged to the Repositories panel and was handled here. */
  function runRepoCommand(id: string): boolean {
    const target = repoMenuTarget.value;
    const command = parseRepoCommand(id);
    if (!target || !command) return false;
    const { root } = target;

    if (command.kind === "move") {
      repoGroups.assign(root, command.group);
      return true;
    }
    if (command.kind === "move-new") {
      void prompt
        .ask({ title: "New Group", label: "Name", confirm: "Create", validate: textProblem })
        .then((name) => {
          if (name === null) return;
          repoGroups.add(name);
          const created = repoGroups.groups.order.at(-1);
          if (created) repoGroups.assign(root, created);
        });
      return true;
    }

    const shell = (step: Promise<unknown>, failure: string) =>
      void step.catch((err) => errors.report(err, failure));
    switch (command.id) {
      case "repo-open":
        if (target.kind === "submodule" && target.top) void openForeignModule(target.top, target.row);
        else if (target.kind === "submodule") void openModule(target.row);
        else if (target.overview) void selectRepository(target.overview);
        // Like a click on the closed row: activate takes it off the closed list only once it
        // opened, so a folder that moved keeps its row.
        else reopen(root);
        return true;
      case "repo-open-folder":
        shell(fileMenus.openOnDesktop(root), "Could not open the folder");
        return true;
      case "repo-reveal":
        shell(fileMenus.revealOnDesktop(root), "Could not reveal the folder");
        return true;
      case "repo-copy-path":
        shell(copyText(root), "Could not copy the path");
        return true;
      case "repo-terminal":
        shell(openInTerminal(root, settings.current.terminal), "Could not open a terminal");
        return true;
      case "repo-powershell":
        shell(fileMenus.openPowerShell(root), "Could not open PowerShell");
        return true;
      case "repo-git-shell":
        shell(fileMenus.openGitShell(root), "Could not open Git Bash");
        return true;
      case "repo-close":
        void closeListed(target);
        return true;
      case "repo-edit-ignore":
        openIgnore(target.kind === "repository" ? (target.overview?.repo ?? null) : (repository.current?.repo ?? null), "");
        return true;
      case "repo-pull":
      case "repo-push":
        void networkActions?.syncListed(target, command.id === "repo-pull" ? "pull" : "push");
        return true;
      case "repo-update":
        if (target.kind === "submodule") {
          const { row, top } = target;
          void updateModule(row.module, {
            ask: (request) => confirmation.ask(request),
            update: (init) => (top ? updateForeignModule(top, row, init) : refreshSubmodule(row)),
          });
        }
        return true;
      case "repo-pin":
        repoList.togglePin(root);
        return true;
      case "repo-rename":
        if (target.kind === "repository") void renameListed(root, target.overview);
        return true;
      case "repo-remove":
        void removeListed(target);
        return true;
      default:
        return false;
    }
  }

  function isActive(overview: import("$lib/ipc").RepoOverview | null): boolean {
    return overview !== null && repo?.repo.valueOf() === overview.repo.valueOf();
  }

  async function backToModuleOwner() {
    const owner = repository.openRepos.find((entry) => entry.root === submodules.ownerRoot);
    if (owner) await selectRepository(owner);
  }

  /** The row stays in the list, closed; Remove is what takes it out. A submodule closes
      back to the repository it belongs to. */
  /** Its submodules close with it: their background reads stop until one is opened again. */
  function closeModulesOf(root: string) {
    for (const each of moduleMemory.openModules) if (each.startsWith(`${root}/`)) repoPulse.forget(each);
    moduleMemory.closeModulesUnder(root);
  }

  async function leaveEditors(): Promise<boolean> {
    const epoch = repository.epoch;
    const id = repository.current?.repo;
    const current = () => epoch === repository.epoch && id === repository.current?.repo;
    if (diffEdit.active && (!(await diffEdit.leave()) || !current())) return false;
    if (conflicts.path && !(await conflicts.leave())) return false;
    return current() && !diffEdit.active && !conflicts.path;
  }

  async function closeListed(target: RepoMenuSubject): Promise<boolean> {
    if (target.kind === "submodule") {
      if (!(await leaveEditors())) return false;
      moduleMemory.closeModule(target.root);
      repoPulse.forget(target.root);
      await backToModuleOwner();
      return true;
    }
    const { overview } = target;
    if (!overview) return false;
    const wasActive = holdsPanels(overview, panelsNow());
    if (wasActive && (!(await leaveEditors()) || !holdsPanels(overview, panelsNow()))) return false;
    if (!repository.openRepos.some((item) => item.repo === overview.repo && item.root === overview.root)) return false;
    repoList.closed(target.root);
    moduleMemory.setOpen(target.root, false);
    closeModulesOf(target.root);
    const neighbor = neighborAfterClose(session.repositories, target.root);
    const last = wasActive && repository.openRepos.every((entry) => entry.repo === overview.repo);
    if (wasActive) {
      commit.clear();
      diff.clear();
      health.clear();
    }
    // Its submodule or worktree on screen goes with it: left there, the panels and the
    // submodule tree went on sending commands to the closed repository.
    if (wasActive && !isActive(overview)) {
      forgetPanels();
      worktrees.ownerRoot = null;
      repository.close();
    }
    // In the frame the other panels empty in, not a round trip after them.
    if (last) graph.clear();
    const failure = await repository.closeOne(overview.repo);
    if (failure) {
      errors.report(failure, "Could not close the repository");
      if (wasActive && repository.phase.kind === "closed" && repository.openRepos.some((entry) => entry.root === target.root)) {
        await activate(target.root);
      }
      return false;
    }
    if (!wasActive || repository.phase.kind !== "closed") return true;
    const next = neighbor && session.repositories.includes(neighbor) ? neighbor : session.repositories[0];
    if (next) await activate(next);
    else if (!last) graph.clear();
    return true;
  }

  function selectTab(root: string) {
    const phase = repository.phase;
    if (phase.kind !== "opening" || phase.root !== root) {
      void activate(root).catch((err) => errors.report(err, "Could not switch repositories"));
    }
  }

  function cycleRepositoryTab(direction: 1 | -1) {
    const phase = repository.phase;
    const current = phase.kind === "opening" ? phase.root : activeTabRoot;
    const root = cycleTab(session.repositories, current, direction);
    if (root) selectTab(root);
  }

  async function closeTabs(root: string, scope: "this" | "others" | "right") {
    const targets = tabsToClose(session.repositories, root, scope);
    const active = activeTabRoot;
    const order = targets.filter((item) => item !== active);
    if (active && targets.includes(active)) order.push(active);
    try {
      for (const item of order) {
        if (!session.repositories.includes(item)) continue;
        if (repository.current?.root === item && !repository.openRepos.some((entry) => entry.root === item)) {
          await repository.refreshList();
        }
        const entry = repository.openRepos.find((candidate) => candidate.root === item);
        if (entry) {
          if (!(await closeListed({ kind: "repository", root: item, overview: entry }))) return;
        } else if (!(repository.phase.kind === "opening" && repository.phase.root === item)) session.closeTab(item);
      }
    } catch (err) {
      errors.report(err, "Could not close the repository");
    }
  }

  function tabContext(root: string, x: number, y: number) {
    tabMenuTarget.ask()(root);
    const order = session.repositories;
    const closing = repository.phase.kind === "opening" && repository.phase.root === root;
    void popupContextMenu([
      menuItem("tab-close", "Close", !closing),
      menuItem("tab-close-others", "Close Others", order.length > 1),
      menuItem("tab-close-right", "Close Tabs to the Right", order.indexOf(root) < order.length - 1),
      SEPARATOR,
      menuItem("tab-copy-path", "Copy Path"),
      menuItem("tab-show-repository", "Show in Repositories"),
    ], x, y).catch((err) => errors.report(err, "Could not open the tab menu"));
  }

  async function revealTab(root: string) {
    if (!layout.visible("repositories")) layout.togglePanel("repositories");
    repoFilter = "";
    focused = "repositories";
    await tick();
    await repositoriesPanel?.reveal(root);
  }

  function runTabCommand(id: string): boolean {
    const root = tabMenuTarget.value;
    if (!root || !id.startsWith("tab-")) return false;
    switch (id) {
      case "tab-close": void closeTabs(root, "this"); break;
      case "tab-close-others": void closeTabs(root, "others"); break;
      case "tab-close-right": void closeTabs(root, "right"); break;
      case "tab-copy-path": void copyText(root).catch((err) => errors.report(err, "Could not copy the path")); break;
      case "tab-show-repository": void revealTab(root); break;
      default: return false;
    }
    return true;
  }

  async function renameListed(root: string, overview: import("$lib/ipc").RepoOverview | null) {
    const name = await prompt.ask({
      title: "Rename",
      label: "Name shown in the list; the folder keeps its name",
      value: listedName(repoList.list, root, overview),
      confirm: "Rename",
      validate: textProblem,
    });
    if (name !== null) repoList.rename(root, name);
  }

  async function removeListed(target: RepoMenuSubject, asked = false) {
    if (target.kind !== "repository") return;
    const name = listedName(repoList.list, target.root, target.overview);
    const yes =
      asked ||
      (await confirmation.ask({
        title: "Remove",
        message: `Remove ${name} from the list? Nothing is deleted: the folder and the repository stay as they are.`,
        confirm: "Remove",
      }));
    if (!yes) return;
    if (target.overview && !(await closeListed(target))) return;
    repoList.forget(target.root);
    session.closeTab(target.root);
    moduleMemory.forget(target.root);
    moduleMemory.closeModulesUnder(target.root);
    repoPulse.forget(target.root);
    repository.forget(target.root);
    repoGroups.assign(target.root, UNGROUPED);
  }

  /** The folder of a listed repository is gone: Remove takes it off the list, Close leaves
      it there, closed and marked missing. */
  const askingMissing = new Set<string>();

  errors.onMissing = (path) => void askMissing(path);

  async function askMissing(path: string) {
    const root = path.replaceAll("\\", "/").replace(/\/+$/, "");
    if (askingMissing.has(root)) return;
    askingMissing.add(root);
    try {
      await askRemoving(root);
    } finally {
      askingMissing.delete(root);
    }
  }

  async function askRemoving(root: string) {
    const overview = repository.openRepos.find((entry) => entry.root === root) ?? null;
    const remove = await confirmation.ask({
      title: "Repository Deleted",
      message: `${listedName(repoList.list, root, overview)} was deleted from disk: ${root} is no longer there.`,
      confirm: "Remove",
      cancel: "Close",
    });
    const target: RepoMenuSubject = { kind: "repository", root, overview };
    if (remove) await removeListed(target, true);
    else if (overview) await closeListed(target);
    else repoList.closed(root);
  }

  /** Returns true when the id belonged to the References tree and was handled here. */
  function runRefCommand(id: string): boolean {
    const node = refMenuTarget.value;
    if (!node) return false;

    switch (id) {
      case "restore-lost": {
        const found = recovery.lost.find((row) => row.oid === node.oid);
        if (found) void recoverCommit(found);
        return true;
      }
      case "lost-copy-sha":
        if (node.oid) void copyText(node.oid);
        return true;
      case "lost-toggle":
        void refGroupActions?.toggle(node);
        return true;
      default:
        return false;
    }
  }

  /** `ask` means the user has not decided: nothing is fetched and no cache is made. */
  $effect(() => {
    void avatars.apply(settings.current.avatars === "gravatar");
  });

  async function openSplit() {
    const id = repository.current?.repo;
    const rev = commit.oid;
    if (!id || !rev) return;
    const epoch = repository.epoch;
    let request;
    try {
      request = await splitRequest(rev, {
        files: async (oid) =>
          (commit.oid === oid && !commit.loading ? commit.files : await readCommitFiles(id, oid)).map(
            (file) => file.path,
          ),
        published: (oid) => publishedOrAssume(isPublished(id, oid)),
      });
    } catch (err) {
      errors.report(err, "Could not read the commit");
      return;
    }
    if (repository.epoch === epoch) split = request;
  }

  async function runSplit(paths: string[], message: string, splitFirst: boolean) {
    const id = repository.current?.repo;
    const request = split;
    if (!id || !request) return;
    splitBusy = true;
    try {
      await splitOff(id, request.oid, paths, message, splitFirst);
      if (split === request) split = null;
    } catch (err) {
      errors.report(err, "Could not split the commit");
    } finally {
      splitBusy = false;
    }
    await afterRefChange(id);
  }

  async function openSplitCommit(rev = commit.oid) {
    const id = repository.current?.repo;
    if (!id || !rev || splittingBusy) return;
    const epoch = repository.epoch;
    try {
      const reason = await splitCommitBlocked(id, rev);
      if (repository.epoch !== epoch) return;
      if (reason) return notices.inform("Split Commit", reason);
      const request = await splitCommitRequest(rev, {
        preview: (oid) => splitPreview(id, oid),
        published: (oid) => publishedOrAssume(isPublished(id, oid)),
      });
      if (repository.epoch !== epoch) return;
      if (request.published && !(await confirmation.ask(publishedRewriteWarning(rev, "Split")))) return;
      if (repository.epoch === epoch) splitting = { ...request, repo: id };
    } catch (err) {
      errors.report(err, "Could not read the commit");
    }
  }

  async function runSplitCommit(parts: SplitPart[]) {
    const request = splitting;
    if (!request || splittingBusy || repository.current?.repo !== request.repo) return;
    splittingBusy = true;
    try {
      await splitCommit(request.repo, request.oid, parts);
      splitting = null;
    } catch (err) {
      errors.report(err, "Could not split the commit");
    } finally {
      splittingBusy = false;
    }
    await afterRefChange(request.repo);
    if (repository.current?.repo === request.repo && repository.current.state.kind === "rebasing") {
      splitting = null;
    }
  }

  function previewSplitFile(path: string) {
    const request = splitting;
    if (!request) return Promise.resolve(null);
    return readSplitDiff(request.repo, { kind: "commitVsParent", oid: request.oid }, path, {
      ...DEFAULT_DIFF_OPTIONS,
      wordDiff: false,
      detectMoves: false,
    });
  }

  /** The one way in, from the menu, the palette and the Repositories toolbar alike: the
      dialog opens already looking, on every drive, until a folder is chosen instead. */
  function openScan() {
    scanOpen = true;
    void scanEverywhere();
  }

  async function scanEverywhere() {
    const watch = measure("scan-drives");
    await scan.run(null, 6, listedRepos(repository.openRepos, repoList.list).map((row) => row.root));
    watch.stop(`${scan.hits.length} repositories`);
  }

  async function browseForScan() {
    const picked = await openFolderDialog({ directory: true, title: "Scan Folder" });
    if (typeof picked !== "string") return;
    const watch = measure("scan-folder");
    await scan.run(picked, 6, listedRepos(repository.openRepos, repoList.list).map((row) => row.root));
    watch.stop(`${scan.hits.length} repositories`);
  }

  /** Opens every chosen hit, then activates the first so the window is not left empty. */
  async function openScanned(roots: string[]) {
    opening = true;
    try {
      for (const root of roots) {
        await openRepository(root)
          .then((opened) => moduleMemory.opened(opened.root))
          .catch((err) => errors.report(err, "Could not open the repository"));
      }
      await repository.refreshList();
      const first = roots[0];
      if (first) await activate(first);
    } finally {
      opening = false;
      scanOpen = false;
      scan.clear();
    }
  }

  /** The profile log is the answer to "why was that slow?": it has to be reachable. */
  async function revealLog() {
    if (info) await revealPath(info.logPath);
  }

  async function revealPath(path: string) {
    // The backend's own reveal: its error carries the reason, and it is the one abstraction
    // for platform-specific actions.
    await fileMenus.revealOnDesktop(path).catch((err) => errors.report(err, "Could not open the folder"));
  }

  /** The frontend list ships beside the page in a release build; the dev server has none. */
  async function showLicences() {
    const response = await fetch(`/${THIRD_PARTY_FILE}`).catch(() => null);
    const text = response?.ok ? await response.text() : "";
    const frontend = text.startsWith("Frontend packages") ? text : null;
    await openThirdPartyLicences(frontend).catch((err) =>
      errors.report(err, "Could not open the third-party licenses"),
    );
  }

  /** The journal stays open: undoing one entry rarely means undoing only one. */
  async function undoEntry(entry: import("$lib/ipc").SafetyEntry) {
    const id = repo?.repo;
    if (!id) return;
    journalBusy = true;
    try {
      await safety.undoOne(id, entry.id);
    } catch (err) {
      errors.report(err, "Could not undo");
    }
    try {
      await afterRefChange(id);
    } finally {
      journalBusy = false;
    }
  }

  let locationDialog = $state.raw<{
    remote: boolean;
    title: string;
    settle: (path: string | null) => void;
  } | null>(null);

  function requestLocation(remote: boolean, title: string): Promise<string | null> {
    locationDialog?.settle(null);
    return new Promise((resolve) => {
      const settle = (path: string | null) => {
        if (locationDialog?.settle === settle) locationDialog = null;
        resolve(path);
      };
      locationDialog = { remote, title, settle };
    });
  }

  /** The root opened, or null when the dialog was cancelled or the open did not win. */
  async function pickRepository(remote = false): Promise<string | null> {
    const picked = await requestLocation(remote, remote ? "Add Remote Repository" : "Open Repository");
    if (typeof picked !== "string") return null;
    opening = true;
    try {
      return await activate(picked);
    } finally {
      opening = false;
    }
  }

  async function openCloneWizard() {
    const roots = [...new Set([repository.current?.root, ...session.recent].filter((root): root is string => !!root))];
    const labels = await backendLabels(roots);
    const nearby = roots.find((_, index) => sshHost(labels[index]) === null) ?? "";
    return cloneWizard.start(parentFolder(nearby));
  }

  /** The Welcome dialog (F-586), shown only at startup: rows come from the same recent list
      the app keeps. */
  let welcomeKeys = $state.raw<ReadonlyMap<string, string>>(new Map());
  $effect(() => {
    const paths = [...session.recent];
    if (!paths.length) return;
    let active = true;
    void repositoryKeys(paths).then((keys) => {
      if (active) welcomeKeys = new Map(paths.map((path, i) => [path, keys[i] ?? path]));
    }).catch((err) => errors.report(err, "Could not identify recent repositories"));
    return () => { active = false; };
  });
  const welcomeRows = $derived(mruRows(session.recent, welcomeKeys));
  const welcomeShown = $derived(showsFilter(welcomeRows.length) ? filterRows(welcomeRows, welcome.query) : welcomeRows);
  let welcomeTarget: string | null = null;

  let firstRun = $state(false);

  function welcomeAtStart() {
    const listed = listedRepos(repository.openRepos, repoList.list).length;
    if (shouldShowAtStartup({ enabled: settings.current.startupShowWelcome, listed })) showWelcome();
  }

  async function finishWizard(choices: FirstRunChoices) {
    firstRun = false;
    await settings.apply(finishFirstRun(settings.current, choices));
    layout.switch(choices.startupPerspective);
    if (choices.autoUpdate) void runUpdateCheck(true);
    welcomeAtStart();
  }

  function showWelcome() {
    welcome.show(welcomeRows.map((row) => row.path));
  }

  /** Every spelling of each path goes: the list shows one row for all of them. */
  function forgetWelcomePaths(paths: readonly string[]) {
    welcome.removing(paths, welcomeShown);
    const key = (path: string) => welcomeKeys.get(path) ?? pathKey(path);
    const keys = new Set(paths.map(key));
    for (const spelling of session.recent.filter((entry) => keys.has(key(entry)))) {
      session.forgetRecent(spelling);
    }
  }

  function forgetWelcomeTarget() {
    const path = welcomeTarget;
    welcomeTarget = null;
    if (path !== null && welcome.open) forgetWelcomePaths([path]);
  }

  async function forgetMissingWelcome() {
    welcomeTarget = null;
    if (!welcome.open) return;
    await forgetMissing(
      missingPaths(welcomeRows, welcome.availability),
      (question) => confirmation.ask(question),
      (paths) => {
        if (welcome.open) forgetWelcomePaths(paths);
      },
    );
  }

  async function welcomeContext(path: string, x: number, y: number) {
    welcomeTarget = path;
    const missing = missingPaths(welcomeRows, welcome.availability).length > 0;
    await popupContextMenu(
      [
        menuItem(WELCOME_FORGET, "Remove from List", true, "Delete"),
        menuItem(WELCOME_FORGET_MISSING, "Remove All Missing", missing),
      ],
      x,
      y,
    ).catch(() => {});
  }

  async function openFromWelcome(root: string) {
    welcome.close();
    opening = true;
    try {
      await activate(root);
    } finally {
      opening = false;
    }
  }

  async function runWelcome(action: WelcomeAction) {
    if (action.kind === "open") return openFromWelcome(action.path);
    // Clone opens over the Welcome dialog: Cancel comes back to it, Finish closes it.
    if (action.kind === "clone") return openCloneWizard();

    const picked = await requestLocation(false, "Open or Create Repository");
    if (picked === null) return;
    if (sshHost((await backendLabels([picked]))[0])) return openFromWelcome(picked);
    const kind = await folderKind(picked).catch((err) => {
      errors.report(err, "Could not read the folder");
      return null;
    });
    if (kind === null) return;
    const plan = folderPlan(kind);
    if (plan === "gone") {
      notices.inform("Open or Create Repository", `${picked} is not a folder.`);
      return;
    }
    let root = picked;
    if (plan === "init") {
      const go = await confirmation.ask({
        title: "Initialize Repository",
        message: `${picked} is not a Git repository. Run git init there and open it?`,
        confirm: "Initialize",
      });
      if (!go) return;
      try {
        root = await initRepository(picked);
      } catch (err) {
        errors.report(err, "Could not initialize the repository");
        return;
      }
    }
    await openFromWelcome(root);
  }

  /** Repository ▸ Clone…'s Finish: the clone runs in the footer, then opens as Open would. */
  async function startClone(request: CloneRequest) {
    // The check's sign-in, unless the clone's own refusal asked for another one.
    const checked = cloneWizard.credential;
    cloneWizard.close();
    welcome.close();
    const target = request.target;
    const arrived = () => (cloneWizard.underway = cloneWizard.underway.filter((path) => path !== target));
    cloneWizard.underway = [...cloneWizard.underway, target];
    await runClone(request, {
      run: (operation) =>
        network.run(null, "Cloning", operation).catch((err: unknown) => {
          arrived();
          throw err;
        }),
      clone: (wanted, onLine, credential) => cloneRepository(wanted, onLine, credential ?? checked),
      open: async (root) => {
        opening = true;
        try {
          return (await activate(root)) === null ? null : repository.current;
        } finally {
          opening = false;
          arrived();
        }
      },
      report: (err, title) => errors.report(err, title),
      submodules: async (cloned) => (await listSubmodules(cloned)).map((module) => module.path),
      initialize: async (cloned, path) => {
        try {
          await submoduleOp(cloned, "initialize", [path]);
        } finally {
          if (repository.current?.repo === cloned) await afterWorkingTreeChange();
        }
      },
    });
  }

  async function pickFolder(title: string): Promise<string | null> {
    const picked = await openFolderDialog({ directory: true, title });
    return typeof picked === "string" ? picked : null;
  }

  /** Stages only the executable bit, leaving the edits in the working tree (T6.4). */
  async function stageModeOnly(paths: string[]) {
    const id = repository.current?.repo;
    if (!id) return;
    const epoch = repository.epoch;
    const changes = modeSelection(paths, worktree.unstaged);
    if (!changes.length) return;
    const title = "Could not stage the mode change";
    try {
      const issues = changes.length > 1 ? await stageModes(id, changes) : null;
      if (issues === null) {
        for (const [path, bit] of changes) {
          if (repository.epoch !== epoch || repository.current?.repo !== id) break;
          await stageMode(id, path, bit).catch((err) => errors.report(err, title));
        }
      } else {
        for (const issue of issues) errors.message(issue, title);
      }
    } catch (err) {
      errors.report(err, title);
    } finally {
      if (repository.epoch === epoch && repository.current?.repo === id) await afterWorkingTreeChange(paths);
    }
  }

  /** Read on opening a repository and after its settings are saved, not on every refresh:
      it runs `git config` twice. */
  async function loadPrefixRule() {
    const id = repository.current?.repo;
    if (!id) return;
    const epoch = repository.epoch;
    const read = await repoSettings(id).catch(() => null);
    if (repository.epoch === epoch) {
      prefixOverride = repoRule(read ?? []);
      hostingOverride = forgeSetting(read ?? []);
    }
    await issueLinks.load(id);
  }

  $effect(() => {
    if (repository.current?.repo) untrack(() => void loadPrefixRule());
  });

  /** Seeds an empty draft from `commit.template`, the way `git commit` would. */
  async function loadTemplate() {
    const id = repository.current?.repo;
    if (!id) return;
    const epoch = repository.epoch;
    const found = (await commitTemplate(id).catch(() => null)) ?? null;
    if (repository.epoch === epoch) template = found;
  }

  async function copyText(text: string) {
    if (text === "") return;
    const { writeText } = await import("@tauri-apps/plugin-clipboard-manager");
    await writeText(text);
  }

  /** Ctrl+W: Close Repository of the row the panels show, which its menu names with the
      same chord (F-361). */
  async function closeCurrent() {
    const step = closeStep(panelsNow());
    if (step.kind === "worktree") {
      const owner = repository.openRepos.find((entry) => entry.root === step.owner);
      await (owner ? selectRepository(owner) : comeBack(step.owner));
    } else if (step.kind === "module") {
      await backToModuleOwner();
    } else if (step.kind === "repository") {
      const listed = repository.openRepos.find((entry) => entry.repo === step.repo);
      if (listed) {
        await closeListed({ kind: "repository", root: listed.root, overview: listed });
        return;
      }
      if (!(await leaveEditors()) || repository.current?.repo !== step.repo) return;
      commit.clear();
      diff.clear();
      health.clear();
      const failure = await repository.closeOne(step.repo);
      if (failure) errors.report(failure, "Could not close the repository");
    }
  }

  /** Where the user was last: written as it changes, not only on the way out, because a
      crash is exactly the case this is meant to survive. */
  $effect(() => {
    const root = repository.current?.root;
    const oid = commit.oid;
    // Tracks the selection, not the session it writes it into (R-93).
    if (root) untrack(() => session.setSelected(root, oid));
  });

  /** Closing throws away whatever is only in the window: an edited hook, a resolution
      nobody wrote yet, text typed in a dialog. Everything else is already on disk or in the
      draft store. */
  function unsavedWork(): string | null {
    return unsavedSummary({
      hook: hooks.dirty ? hooks.editing : null,
      merge: conflicts.unsaved ? conflicts.path : null,
      edited: diffEdit.dirty ? diffEdit.target : null,
      // The Hooks dialog is dirty for the same hook, which is named already.
      dialogs: modals.unsaved.filter((title) => !(hooks.dirty && title === "Hooks")),
    });
  }

  /** The footer's Cancel. `false` back means it ended or never reached git meanwhile. */
  function cancelNetworkOperation(): void {
    const id = cancellable(networkOps);
    if (id === null) return;
    void cancelNetwork(id).catch((err) => errors.report(err, "Could not cancel the operation"));
  }

  async function resumeProbes(update: boolean) {
    await exitOperations(false, update).catch((err) => errors.report(err, "Could not resume background fetches"));
  }

  async function askExit(source: ExitSource, confirm: boolean, update = false): Promise<boolean> {
    let checked = false;
    let approved = false;
    try {
      const ready = await exitFlow.ask(source, confirm, async () => {
        try {
          const pending = await exitOperations(true, update);
          checked = true;
          return pending;
        } catch (err) {
          errors.report(err, "Could not check running operations");
          if (checked) throw err;
          return [];
        }
      });
      approved = ready && checked && (exitFlow.forced || (await exitOperations(true, update)).length === 0);
      return approved;
    } catch (err) {
      errors.report(err, "Could not check running operations");
      return false;
    } finally {
      if (checked && !approved) await resumeProbes(update);
    }
  }

  async function mayClose(): Promise<boolean> {
    const source = exitFlow.takeSource();
    flushTrace();
    session.persist();
    await Promise.all([layout.saved(), settings.saved()]);
    const what = unsavedWork();
    const question = { title: "Unsaved Work", message: `${what} Close anyway?`, confirm: "Close", warning: true };
    if (what && !(await confirmation.ask(question))) return false;
    // Someone who just said "close anyway" has been asked once already.
    const confirm = what ? false : settings.current.confirmExit;
    return askExit(source, confirm);
  }

  /** Installing an update restarts the app, which loses the same things closing does and
      stops whatever git runs. The plugin exits on its own on Windows, past `RunEvent::Exit`. */
  async function mayInstallUpdate(): Promise<boolean> {
    const what = unsavedWork();
    const question = { title: "Unsaved Work", message: `${what} Restart anyway?`, confirm: "Restart", warning: true };
    if (what && !(await confirmation.ask(question))) return false;
    flushTrace();
    session.persist();
    await Promise.all([layout.saved(), settings.saved()]);
    // Asks only while operations run: "Exit When Done" installs once they are over.
    if (!(await askExit("command", false, true))) return false;
    const { getAllWindows } = await import("@tauri-apps/api/window");
    if (await hasOpenChild(await getAllWindows()) || unsavedWork() !== what) {
      notices.inform("Update postponed", "Finish your work and close other Cogit windows, then check for updates again.");
      return false;
    }
    return true;
  }

  /** No close request is pending here, so the window is destroyed rather than closed:
      closing would ask the same question a second time. */
  async function onSessionEnding() {
    flushTrace();
    session.persist();
    await Promise.all([layout.saved(), settings.saved()]);
    if (!(await askExit("system", settings.current.confirmExit))) return;
    const { getCurrentWindow } = await import("@tauri-apps/api/window");
    await getCurrentWindow().destroy();
  }

  function answerExit(action: ExitAction, dontShowAgain: boolean) {
    const stored = exitFlow.answer(action, dontShowAgain, settings.current.confirmExit);
    if (stored !== null) void settings.set("confirmExit", stored);
  }

  const exitNames = $derived(
    new Map(repository.openRepos.map((entry) => [entry.repo.valueOf(), entry.name])),
  );

  /** A folder dropped on the window is a repository to open. Anything that is not one is
      refused by the backend and reported like any other failed open. */
  // A save in the Diff panel's editor reads the status and the Files list again at once,
  // without waiting for the watcher.
  diffEdit.onSaved = (path) => void afterWorkingTreeChange([path]);

  /** The window is already in front: show the repository, and the Errors window on a failure. */
  async function onNotificationClicked(event: import("$lib/ipc").NotificationClicked) {
    const open = event.repo === null ? undefined : repository.openRepos.find((each) => each.repo.valueOf() === event.repo?.valueOf());
    if (open && repository.current?.root !== open.root) await activate(open.root);
    if (event.failed) await openErrorsWindow().catch((err) => errors.report(err, "Could not open the Errors window"));
  }

  /** `cogit <path>`, `cogit log`, `cogit blame`: this process's command line and each one
      another `cogit` hands over, once startup has read the settings, one at a time. */
  let allowLaunches = () => {};
  const launchesAllowed = new Promise<void>((resolve) => (allowLaunches = resolve));
  let launchQueue: Promise<void> = Promise.resolve();
  let launched = false;
  function runLaunches(): Promise<void> {
    launchQueue = launchQueue.then(async () => {
      await launchesAllowed;
      const requests = await takeLaunchRequests().catch((err) => {
        errors.report(err, "Could not read the command line");
        return [];
      });
      if (requests.length === 0) return;
      launched = true;
      if (welcome.open) welcome.close();
      for (const request of requests) {
        await runLaunch(request, {
          repositoryKeys,
          openInList: openRepository,
          activate,
          refreshList: () => repository.refreshList(),
          report: (err, title) => errors.report(err, title),
          shown: () => repository.current?.repo ?? null,
          investigate: (repo, path) => openInvestigate(repo, path, null),
          blame: (repo, path) => openBlame(repo, path, "HEAD"),
        });
      }
    }).catch((err) => errors.report(err, "Could not open what the command line asked for"));
    return launchQueue;
  }

  function onDragDrop(event: import("@tauri-apps/api/webview").DragDropEvent) {
    if (event.type === "enter") dropping = true;
    else if (event.type === "leave") dropping = false;
    else if (event.type === "drop") {
      dropping = false;
      void openDropped(droppedRepositories(event.paths), {
        openInList: openRepository,
        activate,
        refreshList: () => repository.refreshList(),
        report: (err, title) => errors.report(err, title),
      });
    }
  }

  // The rows of Repositories are read in the background, never while the repository on
  // screen is busy (R-353).
  repoPulse.setBusy(
    () =>
      running.size > 0 ||
      repository.busy ||
      repository.checking ||
      network.running !== null ||
      networkActions?.bulkProgress() !== undefined ||
      graph.loading,
  );
  $effect(() =>
    repoPulse.setOwned(
      shownRowRoot({
        current: repository.current?.root ?? null,
        moduleOwnerRoot: submodules.ownerRoot,
        openModule: submodules.open,
        worktreeOwnerRoot: worktrees.ownerRoot,
      }),
      repository.current ? summaryPulse(repository.current) : null,
    ),
  );

  /** The other worktrees' folders have no watcher: their marks are read again when the
      window comes back and, while it has focus, once a minute or less often when a read
      costs more (R-1008). */
  const worktreesUnwatched = $derived(othersToWatch(worktrees.entries));
  async function revisitWorktrees(): Promise<void> {
    const id = repository.current?.repo;
    if (id && worktreesUnwatched) await worktrees.refresh(id);
  }
  $effect(() => {
    if (!worktreesUnwatched) return;
    return repeatAfter(revisitWorktrees, () => !document.hidden && document.hasFocus(), revisitDelay);
  });
  $effect(() => {
    if (!settings.current.pollClosed) return;
    const timer = setInterval(() => repoPulse.checkClosed(), 60_000);
    return () => clearInterval(timer);
  });

  const lastGc = new Map<string, number>();
  $effect(() => {
    if (!settings.current.idleGc) return;
    let active = Date.now();
    const touch = () => { active = Date.now(); };
    const events = ["pointerdown", "keydown", "wheel", "pointermove"];
    for (const name of events) window.addEventListener(name, touch, { passive: true });
    const timer = setInterval(() => {
      const current = repository.current;
      if (!current || banner || repoPulse.busy || Date.now() - active < 300_000) return;
      if (Date.now() - (lastGc.get(current.root) ?? 0) < 3_600_000) return;
      lastGc.set(current.root, Date.now());
      void runMaintenance(current.repo, "gc", { ...gcOptions(null, []), automatic: true }, () => {})
        .catch(err => errors.report(err, "Automatic maintenance failed"));
    }, 60_000);
    return () => {
      clearInterval(timer);
      for (const name of events) window.removeEventListener(name, touch);
    };
  });

  $effect(() => repoPulse.fetchEvery(settings.current.backgroundFetchMinutes));
  // Only the repository on screen is watched; the rest are the pulse's (R-351).
  const shownRepository = new ShownRepository(showRepository);
  $effect(() => shownRepository.set(repository.current?.repo ?? null));

  /** One subscription for everything the window hears from outside itself. */
  $effect(() =>
    connect({
      repoChanged: onDiskChange,
      watchLimited: onWatchLimited,
      backendChanged: onBackendChanged,
      operationChanged: (event) => {
        running = applyOperation(running, event);
        networkOps = trackCancellable(networkOps, event);
        exitFlow.observe(event);
        operationNotices.observe(
          event,
          (id) => repository.openRepos.find((open) => open.repo.valueOf() === id.valueOf())?.name ?? null,
          () => taskbar.focused,
        );
      },
      avatarReady: (email) => void avatars.refresh(email),
      mergeResolved: (event) =>
        void answerMergeResolved(event, {
          shown: () => repository.current?.repo ?? null,
          resolvedElsewhere: (path) => conflicts.resolvedElsewhere(path),
          reload: () => afterWorkingTreeChange(),
        }),
      repoWritten: (event) => {
        const id = repository.current?.repo;
        if (id?.valueOf() === event.repo.valueOf()) void afterCommitElsewhere(id);
      },
      revealCommit: (event) => {
        if (repository.current?.repo.valueOf() !== event.repo.valueOf()) return;
        stashView.clear();
        void commit.select(event.repo, event.oid);
        graph.requestReveal(event.oid);
      },
      commandRecorded: (event) => void output.notice(event),
      closeRequested: mayClose,
      sessionEnding: () => void onSessionEnding(),
      dragDrop: onDragDrop,
      notificationClicked: (event) => void onNotificationClicked(event),
      launchRequested: () => void runLaunches(),
    }),
  );

  /** The Errors window's Show conflicts: the first conflicted file of that repository opens
      in the files panel's three-sided preview. */
  async function showConflictsOf(root: string) {
    const current = repository.current;
    if (!current || current.root !== root) return;
    await conflicts.refresh(current.repo);
    if (repository.current?.repo !== current.repo) return;
    const first = conflicts.paths[0];
    if (first) await openWorktreeDiff(first);
  }

  /** The Errors window's Pull, after a push the remote refused as behind: the toolbar's Pull. */
  async function pullFromErrors(root: string) {
    if (repository.current?.root !== root) return;
    await networkActions?.pullNow();
  }

  $effect(() => {
    const root = repository.current?.root ?? null;
    untrack(() => errorWindow.setActiveRoot(root));
  });

  // The Errors window sends its choices here; failed commands anywhere reach its queue.
  $effect(() => {
    const pending = errorWindow.own({
      showConflicts: (root) => void showConflictsOf(root),
      pull: (root) => void pullFromErrors(root),
    });
    return () => void pending.then((stop) => stop());
  });

  // A warning about conflicts goes with the conflicts.
  $effect(() => {
    const shown = repository.current;
    // Only a list that was read for this repository says "resolved"; right after a switch
    // the list is empty because it was cleared, and the warning is still true.
    const none = conflicts.listedFor === shown?.repo && conflicts.paths.length === 0;
    if (shown && none) untrack(() => errorWindow.conflictsResolved(shown.root));
  });

  // A warning is worth a glance, not a dismissal: every commit on Windows produces one
  // about line endings, and a toast that waits to be clicked becomes a second thing to
  // clean up after each commit.
  $effect(() => {
    if (!output.warning) return;
    const timer = setTimeout(() => output.dismissWarning(), 8_000);
    return () => clearTimeout(timer);
  });

  /** Only the operations that mean the same thing when run again. Deleting a branch
      that is already gone is not a retry, it is a second, different failure. */
  function retryFor(entry: import("$lib/ipc").GitOutput): (() => void) | undefined {
    const kind = retryOf(entry, repository.current?.root ?? null, network.primary);
    if (kind === null) return undefined;
    return () => {
      output.close();
      void networkActions?.run(kind);
    };
  }


  $effect(() => {
    const pending = onMenuCommand((id) => {
      pushMenuState(true);
      // The Welcome dialog is a modal, so its own menu answers before the modal check.
      if (id === WELCOME_FORGET) return forgetWelcomeTarget();
      if (id === WELCOME_FORGET_MISSING) return forgetMissingWelcome();
      if (id === "select-all") return selectAllFromMenu();
      if (!menuCommandRuns(id, modals)) return;
      if (id === "toolbar-preferences") return openSettings("toolbar");
      if (userTools.runMenu(id)) return;
      if (ciStatus.runMenu(id)) return;
      if (refActions?.run(id)) return;
      if (refGroupActions?.run(id)) return;
      if (selectionActions?.run(id)) return;
      if (bisectActions?.run(id)) return;
      if (runGroupCommand(id)) return;
      if (runTabCommand(id)) return;
      if (runRepoCommand(id)) return;
      if (worktreeActions?.run(id)) return;
      if (runFileCommand(id)) return;
      if (runRefCommand(id)) return;
      if (runTodoCommand(id)) return;
      const actionId = tabAlternate(id) ?? id;
      const command = palette.find((entry) => entry.id === actionId);
      if (!command) return;
      // A command that cannot run says why instead of doing nothing (Ctrl+K with no
      // repository open, R-772).
      if (command.unavailable) return notices.inform(command.title, command.unavailable);
      runCommand(command, false);
    });
    return () => void pending.then((unlisten) => unlisten());
  });

  /** P0: what the renderer is holding, sampled into the profile log every ten seconds.
      Debug builds only — the DOM walk is not free, and nobody reads `kind=mem` in a
      release. The counters are read inside the callback, which runs off the interval and
      so outside the tracking context: the probe must not restart whenever the graph grows. */
  $effect(() => {
    if (!import.meta.env.DEV) return;

    return startMemoryProbe(
      browserSources(liveListeners, () => ({
        graphRows: graph.total,
        graphLoadedRows: graph.loadedRows(),
        avatarRows: avatars.rows.size,
        overlapRows: overlap.rows.size,
        diffHunks: diff.hunks.length,
        commitFiles: commit.files.length,
        outputEntries: output.entries.length,
        openRepos: repository.openRepos.length,
      })),
      (taken) => void reportMemory(taken),
    );
  });

  const sendMenuState = menuStatePusher((disabled, checked) => setMenuState(disabled, checked));

  /** A rebuilt bar starts with every tick cleared, so this runs again after a keymap save;
      and after a menu command, since muda flips a clicked tick on its own. */
  function pushMenuState(resend = false) {
    const checked = checkedIds({
      panels: PANELS.filter((panel) => layout.visible(panel)),
      output: output.open,
      maximized: layout.maximized !== null,
      perspective: layout.active,
      windowLayout: layout.activeLayout,
    });
    sendMenuState(disabledIds(palette), checked, { resend });
  }

  // The native menu is not reactive, so the derived state is pushed to it. muda flips a
  // tick itself when the item is clicked, so this also puts the wrong one back.
  $effect(pushMenuState);
</script>

<!-- A closed repository has no watcher: its row is read again when the user comes back. -->
<svelte:window
  bind:innerHeight={windowHeight}
  onkeydowncapture={(event) => runPageShortcut(event, true)}
  {onkeydown}
  onfocus={() => {
    repoPulse.revisit();
    void revisitWorktrees();
  }}
/>

<TooltipLayer />
{#if unsavedPrompt.open}
  <UnsavedDialog
    title={unsavedPrompt.open.title}
    path={unsavedPrompt.open.path}
    cancellable={unsavedPrompt.open.cancellable}
    onanswer={(choice) => unsavedPrompt.answer(choice)}
  />
{/if}

<div class="app">
  <Toolbar
    facts={toolbarFacts}
    menus={toolbarMenus}
    layout={toolbar.layout}
    oncontext={(x, y) =>
      void popupContextMenu(
        [{ id: "toolbar-preferences", label: "Toolbar Preferences…", enabled: true }],
        x,
        y,
      ).catch(() => {})}
    undoable={lastUndo?.description}
    handlers={repo
      ? {
          undo: actions.undo,
          stash: actions.stash,
          "stash-selection": actions["stash-selection"],
          "quick-stash-all": () => quickStashAll(),
          "quick-stash-selection": () => stashSelected(false),
          "apply-stash": () => applyNewestStash(),
          tag: actions.tag,
          "push-to": () => refActions?.pushToCurrent(),
          pull: actions.pull,
          push: actions.push,
          "pull-defaults": actions["pull-defaults"],
          "push-defaults": actions["push-defaults"],
          sync: () => networkActions?.syncNow(),
          "sync-order": (order) =>
            networkActions?.syncNow(order === "pushThenPull" ? "pushThenPull" : "pullThenPush"),
          "fetch-remote": (remote) => networkActions?.fetchRemotes(remote ? [remote] : []),
          "fetch-remotes": () => networkActions?.fetchRemotes(network.remotes),
          "pull-scope": (scope) =>
            void toolbar.set("pullScope", scope === "all" ? "all" : "current"),
          "delete-merged": () =>
            void toolbar.set("deleteMergedAfterPull", !toolbar.prefs.deleteMergedAfterPull),
          stage: actions.stage,
          unstage: actions.unstage,
          discard: () => void discardFromToolbar(targetsOf("discard", toolbarFacts)),
          merge: () => mergeSelected(),
          rebase: () => rebaseSelected(),
          "rebase-i": actions["rebase-i"],
        }
      : {}}
  />

  {#if settings.current.showRepositoryTabs && session.repositories.length}
    <RepositoryTabs active={activeTabRoot} onselect={selectTab} onclose={(root) => void closeTabs(root, "this")} oncontext={tabContext} />
  {/if}

  {#if banner && !shown.graph}
    <StateBanner {banner} busy={repository.busy || bannerAction.busy} onaction={runBannerAction} />
  {/if}

  <div class="workspace" bind:clientWidth={workspaceWidth}>
    {#if emptyStateVisible(repository.phase, repository.ready)}
      <StartScreen
        listed={listedRepos(repository.openRepos, repoList.list).length}
        onopen={() => void pickRepository()}
        onclone={() => void openCloneWizard()}
      />
    {/if}
    <div
      hidden={!leftColumn} class="left-column"
      bind:clientHeight={leftColumnHeight}
      style:flex={shown.diff || topRow ? `0 1 ${fractions.leftColumn * 100}%` : "1 1 auto"}
    >
      <div
        hidden={!reposColumn} class={["repos-column", {
          grow: !shown.refs,
          "with-repos": shown.repositories,
          "with-worktrees": shown.worktrees,
        }]}
        bind:this={reposColumnEl}
        style:flex={shown.refs ? `0 0 ${fractions.repositories * 100}%` : undefined}
      >
      <div
        hidden={!shown.repositories} class="pane grow"
        role="region"
        aria-label={PANEL_TITLES.repositories}
        onpointerdown={() => (focused = "repositories")}
      >
        <Panel
          title="Repositories"
          active={focused === "repositories"}
          count={listedRepos(repository.openRepos, repoList.list).length}
          stale={stale.has("repositories")}
        >
          {#snippet actions()}
            <RepoListActions
              {opening}
              bind:filter={repoFilter}
              onopen={() => void pickRepository()}
              onremote={() => void pickRepository(true)}
              onscan={openScan}
              onaddgroup={askAddGroup}
            />
          {/snippet}
          <RepositoriesPanel
            bind:this={repositoriesPanel}
            {disconnected}
            filter={repoFilter}
            onselect={(entry) => void selectRepository(entry)}
            oncontext={(row, x, y) => void repoContext(row, x, y)}
            onreopen={reopen}
            onmarked={(roots) => (markedRepos = roots)}
            ongroupcontext={(id, x, y) => void groupContext(id, x, y)}
            onopenmodule={(row) => void openModule(row)}
            onopenforeignmodule={(root, row) => void openForeignModule(root, row)}
            onmodulecontext={(row, x, y, root) => void moduleContext(row, x, y, root)}
          />
        </Panel>
      </div>
      {#if shown.repositories && shown.worktrees}
      <Splitter
        direction="horizontal"
        value={1 - fractions.worktreesHeight}
        label="Resize worktrees panel"
        extent={leftColumnHeight}
        onchange={(d) =>
          layout.set(
            "worktreesHeight",
            bottomPaneAfterDrag(fractions.worktreesHeight, d, leftColumnHeight, WORKTREES_MIN_PX),
          )}
        onreset={() => layout.resetOne("worktreesHeight")}
      />
      {/if}
      <div
        hidden={!shown.worktrees} class={["pane worktrees-pane", { grow: !shown.repositories }]}
        style:flex={shown.repositories ? `0 1 ${fractions.worktreesHeight * leftColumnHeight}px` : undefined}
        role="region"
        aria-label={PANEL_TITLES.worktrees}
        onpointerdown={() => (focused = "worktrees")}
      >
        <Panel
          title="Worktrees"
          active={focused === "worktrees"}
          view={panelState}
          count={linkedCount(worktrees.entries)}
          countTitle="Linked worktrees; the main worktree is listed too but not counted"
        >
          {#snippet actions()}
            {#if repo}
              {const pruneAll = $derived(pruneAllButton(worktrees.entries))}
              <button
                type="button"
                class={["btn sm worktrees-more", { shown: worktreesFolded }]}
                title="Worktree actions"
                aria-label="Worktree actions"
                onclick={(event) => void worktreeActions?.headerMenu(event.currentTarget)}><Icon name="more" /></button
              >
              <span
                class={["worktrees-wide", { folded: worktreesFolded }]}
                aria-hidden={worktreesFolded}
                {@attach (node) => foldActions(node, (folded) => (worktreesFolded = folded))}
              >
                <button
                  type="button"
                  class="btn sm"
                  tabindex={worktreesFolded ? -1 : 0}
                  title="Add Worktree…"
                  onclick={() => worktreeActions?.openAdd()}>Add…</button
                >
                <button
                  type="button"
                  class="btn sm"
                  tabindex={worktreesFolded ? -1 : 0}
                  disabled={pruneAll.disabled}
                  title={pruneAll.tip}
                  onclick={() => void worktreeActions?.pruneAll()}>{pruneAll.label}</button
                >
              </span>
            {/if}
          {/snippet}
          <WorktreesPanel
            onopen={(entry) => void openWorktreeRow(entry)}
            oncontext={(entry, x, y) => void worktreeActions?.context(entry, x, y)}
            onprune={(entry) => void worktreeActions?.prune(entry)}
            onrepair={(entry) => void worktreeActions?.repair(entry)}
            onremove={(entry) => worktreeActions?.remove(entry)}
          />
        </Panel>
      </div>
      </div>
      {#if reposColumn && shown.refs}
      <Splitter
        direction="horizontal"
        value={fractions.repositories}
        label="Resize repositories panel"
        extent={leftColumnHeight}
        onchange={(d) =>
          layout.set("repositories", floorFraction(fractions.repositories + d, leftColumnHeight, reposColumnMinPx()))}
        onreset={() => layout.resetOne("repositories")}
      />
      {/if}

      <div hidden={!shown.refs} class="pane grow" role="region"
        aria-label={PANEL_TITLES.refs}
        onpointerdown={() => (focused = "refs")}>
        <Panel
          title="Branches"
          active={focused === "refs"}
          stale={stale.has("refs")}
          view={panelState}
          count={repo?.branches.length}
        >
          {#snippet actions()}
            {#if repo}
              <input
                class="ref-filter"
                type="search"
                bind:value={refFilter}
                placeholder="Filter refs or oid"
                aria-label="Filter references"
              />
              <RefSortButtons />
            {/if}
          {/snippet}
          <ReferencesPanel
            input={refTreeBase}
            filter={refFilter}
            onvisible={() => void reloadGraph()}
            onselect={selectRef}
            onactivate={activateRef}
            oncontext={(node, x, y) => void refContext(node, x, y)}
            ongroupcontext={(nodes, x, y) => void selectionActions?.refsContext(nodes, x, y)}
            onhover={(node) => { refActions?.prefetchNode(node); }}
            ondrop={onRefDrop}
          />
        </Panel>
      </div>
    </div>
    {#if leftColumn && (topRow || shown.diff)}
    <Splitter
      direction="vertical"
      value={fractions.leftColumn}
      label="Resize left column"
      extent={workspaceWidth}
      onchange={(d) => resizeLeftColumn(layout, d, workspaceWidth, graphMinPx())}
      onreset={() => layout.resetOne("leftColumn")}
    />
    {/if}
    <div
      hidden={!(topRow || shown.diff)} class={["right-area", { "diff-beside": diffBeside }]}
      bind:clientWidth={rightAreaWidth}
      style:min-width={shown.graph ? (filesColumn ? `calc(${graphMin} + var(--files-column-min) + var(--w-splitter))` : graphMin) : undefined}
      bind:clientHeight={rightAreaHeight}
    >
      <div
        hidden={!topRow} class="top-row"
        bind:clientWidth={topRowWidth}
        style:flex={shown.diff ? `0 0 ${fractions.topRow * 100}%` : "1 1 auto"}
        style:min-height={shown.graph ? GRAPH_PANEL_MIN_HEIGHT : undefined}
      >
        <div
          hidden={!shown.graph} class={["pane", { grow: !shown.files }]}
          style:flex={shown.files ? `0 1 ${fractions.graph * 100}%` : undefined}
          style:min-width={graphMin}
          style:min-height={GRAPH_PANEL_MIN_HEIGHT}
          bind:this={graphPane}
          role="region"
        aria-label={PANEL_TITLES.graph}
        onpointerdown={() => (focused = "graph")}
        >
          <Panel
            title="Graph &amp; History"
            surface="editor"
            active={focused === "graph"}
            view={panelState}
            count={graph.total}
            busy={graph.loading}
            stale={stale.has("graph")}
          >
            {#snippet actions()}
              {#if repo}
                <GraphHeader
                  onchange={filterGraph}
                  matches={graph.total}
                  query={graph.query}
                  onpreferences={() => openSettings("graph")}
                />
              {/if}
            {/snippet}
            {#if describeSkipped(graph.skipped)}
              <p class="graph-skipped" role="status">{describeSkipped(graph.skipped)}</p>
            {/if}
            <GraphPanel
              {progress}
              ondrop={onRefDrop}
              oncontext={(oid, x, y) => void commitContext(oid, x, y)}
              ongroupcontext={(oids, x, y) => void selectionActions?.commitsContext(oids, x, y)}
              onhover={(id, oid, ondetails) => refActions?.prefetch(id, oid, ondetails)}
              {banner}
              busy={repository.busy || bannerAction.busy}
              onbanneraction={runBannerAction}
              onworktreecontext={(x, y) => void refActions?.worktreeContext(x, y)}
              ontodocontext={(step, x, y) => void todoContext(step, x, y)}
              onrefcontext={(label, oid, x, y) => void refActions?.labelContext(label, oid, x, y)}
              onactivate={(oid) => refActions?.checkOutCommit(oid)}
              onrefactivate={(label, oid) => refActions?.checkOutLabel(label, oid)}
              onclearfilter={() => filterGraph(parseQuery(""))}
            />
          </Panel>
        </div>
        {#if shown.graph && filesColumn}
        <Splitter
          direction="vertical"
          value={fractions.graph}
          label="Resize graph panel"
          extent={topRowWidth}
          onchange={(d) =>
            layout.set("graph", floorFraction(fractions.graph + d, topRowWidth, graphMinPx()))}
          onreset={() => layout.resetOne("graph")}
        />
        {/if}

        <!-- Basis 0, not auto: the table inside (Show directories drops the Path column) must not
             move the split with the Graph panel. -->
        <div
          hidden={!filesColumn} class={["files-column", { grow: !shown.graph }]}
          bind:this={filesColumnEl}
          bind:clientHeight={filesColumnHeight}
          style:flex={shown.graph ? `1 1 0` : undefined}
        >
        <div
          hidden={!shown.files} class={["pane", { grow: !(shown.commit && onWorkingTree) }]}
          style:flex={shown.commit && onWorkingTree ? "1 1 0" : undefined}
          role="region"
          aria-label={PANEL_TITLES.files}
          onpointerdown={() => (focused = "files")}>
          <Panel
            title="Files"
            active={focused === "files"}
            view={panelState}
            count={filesCount}
            stale={stale.has("files")}
          >
            <FilesPanel
              view={panelView(repository.phase)}
              activePanel={focused === "files"}
              {onWorkingTree}
              onviewchange={(next) => {
                const again = readsAgain(filesView.current, next);
                filesView.set(next);
                if (repo && again) void worktree.load(repo.repo);
              }}
              onopenworktree={openWorktreeDiff}
              onopenstaged={openStagedDiff}
              onopencommit={openDiff}
              onopenstash={openStashDiff}
              onopencompare={openCompareDiff}
              onopenwindow={(path) => openInWindow(path, compareView.showing(commit.oid) ? compareView.spec : diff.spec)}
              onopenrow={openRow}
              onopenpast={(path) => follow(path, commitRoute(isModulePath(path, [commit.files]) ? "submodule" : "plain", commit.oid))}
              onmask={(mask) => (fileMask = mask)}
              onshownstaged={(paths) => (shownStaged = paths)}
              onmarked={(paths, bySection) => {
                markedFiles = paths;
                markedBySection = bySection;
              }}
              oncount={(count) => (filesCount = count)}
              oncontext={fileContext}
            />
          </Panel>
        </div>
        {#if shown.files && shown.commit && onWorkingTree}
        <Splitter
          direction="horizontal"
          value={1 - fractions.commitHeight}
          label="Resize commit message panel"
          extent={rightAreaHeight}
          onchange={(d) =>
            layout.set(
              "commitHeight",
              commitHeightAfterDrag(fractions.commitHeight, d, rightAreaHeight, filesColumnHeight, FILES_MIN_PX, COMMIT_MIN_PX),
            )}
          onreset={() => layout.resetOne("commitHeight")}
        />
        {/if}

        <div hidden={!(shown.commit && onWorkingTree)} class={["pane commit-pane", { grow: !shown.files }]} role="region"
          style:flex={shown.files ? `0 1 ${fractions.commitHeight * rightAreaHeight}px` : undefined}
          aria-label={PANEL_TITLES.commit}
          onpointerdown={() => (focused = "commit")}>
          <Panel
            title="Commit Message"
            active={focused === "commit"}
            view={panelState}
            count={worktree.staged.length}
            stale={stale.has("commit")}
          >
            <CommitPanel {scope} {template} prefix={commitPrefix} oncommit={commitStaged} />
          </Panel>
        </div>
        </div>
      </div>
      {#if topRow && shown.diff}
      <Splitter
        direction={diffBeside ? "vertical" : "horizontal"}
        value={fractions.topRow}
        label="Resize diff panel"
        extent={diffBeside ? rightAreaWidth : rightAreaHeight}
        onchange={resizeDiff}
        onreset={() => layout.resetOne("topRow")}
      />
      {/if}

      <div hidden={!shown.diff} class="pane grow" role="region"
        aria-label={PANEL_TITLES.diff}
        onpointerdown={() => (focused = "diff")}>
        <Panel title="Diff" surface="editor" active={focused === "diff"} view={panelState} stale={stale.has("diff")}>
          <DiffPanel
            active={focused === "diff"}
            onlinecontext={diffLineContext}
            onlinepick={pickToolLine}
            oninitsubmodule={initSubmoduleAt}
            onstage={(keys, reverse) => void stageLines(keys, reverse)}
            onblame={() => void showBlame()}
            onwhitespace={(mode) => {
              const id = repository.current?.repo;
              if (id) void diff.setWhitespace(id, mode);
            }}
            onexpand={(whole) => {
              const id = repository.current?.repo;
              if (id) void diff.expand(id, whole);
            }}
            onresolve={(side) => {
              const id = repository.current?.repo;
              if (id) void conflicts.take(id, side).then(() => afterWorkingTreeChange());
            }}
            onpopoutmerge={() => {
              const id = repository.current?.repo;
              if (id && conflicts.path) openSolverAt(conflicts.path);
            }}
            onresolveText={async (text) => {
              const id = repository.current?.repo;
              if (!id || !(await conflicts.write(id, text))) return false;
              await afterWorkingTreeChange();
              return true;
            }}
          >
            {#snippet fallback()}
              <CommitDetailsPane />
            {/snippet}
          </DiffPanel>
        </Panel>
      </div>
    </div>
    </div>

  {#if output.open}
    <div class="output-dock">
      <Splitter
        direction="horizontal"
        value={1 - fractions.outputHeight}
        label="Resize output panel"
        extent={windowHeight}
        onchange={dragOutput}
        onend={endOutputDrag}
        onreset={() => layout.resetOne("outputHeight")}
      />
      {#if !outputDrag?.collapsed}<OutputPanel height={Math.max(OUTPUT_MIN_PX, Math.min(fractions.outputHeight * windowHeight, windowHeight - OUTPUT_ROOM_PX))} />{/if}
    </div>
  {/if}

  {#if finderOpen}
    <FindObject
      results={finder.results}
      busy={finder.busy}
      onquery={(text) => void runFind(text)}
      onpick={pickFound}
      onclose={() => (finderOpen = false)}
    />
  {/if}

  {#if paletteOpen}
    <CommandPalette
      commands={withShortcuts(palette, { ...menuKeys, ...userToolKeys }, ON_MAC)}
      recent={recentCommands}
      onrun={runCommand}
      onclose={() => (paletteOpen = false)}
    />
  {/if}

  {#if dropMenu}
    <DropMenu
      actions={dropMenu.actions}
      none="Nothing to do with {nameOf(dropMenu.source)} on {nameOf(dropMenu.target)}"
      x={dropMenu.x}
      y={dropMenu.y}
      onpick={(action) => void runDropAction(action)}
      onclose={() => (dropMenu = null)}
    />
  {/if}

  {#if rebaseOpen}
    <RebaseEditor
      base={rebaseBase}
      plan={rebasePlan}
      published={rebasePublished}
      busy={rebaseBusy}
      onplan={(next) => (rebasePlan = next)}
      paused={rebasePaused}
      onpaused={(next) => (rebasePaused = next)}
      onrun={() => void runRebase()}
      onclose={() => (rebaseOpen = false)}
    />
  {/if}

  <RefActions
    desktopBlock={activeDesktopBlock}
    bind:this={refActions}
    {afterRefChange}
    afterMutation={() => afterMutation()}
    {mutate}
    {reloadGraph}
    {checkOut}
    {openSplit}
    openSplitCommit={(oid) => openSplitCommit(oid)}
    {openRebase}
    openAddWorktree={(origin) => worktreeActions?.openAdd(origin)}
    rollbackTree={() => rollbackFiles([])}
  />
  <BisectActions bind:this={bisectActions} {afterRefChange} />

  <SelectionActions bind:this={selectionActions} input={refTreeInput} {afterRefChange} {reloadGraph} />

  <RefGroupActions
    bind:this={refGroupActions}
    input={refTreeInput}
    {afterRefChange}
    {afterFetch}
    {reloadGraph}
    addTag={() => void refActions?.addTag(null)}
  />

  {#if split}
    <SplitOffDialog
      oid={split.oid}
      changed={split.changed}
      published={split.published}
      busy={splitBusy}
      onsplit={(paths, message, first) => void runSplit(paths, message, first)}
      onclose={() => (split = null)}
    />
  {/if}

  {#if splitting && splitting.repo === repo?.repo}
    {#key splitting}
      <SplitCommitDialog
        oid={splitting.oid}
        message={splitting.message}
        files={splitting.files}
        published={splitting.published}
        busy={splittingBusy}
        readDiff={previewSplitFile}
        onsplit={(parts) => void runSplitCommit(parts)}
        onclose={() => (splitting = null)}
      />
    {/key}
  {/if}

  {#if hooks.open}
    <HooksPanel
      overview={hooks.overview}
      editing={hooks.editing}
      body={hooks.body}
      onedit={(name) => {
        const id = repository.current?.repo;
        if (id) void hooks.edit(id, name);
      }}
      onbody={(text) => (hooks.body = text)}
      onsave={() => {
        const id = repository.current?.repo;
        if (id) void hooks.save(id);
      }}
      oncancel={() => (hooks.editing = null)}
      ontoggle={(name, enabled) => {
        const id = repository.current?.repo;
        if (id) void hooks.toggle(id, name, enabled);
      }}
      onadopt={(path) => {
        const id = repository.current?.repo;
        if (id) void hooks.adopt(id, path);
      }}
      onrun={(name) => {
        const id = repository.current?.repo;
        if (id) void hooks.dryRun(id, name);
      }}
      lastRun={hooks.lastRun}
      running={hooks.running}
      bypasses={hooks.bypasses}
      presets={hooks.presets}
      showPresets={hooks.showPresets}
      ontogglepresets={() => (hooks.showPresets = !hooks.showPresets)}
      oninstall={(id) => {
        const repo = repository.current?.repo;
        if (repo) void hooks.install(repo, id);
      }}
      onexport={(hook) => {
        const repo = repository.current?.repo;
        if (!repo) return;
        void prompt
          .ask({
            title: "Save as preset",
            label: `A name for the preset made from ${hook}`,
            value: hook,
            confirm: "Save",
            validate: presetNameProblem,
          })
          .then((name) => {
            if (name !== null) void hooks.export(repo, hook, name);
          });
      }}
      onremovepreset={(id) => {
        const repo = repository.current?.repo;
        if (repo) void hooks.removeOwn(repo, id);
      }}
      onclose={() => hooks.close()}
      dirty={hooks.dirty}
    />
  {/if}

  {#if settingsOpen && SettingsPanel}
    <SettingsPanel
      value={settings.current}
      {terminals}
      keymap={settings.keymap}
      bindings={settings.bindings}
      onapply={(next, keys) => void applySettings(next, keys)}
      onrevert={() => void revertSettings()}
      onusegit={(path) => void switchGit(path)}
      onclose={() => (settingsOpen = false)}
      ignored={health.ignored}
      onunignore={(root, warning) => void health.unignore(root, warning).catch(err => errors.report(err, "Could not reset the warning"))}
      start={settingsStart}
      toolbarLayout={toolbar.layout}
      ontoolbar={(next) => void toolbar.setLayout(next)}
    />
  {/if}

  {#if ignoreEdit}
    <IgnoreEditor
      repo={ignoreEdit.repo}
      dir={ignoreEdit.dir}
      onclose={() => (ignoreEdit = null)}
      onsaved={() => void afterWorkingTreeChange()}
    />
  {/if}

  {#if configEdit}
    <ConfigEditor
      title={configEdit.scope === "repository" ? "Edit Git Config — Repository" : "Edit Git Config — User"}
      file={configEdit.file}
      problem={configEdit.problem}
      saving={configEdit.saving}
      onsave={(text) => void saveConfig(text)}
      oncancel={() => (configEdit = null)}
    />
  {/if}

  {#if exitFlow.prompt}
    <ExitDialog
      source={exitFlow.prompt.source}
      variant={exitFlow.variant}
      rows={exitRows(exitFlow.pending.values(), exitNames, {
        repo: network.running ? network.repo : null,
        line: network.progress,
      })}
      waiting={exitFlow.waiting}
      dontShow={!settings.current.confirmExit}
      onanswer={answerExit}
    />
  {/if}

  <SuccessToast />
  <Notifications
    onopenurl={(url) => void fileMenus.openExternal(url).catch((err) => errors.report(err, "Could not open the link"))}
    onshowoutput={(record) => void output.openRecord(record)}
    onaction={runNoticeAction}
    progress={healthActions.progress}
  />

  {#if aboutOpen && info}
    <AboutDialog
      {info}
      update={lastUpdate}
      onclose={() => (aboutOpen = false)}
      onreveal={(path) => void revealPath(path)}
      onlicences={() => void showLicences()}
      oncheckupdates={() => void runUpdateCheck()}
    />
  {/if}

  {#if journalOpen}
    <SafetyJournal
      entries={repo ? safety.forRepo(repo.repo) : []}
      busy={journalBusy}
      onundo={(entry) => void undoEntry(entry)}
      onclose={() => (journalOpen = false)}
    />
  {/if}

  <StashDialogs />
  <GitMissingDialog store={gitMissing} />
  <NetworkActions
    bind:this={networkActions}
    {tracked}
    afterMutation={() => afterMutation()}
    {afterFetch}
    {afterRefChange}
    pushNeedsDialog={() => refActions?.pushNeedsDialog() ?? false}
    pushHeadTo={() => refActions?.pushToCurrent()}
    {openedModule}
    {announceHooks}
    hooksDone={() => (runningHooks = undefined)}
  />
  {#if remoteOps.dialog}
    {#key remoteOps.dialog}
      <RemoteOpsDialog
        spec={remoteOps.dialog.spec}
        link={remoteOps.dialog.link}
        onsubmit={(values) => void remoteOps.submit(values)}
        onclose={() => remoteOps.close()}
      />
    {/key}
  {/if}

  {#if patches.applying && repo}
    <ApplyPatchDialog
      repo={repo.repo}
      onapply={(text, mode) => {
        patches.close();
        void mutate((id) => applyPatch(id, text, mode));
      }}
      onclose={() => patches.close()}
    />
  {/if}

  {#if sparseOpen && repo}
    <SparseCheckoutDialog
      repo={repo.repo}
      onapply={(change) => void applySparse(repo.repo, change)}
      onclose={() => (sparseOpen = false)}
    />
  {/if}

  {#if repoSettingsOpen && repo}
    <!-- Readers of these keys, the tag folders among them, pick them up on the refresh. -->
    <RepoSettingsDialog
      desktopBlock={activeDesktopBlock}
      repo={repo.repo}
      name={repo.name}
      onsaved={() => Promise.all([repository.refresh(), loadPrefixRule()]).then(() => {})}
      onclose={() => (repoSettingsOpen = false)}
    />
  {/if}

  {#if locationDialog}
  <OpenRepositoryDialog remote={locationDialog.remote} title={locationDialog.title} onpick={locationDialog.settle}
    onbrowse={() => pickFolder("Open Repository")} />
{/if}
<SignInDialog />
  <HostingAccountDialog />
  <MasterPasswordDialog />
  <HostKeyDialog />

  {#if prompt.open}
    <PromptDialog
      title={prompt.open.title}
      label={prompt.open.label}
      value={prompt.open.value ?? ""}
      choices={prompt.open.choices}
      confirm={prompt.open.confirm}
      validate={prompt.open.validate}
      refName={prompt.open.refName}
      onaccept={(value) => prompt.accept(value)}
      onclose={() => prompt.cancel()}
    />
  {/if}

  {#if removingFiles}
    <RemoveFilesDialog
      paths={removingFiles}
      onremove={(paths, deleteLocal) => void removeFiles(paths, deleteLocal)}
      onclose={() => (removingFiles = null)}
    />
  {/if}

  {#if indexEditing}
    {#key indexEditing.sides}
      <IndexEditorDialog
        path={indexEditing.path}
        sides={indexEditing.sides}
        saving={indexEditing.saving}
        onreload={indexEditing.failed ? reloadIndexEditor : undefined}
        onsave={(edited) => void saveIndexEditor(edited)}
        onclose={() => { if (!indexEditing?.saving) indexEditing = null; }}
      />
    {/key}
  {/if}

  <WorktreeActions
    bind:this={worktreeActions}
    openRow={openWorktreeRow}
    {copyText}
    graphFocused={focused === "graph"}
  />

  {#if firstRun}
    <FirstRunWizard settings={settings.current} onfinish={(choices) => void finishWizard(choices)} />
  {/if}

  {#if welcome.open}
    <WelcomeDialog
      dialog={welcome}
      rows={welcomeRows}
      showAtStart={settings.current.startupShowWelcome}
      onshowchange={(show) => void settings.set("startupShowWelcome", show)}
      onrun={(action) => void runWelcome(action)}
      onforget={(path) => forgetWelcomePaths([path])}
      oncontext={(path, x, y) => void welcomeContext(path, x, y)}
      onclose={() => welcome.close()}
    />
  {/if}

  {#if cloneWizard.open}
    <CloneDialog
      wizard={cloneWizard}
      onbrowse={pickFolder}
      onfinish={(request) => void startClone(request)}
      onclose={() => cloneWizard.close()}
    />
  {/if}

  {#if scanOpen}
    <ScanDialog
      busy={opening}
      onbrowse={() => void browseForScan()}
      onopen={(roots) => void openScanned(roots)}
      onclose={() => {
        scanOpen = false;
        scan.clear();
      }}
    />
  {/if}

  {#if output.shown}
    <CommandOutput
      entry={output.shown}
      logPath={info?.logPath ?? ""}
      onretry={retryFor(output.shown)}
    />
  {/if}

  {#if output.warning?.unmergedBranch}
    <div class="toast branch-warning" role="status" aria-label="Delete Branch">
      <span class="warning-icon"><Icon name="warning" /></span>
      <span class="what">Delete Branch</span>
      <button type="button" class="dismiss" onclick={() => output.dismissWarning()} aria-label="Dismiss" title="Dismiss">
        <Icon name="close" />
      </button>
      <p class="said">Branch '<span class="branch-name">{output.warning.unmergedBranch}</span>' has not been fully merged. Deleting it may result in losing unmerged commits.</p>
      <div class="warning-actions">
        <button type="button" onclick={() => void output.showWarning()}>Details</button>
      </div>
    </div>
  {:else if output.warning}
    <div class="toast" role="status">
      <span class="what">{output.warning.operation}</span>
      <span class="said truncate">{output.warning.summary}</span>
      <button type="button" onclick={() => void output.showWarning()}>Details</button>
      <button type="button" onclick={() => output.dismissWarning()} title="Dismiss"><Icon name="close" /></button>
    </div>
  {/if}

  <StatusBar
    repository={footerRepository(repository.phase)}
    branch={repo ? repository.headLabel : undefined}
    upstream={tracked?.upstream ?? undefined}
    ahead={tracked?.ahead ?? 0}
    behind={tracked?.behind ?? 0}
    summary={repo
      ? `${graph.total} commit${graph.total === 1 ? "" : "s"} · ${repo.branches.length} branch${repo.branches.length === 1 ? "" : "es"} · ${repo.tags.length} tag${repo.tags.length === 1 ? "" : "s"}`
      : undefined}
    fileOpen={diff.path !== null}
    {...fileFormat(diff.diff)}
    activity={activity({
      operations: running,
      update: updateProgress ?? undefined,
      bulk: networkActions?.bulkProgress(),
      network: network.running ?? undefined,
      networkProgress: network.progress ?? undefined,
      maintenance: healthActions.progress ?? undefined,
      hooks: runningHooks,
      opening: repository.busy,
      starting: startingBackends,
      failed: notices.errorCount + errorWindow.errorCount > 0,
    })}
    problems={output.problems}
    onproblems={() => output.toggle()}
    gitMissing={gitMissing.missing}
    ongitmissing={() => gitMissing.reopen(null)}
    oncancel={networkOps.length > 0 ? cancelNetworkOperation : undefined}
  />

  {#if dropping}
    <div class="drop-hint" aria-hidden="true">Drop a folder to open it as a repository</div>
  {/if}
</div>

<style>
  .workspace [hidden] {
    display: none;
  }

  .graph-skipped {
    margin: 0;
    padding: var(--sp-2) var(--sp-4);
    border-bottom: 1px solid var(--divider);
    border-left: 3px solid var(--status-modify);
    background: var(--surface-raised);
    color: var(--text-primary);
    font-size: var(--fs-dense);
  }

  .app {
    position: relative;
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--surface-base);
  }

  /* A warning interrupts nothing: it sits in the corner and leaves by itself. */
  .toast {
    position: absolute;
    right: var(--sp-5);
    bottom: calc(var(--h-statusbar) + var(--sp-4));
    z-index: 20;
    display: flex;
    align-items: center;
    gap: var(--sp-3);
    max-width: min(560px, 60vw);
    padding: var(--sp-3) var(--sp-4);
    background: var(--surface-raised);
    border: 1px solid var(--status-modify);
    border-radius: var(--r-md);
    box-shadow: var(--shadow-dialog);
    font-size: var(--fs-dense);
  }

  .toast .what {
    font-weight: 600;
  }

  .toast .said {
    flex: 1 1 auto;
    min-width: 0;
    color: var(--text-secondary);
  }

  .toast button {
    height: var(--h-button-sm);
    padding: 0 var(--sp-3);
    background: var(--surface-input);
    color: var(--text-primary);
    border: 1px solid var(--field-border);
    border-radius: var(--r-sm);
    font-size: var(--fs-dense);
  }

  .branch-warning {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto;
    grid-template-rows: auto minmax(0, 1fr) auto;
    width: min(460px, calc(100% - 2 * var(--sp-5)));
    max-width: none;
    max-height: min(320px, calc(100% - var(--h-statusbar) - 2 * var(--sp-4)));
  }

  .branch-warning .what {
    white-space: nowrap;
  }

  .branch-warning .warning-icon {
    display: flex;
    color: var(--status-modify);
  }

  .branch-warning .dismiss {
    display: grid;
    place-items: center;
    width: var(--h-button-sm);
    padding: 0;
    background: none;
    border-color: transparent;
    color: var(--text-secondary);
  }

  .branch-warning .dismiss:hover {
    background: var(--state-hover);
    color: var(--text-primary);
  }

  .branch-warning .said,
  .branch-warning .warning-actions {
    grid-column: 2 / -1;
  }

  .branch-warning .said {
    align-self: stretch;
    min-height: 0;
    margin: 0;
    overflow: auto;
    overflow-wrap: anywhere;
    line-height: 1.45;
    color: var(--text-primary);
  }

  .branch-warning .branch-name {
    word-break: break-all;
  }

  .drop-hint {
    position: absolute;
    inset: 0;
    z-index: 50;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 2px dashed var(--status-ref);
    color: var(--text-primary);
    font-size: var(--fs-ui);
    pointer-events: none;
  }

  /* The see-through surface under the hint, so its text stays fully opaque. */
  .drop-hint::before {
    content: "";
    position: absolute;
    inset: 0;
    z-index: -1;
    background: var(--surface-base);
    opacity: 0.85;
  }

  .output-dock {
    position: relative;
    z-index: 2;
    display: flex;
    flex-direction: column;
    flex: 0 0 auto;
    background: var(--surface-base);
  }

  .workspace {
    position: relative;
    display: flex;
    flex: 1 1 auto;
    min-height: 0;
  }

  .left-column,
  .right-area {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  .right-area {
    flex: 1 1 0;
  }

  .right-area.diff-beside {
    flex-direction: row;
  }

  .diff-beside > .top-row {
    min-width: min-content;
  }

  .top-row {
    display: flex;
    min-height: 0;
    min-width: 0;
  }

  /* A panel squeezed to its header is a panel the user cannot get back without the
     keyboard, so every one keeps room for a row or two. */
  .pane {
    display: flex;
    min-width: 0;
    min-height: calc(var(--h-panel-hdr) + 3 * var(--h-row-dense));
  }

  /* The commit box's Subject, Amend, No verify and Commit in one row: below this they wrap
     and spill, and the Graph panel's doubled minimum would push it there at the smallest window. */
  .files-column {
    display: flex;
    flex-direction: column;
    min-width: var(--files-column-min);
    min-height: 0;
  }

  /* Header, two lines of message and the Commit row; the splitter stops here (R-183). */
  .commit-pane {
    min-height: var(--commit-panel-min);
  }

  .repos-column {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }

  /* The column keeps what its panes keep: squeezed below that, Worktrees slid under
     Branches, header and all. */
  .repos-column.with-repos {
    min-height: calc(var(--h-panel-hdr) + 3 * var(--h-row-dense));
  }

  .repos-column.with-worktrees {
    min-height: var(--worktrees-panel-min);
  }

  .repos-column.with-repos.with-worktrees {
    min-height: calc(
      var(--h-panel-hdr) + 3 * var(--h-row-dense) + var(--w-splitter) + var(--worktrees-panel-min)
    );
  }

  .worktrees-pane {
    min-height: var(--worktrees-panel-min);
  }

  /* Too narrow for the title and both buttons, as measured (`foldActions`): they fold into one
     menu button, and stay laid out out of sight so their width is still known. */
  /* Two classes: `.btn` sets a display of its own and would win the tie. */
  .btn.worktrees-more:not(.shown) {
    display: none;
  }

  .worktrees-more :global(svg) {
    --icon-size: 16px;
    stroke-width: 3;
  }

  .worktrees-wide {
    display: inline-flex;
    gap: var(--sp-3);
  }

  .worktrees-wide.folded {
    position: absolute;
    visibility: hidden;
    pointer-events: none;
  }

  .pane > :global(.panel) {
    flex: 1 1 auto;
  }

  .grow {
    flex: 1 1 0;
  }

  /* Shrinks before the sort buttons beside it are cut. */
  .ref-filter {
    flex: 0 1 var(--w-panel-filter);
    width: var(--w-panel-filter);
    min-width: var(--w-panel-filter-min);
    height: var(--h-panel-field);
    padding: 0 var(--sp-3);
    background: var(--surface-input);
    color: var(--text-primary);
    border: 1px solid var(--field-border);
    border-radius: var(--r-sm);
    font-size: var(--fs-dense);
  }

  /* Raw Git output is never reformatted or truncated (INV-05). */

</style>
