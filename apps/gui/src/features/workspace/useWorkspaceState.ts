import { useReviewAndFanOut } from './useReviewAndFanOut'
import { useMoveToMachine } from './useMoveToMachine'
import { useAwaySummary } from './useAwaySummary'
import { movePanes } from './components/paneTransition'
import { withSkipped, type ConfirmKind } from '@/features/confirm/confirm'
import { useConfirm } from '@/features/confirm/useConfirm'
import { type CSSProperties, useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useQueryClient } from '@tanstack/react-query'
import { toast } from '@/lib/toast'
import { isDesktop, markSeenOnDaemon, renameConversationOnDaemon } from '@/api/daemon'
import { LOCAL_MACHINE } from '@/api/machines'
import type { DesktopSettingsSection } from '@/features/settings/components/DesktopSettings'
import { readSettingsPreferences, TERMINAL_FONT_SIZE_MAX, TERMINAL_FONT_SIZE_MIN } from '@/features/settings/preferences'
import { sizeVariables } from './model/layoutSize'
import { LOCAL_HEAD, machineHeads, remoteStartRefusal, type UpdateAction } from './model/machines'
import { isFirstRun } from '@/features/welcome/welcomed'
import { type RestartedUpdate, takeRestarted } from '@/features/updates/updateMemory'
import { useUpdater } from '@/features/updates/useUpdater'
import { chooseProjectFolder } from '@/api/folderPicker'
import { showSessionNotice } from '@/features/notifications/notify'
import type { TerminalHandle } from '@/features/terminal/handle'
import { useMachineActions, useRemoteMachines } from './useMachines'
import { useSessionAlerts } from './useSessionAlerts'
import { useStopToasts } from './useStopToasts'
import { useConnectInstalledAgents } from './model/agentHooks'
import { type OpenAsk, useOutsideAsks } from './useOutsideAsks'
import { useLatest } from '@/lib/useLatest'
import { asksOutside } from './model/outsideAsks'
import { useTrayItem } from './useTrayItem'
import { useSystemDark, useSystemReducedMotion, useWindowNarrowerThan } from './useWindowQueries'
import { liveAgentTerminals, readAgentTerminals, withTerminals, writeAgentTerminals } from '@/data/agentTerminals'
import { useAgentExits } from './useAgentExits'
import { useColourChoices } from '@/data/colourChoices'
import { readMachineNicknames } from '@/data/machineNicknames'
import type { OpenSubagent } from './model/subagents'
import { useSharedSettings } from '@/features/settings/sharedSettings'
import { sectionOf } from './model/sidebar'
import { activeArrangement, dropSession, EMPTY_LAYOUT, focusedSessionId, type Layout, visibleSessionIds } from './model/layout'
import { LAYOUT_RESET_NOTICE, readLayout, writeLayout } from './model/layoutStorage'
import { byPriority } from './model/attentionOrder'
import { folderNameOf, inCreationOrder, type SessionView } from './model/session'
import { sharedCheckoutRefusal } from './model/sharedCheckout'
import { bindingFor, detectPlatform, shortcutChords } from './model/shortcuts'
import { themeStyle } from './theme/themes'
import { COMPACT_WIDTH_PX, NARROW_WIDTH_PX, SLIM_BELOW_PX, dockedSidebarWidth } from './model/windowSize'
import { useDocuments } from './useDocuments'
import { useSessionStarts } from './useSessionStarts'
import { useClosing } from './useClosing'
import { useAppUpdate } from './useAppUpdate'
import { useUpdateWindow } from './useUpdateWindow'
import { useShortcutKeys, useShortcutRunner } from './useShortcuts'
import { usePaletteItems } from './usePaletteItems'
import { useServiceOffers } from './useServiceOffers'
import { usePaneDrags } from './usePaneDrags'
import { usePreferenceEffects } from './usePreferenceEffects'
import { useSessionSync } from './useSessionSync'
import { useSessionActions } from './useSessionActions'
import { useSessionReplies } from './useSessionReplies'
import { useMoveToWorktree } from './useMoveToWorktree'
import { useServiceReads } from './useServiceReads'
import { useSessionList } from './useSessionList'
import { usePaneFiles } from './usePaneFiles'
import { useWindowTheme } from './useWindowTheme'
import { repoPlace, useInspectActions, useTurnDiff } from './useInspectActions'
import { useAgentStarts } from './useAgentStarts'
import { useSessionSplits, useSplitStore } from './useSessionSplits'
import { useMachineHomes } from './useMachineHomes'
import { knownStartFolder } from './model/startFolder'
import { useMountedTabs } from './useMountedTabs'
import { useOpenPull } from './useOpenPull'
import { useRecentSessions } from './useRecentSessions'
import { ADD_MACHINE, useOpenProjectState } from './useOpenProject'
import { useOpenWorktreeState, useProjectWorktreeState } from './useProjectActions'
import { useOpenedProjectsState } from './useOpenedProjects'
import { useTerminalDock } from './useTerminalDock'
import { useSidePanel } from './useSidePanel'
import { askNotificationPermission } from '@/features/notifications/native'
import { useAttentionBadge } from '@/features/notifications/useAttentionBadge'
import { useServiceStage } from './useServiceStage'
import { sayBackOnline } from './backOnline'
import { useImportOffer } from './model/importOffer'
import { cutOffSessions, resumedLine } from './model/cutOff'
import { listedInSidebar } from './model/sidebarSessions'
import { useAutoResume } from './useAutoResume'

/** The one toast that key and drag notes share: a newer note replaces the one showing. */
const FLASH_TOAST_ID = 'workspace-note'


const ABSOLUTE_PATH = /^(\/|[A-Za-z]:[\\/])/


/** The window's state and what each action does, put together once. `DesktopApp` hands it to the window's parts through `useWorkspace`. */
/** How long "N sessions resumed" stays. */
const RESUMED_TOAST_MS = 2500

export function useWorkspaceState() {
  const queryClient = useQueryClient()
  const platform = detectPlatform(navigator.userAgent)
  const compact = useWindowNarrowerThan(COMPACT_WIDTH_PX)
  const slim = useWindowNarrowerThan(SLIM_BELOW_PX)
  const narrow = useWindowNarrowerThan(NARROW_WIDTH_PX)
  const systemReducedMotion = useSystemReducedMotion()
  const systemDark = useSystemDark()
  const updater = useUpdater()
  const [welcomeOpen, setWelcomeOpen] = useState(isFirstRun)
  const [shortcutsOpen, setShortcutsOpen] = useState(false)
  const [preferences, setPreferences] = useState(readSettingsPreferences)
  // The window's one confirm. A ticked "Don't ask again" is saved with the settings, per kind.
  const skipConfirm = useCallback((kind: ConfirmKind) => { setPreferences((current) => ({ ...current, confirmSkipped: withSkipped(current.confirmSkipped, kind) })) }, [])
  const { confirm, pending: pendingConfirm } = useConfirm(preferences.confirmSkipped, skipConfirm)
  const [saved] = useState(readLayout)
  const [layout, setLayout] = useState<Layout>(() => (preferences.restoreLayout ? saved.layout : EMPTY_LAYOUT))
  // A tab layout from an older version was dropped: say so once.
  useEffect(() => { if (saved.reset) toast.info(LAYOUT_RESET_NOTICE) }, [saved.reset])
  // The width while the sidebar's edge is being dragged; it is saved when the pointer is released.
  const [liveSidebarWidth, setLiveSidebarWidth] = useState<number | null>(null)
  const [sidebarWidthPicked, setSidebarWidthPicked] = useState(false)
  const keepSidebarWidth = useCallback((width: number) => {
    setPreferences((current) => ({ ...current, sidebarWidth: width }))
    setSidebarWidthPicked(true)
    setLiveSidebarWidth(null)
  }, [])
  const [settingsSection, setSettingsSection] = useState<DesktopSettingsSection | null>(null)
  // The session whose project's pull requests fill the main area, as a page over its panes; null while none do.
  const [renameId, setRenameId] = useState<string | null>(null)
  // The session whose status history is open (Status history… in its menu); null when none is.
  const [historyId, setHistoryId] = useState<string | null>(null)
  // The subagent whose own chat its session's pane shows instead of the session's (README: subagents).
  const [openSubagent, setOpenSubagent] = useState<OpenSubagent | null>(null)
  // Which shells are an agent's own terminals (kept between runs), and which of them each agent shows.
  const [savedAgentTerminals, setAgentTerminals] = useState(readAgentTerminals)
  useEffect(() => { writeAgentTerminals(savedAgentTerminals) }, [savedAgentTerminals])
  const [activeTerminals, setActiveTerminals] = useState<ReadonlyMap<string, string>>(new Map())
  const [specialistsId, setSpecialistsId] = useState<string | null>(null)
  const [updateAsk, setUpdateAsk] = useState<{ name: string; action: UpdateAction } | null>(null)
  const [paletteOpen, setPaletteOpen] = useState(false)
  const [focusMode, setFocusMode] = useState(false)
  const [inspectOpen, setInspectOpen] = useState(false)
  // The docked panel's width, so the Inspect drawer that overlays the window stays beside it and not under it.
  const [findOpen, setFindOpen] = useState(false)
  // Under 1100px the sidebar is the 60px rail; expanding it opens the full sidebar over the window.
  const [drawerOpen, setDrawerOpen] = useState(false)
  // Widening the window past the breakpoint puts the drawer away, so it does not come back open.
  if (!compact && drawerOpen) setDrawerOpen(false)
  // Interrupted agents whose banner you closed; the daemon stops reporting one once an agent runs again.
  const [dismissedRestores, setDismissedRestores] = useState<ReadonlySet<string>>(new Set())
  // The session a new worktree is made from, while the dialog is open.
  const [worktreeFrom, setWorktreeFrom] = useState<SessionView | null>(null)
  const [projectWorktreeFrom, setProjectWorktreeFrom] = useProjectWorktreeState()
  const [openWorktreeFor, setOpenWorktreeFor] = useOpenWorktreeState()
  const [keptWorktreesOpen, setKeptWorktreesOpen] = useState(false)
  const [windowFocused, setWindowFocused] = useState(() => document.hasFocus())
  // After a restart into an update, the first thing said is which version this is and what changed.
  const [updatedTo, setUpdatedTo] = useState<RestartedUpdate | null>(takeRestarted)
  // This launch is the restart into an update: the service is updated as part of it, with no second question.
  const [afterAppUpdate] = useState(() => updatedTo !== null)
  const [starting, setStarting] = useState(false)
  // The sessions there were when a start began: one the daemon lists before its tab is placed is kept off the sidebar until it is.
  const [startedFrom, setStartedFrom] = useState<ReadonlySet<string> | null>(null)
  // The project a new worktree is made in when it has no session to branch from.
  const [worktreeIn, setWorktreeIn] = useState<{ machine: number; folder: string; name: string } | null>(null)
  const [failures, setFailures] = useState(0)
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  const terminalHandles = useRef(new Map<string, TerminalHandle>())
  const { sessionsQuery, online, home, homeRead, retryDelay, serviceNewer, mismatch, restartStatusQuery } = useServiceReads({ failures, setFailures })

  const { machines, machinesRef, machinesKnown, machineSaid, forgetMachine } = useRemoteMachines()
  const { sessions, sessionMap, setExpectedAgents, paneSessions } = useSessionList({ sessionsQuery, online, machines, home, layout })
  const { savedSplits, setSavedSplits, setFresh, provenOf, splitOwned } = useSplitStore(sessionMap)
  const focusedId = focusedSessionId(layout)
  const [turnDiff, setTurnDiff] = useTurnDiff(focusedId)
  // A click anywhere outside the panes takes the border off the focused pane; a click in a pane, or focus moving to another pane, puts it back.
  // The pane with the keys: the arrangement's, and within a split session the one of its own panes.
  const focusedPaneId = `${activeArrangement(layout)?.focus ?? ''} ${savedSplits.get(focusedId ?? '')?.focus ?? ''}`
  const [outsidePanes, setOutsidePanes] = useState(false)
  const [seenFocusedPane, setSeenFocusedPane] = useState(focusedPaneId)
  if (seenFocusedPane !== focusedPaneId) {
    setSeenFocusedPane(focusedPaneId)
    setOutsidePanes(false)
  }
  useEffect(() => {
    const onMouseDown = (event: MouseEvent) => {
      setOutsidePanes(!(event.target instanceof Element && event.target.closest('[data-pane]')))
    }
    document.addEventListener('mousedown', onMouseDown, true)
    return () => { document.removeEventListener('mousedown', onMouseDown, true) }
  }, [])
  const focusedSession = useMemo(() => (focusedId ? sessionMap.get(focusedId) : undefined), [focusedId, sessionMap])
  const { pasteImage } = usePaneFiles({ terminalHandles, machinesRef, online, focusedId })
  // With the window in the background nothing is being looked at, so a session that finishes then keeps its unread dot.
  const visibleKey = windowFocused ? [...visibleSessionIds(layout)].sort().join(' ') : ''
  // Every session some layout shows: one the daemon lists before its pane is placed is kept off the sidebar until it is.
  const openIds = useMemo(() => new Set(layout.arrangements.flatMap((candidate) => candidate.panes.map((pane) => pane.sessionId))), [layout.arrangements])
  const [machineNicknames, setMachineNicknames] = useState(readMachineNicknames)
  // A colour picked in a menu shows everywhere at once.
  useColourChoices()
  const [renamingMachine, setRenamingMachine] = useState<string | null>(null)
  const heads = useMemo(() => machineHeads(machines, machineNicknames), [machines, machineNicknames])
  const { retryNamed, addNamed, openLoginNamed, grantNamed, updateNamed, updateProgress, copyCommand, cancelAdding, removeNamed } = useMachineActions(sessionsQuery.data, forgetMachine, confirm)
  // The sidebar is one flat list in creation order; a status change, a pin or a focus never moves a row.
  const ordered = useMemo(() => inCreationOrder(sessions), [sessions])
  // An agent's own terminals are tabs of that agent, not sessions to list; one whose agent is gone is listed again.
  const agentTerminals = useMemo(() => liveAgentTerminals(savedAgentTerminals, new Set(sessionMap.keys()), (id) => Boolean(sessionMap.get(id)?.conversation.agent)), [savedAgentTerminals, sessionMap])
  // With a session's proven splits, the shells that are a session's own: none is a session to list, and each ends with it.
  const ownedShells = useMemo(() => withTerminals(agentTerminals, splitOwned), [agentTerminals, splitOwned])
  // The side panel's tabs, each session's own: Files, Changes and the session's terminals that are not pinned to the bottom.
  const { panelOf, changePanel, openSurface } = useSidePanel({ agentTerminals, sessionMap, setInspectOpen })
  // A terminal made by splitting a pane is listed like any other while its owner is not: hiding it left panes on screen with an empty sidebar.
  const sidebarSessions = useMemo(() => listedInSidebar(ordered, ownedShells, startedFrom, openIds), [ordered, ownedShells, startedFrom, openIds])
  // New sessions go to the machine of the session in front, else this computer.
  const focusedMachineNumber = focusedSession?.machine ?? LOCAL_MACHINE
  const sidebarMachineHeads = useMemo(() => (heads.length === 0 ? [LOCAL_HEAD] : heads), [heads])
  const { reducedMotion, theme, previewThemeSoon, setPreviewTheme, look } = useWindowTheme({ preferences, systemReducedMotion, systemDark })
  useSharedSettings(preferences, setPreferences, online)

  // A short word about a key or a drag that did something you cannot see (or nothing): the toast every note goes through.
  const flash = useCallback((text: string) => { toast.info(text, { id: FLASH_TOAST_ID }) }, [])
  const { dropId, dragId, dropLeaf, dragLeaf, dropZone } = usePaneDrags({ setLayout, setSavedSplits })
  usePreferenceEffects({ preferences, reducedMotion })

  useEffect(() => { writeLayout(layout) }, [layout])
  const { refetchSessions, retryAt, tracks } = useSessionSync({ sessionsQuery, retryDelay, queryClient, setFailures, sessions, setLayout, machinesRef, visibleKey, flash })
  const { signInGitHub, gitHubSignInsEnded, signInAgent, runStart, startRemoteShell, newTerminal, handoffSession, startNewChat, createWorktree } = useSessionStarts({ queryClient, sessions, setWorktreeFrom, setLayout, flash, focusedSession, online, starting, setStarting, setStartedFrom, sessionMap, preferences, setExpectedAgents, setSettingsSection, home, machinesRef })
  const { recentOpen, setRecentOpen, reopenSession, resumeEnded, importOpen, setImportOpen, importSessions } = useRecentSessions(startNewChat, starting, confirm)
  const [openProject, setOpenProject] = useOpenProjectState()
  // This computer's start folder (Settings), where a session with no project runs; null until the home folder is read.
  const startFolder = knownStartFolder(preferences.startFolder, home, homeRead)
  const machineHomes = useMachineHomes(sidebarMachineHeads, sidebarSessions)
  const openedProjects = useOpenedProjectsState(sidebarSessions, startFolder, machineHomes.homes, machineHomes.known)

  const { askToClose, closeSessions, endSessions, closePaneById, closingPanes } = useClosing({ setLayout, queryClient, layout, sessions, flash, paneSessions, agentTerminals: ownedShells, confirm })
  useAgentExits({ sessions, listed: online && sessionsQuery.isSuccess, setLayout, agentTerminals: savedAgentTerminals, endSessions })

  const restartPane = useCallback((paneId: string) => {
    const pane = layout.arrangements.flatMap((tab) => tab.panes).find((candidate) => candidate.id === paneId)
    const old = pane ? paneSessions.get(pane.sessionId) : undefined
    if (!old) return
    const refusal = remoteStartRefusal(old.machine !== LOCAL_MACHINE, old.machineName, 'Restarting this pane')
    if (refusal) {
      toast.info(refusal)
      return
    }
    void runStart(() => Promise.resolve(old.cwd), (id) => { movePanes(() => { setLayout((current) => dropSession(current, paneId, id)) }) })
  }, [layout, paneSessions, runStart])

  const endSession = useCallback((sessionId: string) => { askToClose([sessionId], () => { endSessions([sessionId]) }) }, [askToClose, endSessions])
  const { showSessionById, copyPathOf, showSubagent, saveName, copyText, usageInfo } = useSessionActions({ setRenameId, queryClient, setOpenSubagent, setLayout, flash, sessionMap, sessions, preferences, setPreferences, setSettingsSection, splitOwned, setSavedSplits })
  const { runningVersion, skippedVersion, restartNow, setSkippedVersion, restarting } = useAppUpdate({ updater, serviceNewer, preferences, sessions, online })
  const { updateOffer, serviceNotice, updateWindowOpen, setUpdateWindowOpen, stopOpeningUpdateWindow } = useUpdateWindow({ updaterState: updater.state, skippedVersion, preferences, setPreferences, blocked: welcomeOpen || restarting, settingsOpen: settingsSection !== null })

  const chooseStartFolder = useCallback(async (current: string): Promise<string | null> => {
    try {
      // `~` and other relative text mean nothing to the picker; it opens where it likes then.
      return await chooseProjectFolder(ABSOLUTE_PATH.test(current) ? current : undefined)
    } catch (error) {
      toast.failed('Could not open the folder picker', error)
      return null
    }
  }, [])

  const showTestNotice = useCallback(() => {
    void askNotificationPermission()
    showSessionNotice('test', {
      kind: 'done',
      title: 'A test session',
      state: 'finished',
      body: 'A toast like this appears when a session you are not looking at finishes.',
      actions: [{ label: 'Open session', primary: true, onClick: () => undefined }],
    })
  }, [])

  const setTextSize = useCallback((size: number) => {
    setPreferences((current) => ({ ...current, terminalFontSize: Math.min(TERMINAL_FONT_SIZE_MAX, Math.max(TERMINAL_FONT_SIZE_MIN, size)) }))
  }, [])

  // In a window too narrow for the sidebar, the same key opens and closes its drawer.
  const toggleSidebar = useCallback(() => {
    if (compact) setDrawerOpen((open) => !open)
    else setPreferences((current) => ({ ...current, compactSidebar: !current.compactSidebar }))
  }, [compact])
  const { toggleInspect, inspectRefusal, showFilesOf, showChanges, openPanel, showPanelView, openTurnChanges } = useInspectActions({ focusedSession, inspectOpen, setInspectOpen, changePanel, openSurface, setTurnDiff, sessionMap, showSessionById, setLayout })
  const reviewFan = useReviewAndFanOut({ sessions, sessionMap, startNewChat, openTurnChanges, confirm })
  const moveToMachine = useMoveToMachine({ heads, machinesRef, open: showSessionById })
  const focusModeChord = useMemo(() => shortcutChords(bindingFor('focus-mode'), platform, preferences.keyOverrides)[0] ?? [], [platform, preferences.keyOverrides])

  // An agent of this computer can have terminals of its own; a shell is one already.
  const ownsTerminals = useCallback((session: SessionView) => online && isDesktop() && session.machine === LOCAL_MACHINE, [online])
  // A terminal that was just started is a tab of the side panel, which opens for it; one pinned to the bottom is in the drawer under the pane.
  const { terminalOpen, setTerminalOpen, terminalShown, canDock, hasPinned, dockFocused, setDockFocused, panelFocused, setPanelFocused, tabsOf, onTerminalAdded, pinTerminal, unpinTerminals, showPanelTerminal } = useTerminalDock({ panelOf, changePanel, inspectOpen, setInspectOpen, setActiveTerminals, sessionMap, focusedSession, ownsTerminals, showSessionById })
  const { addAgentTerminal, closeAgentTerminals, startAgent } = useAgentStarts({ sessionMap, endSessions, confirm, setAgentTerminals, onTerminalAdded, runStart, startRemoteShell, startNewChat, machineNameOf: (machine) => heads.find((head) => head.machine === machine)?.name ?? '', setLayout, focusedSession, setSettingsSection, preferences, home })
  // The Terminal view's splits: each session's own tree of panes. A split's shell carries a mark as its name on the daemon.
  const nameShell = useCallback((shellId: string, name: string) => {
    void renameConversationOnDaemon({ id: shellId }, name)
      .then(() => queryClient.invalidateQueries({ queryKey: ['conversations'] }))
      .catch((error: unknown) => { console.warn('Could not mark the split; it is the session’s only until the app restarts', error) })
  }, [queryClient])
  const sessionSplits = useSessionSplits({ savedSplits, setSavedSplits, setFresh, provenOf, nameShell, sessionMap, layout, setLayout, online, listed: online && sessionsQuery.isSuccess, runStart, closeAgentTerminals, endSessions })
  const { split, splitsOf, paneCountOf, splitRefusalOf, focusSplit, resizeSplit, closeSplit } = sessionSplits
  // The Terminal key, the command palette and the drawer's own buttons all call it. With terminals pinned to the bottom it shows
  // and hides their drawer; without, it opens the side panel on the session's terminal, starting the first one when there is none.
  const toggleTerminal = useCallback(() => {
    if (terminalShown) {
      setTerminalOpen(false)
      setDockFocused(false)
      return
    }
    if (focusedSession === undefined || !canDock) return
    if (hasPinned) {
      setTerminalOpen(true)
      setDockFocused(true)
    } else if (!showPanelTerminal(focusedSession.id)) addAgentTerminal(focusedSession.id)
  }, [terminalShown, setTerminalOpen, setDockFocused, focusedSession, canDock, hasPinned, showPanelTerminal, addAgentTerminal])
  // A narrow window keeps the 60px rail and its drawer; a wide one hides the sidebar whole when it is put away (2h).
  const sidebarMode: 'rail' | 'docked' | 'hidden' = compact ? 'rail' : preferences.compactSidebar ? 'hidden' : 'docked'
  const addMachine = useCallback(() => { setOpenProject(ADD_MACHINE) }, [setOpenProject])
  const { runShortcut } = useShortcutRunner({ focusedMachineNumber, newTerminal, setSettingsSection, preferences, split, stepPaneFocus: sessionSplits.stepPaneFocus, closeFocusedSplit: sessionSplits.closeFocusedSplit, setLayout, layout, askToClose, endSessions, toggleSidebar, setPaletteOpen, sessions, focusedSession, flash, showSessionById, setFocusMode, setShortcutsOpen, setTextSize, toggleInspect, setFindOpen, online, setWorktreeFrom, toggleTerminal, sidebarHidden: sidebarMode === 'hidden', sessionOrder: sidebarSessions, inspectOpen, showPanelView, changePanel, addMachine, root })

  // Captured on the window before xterm sees the key, so only these few keys leave the shell.
  const overlayOpen = paletteOpen
  const drawerShown = compact && drawerOpen
  // A name is typed in its row where the full sidebar shows; the rail and Focus mode ask in a dialog.
  // The request of a terminal session whose dialog is open (`useOutsideAsks`).
  const [openAsk, setOpenAsk] = useState<OpenAsk | null>(null)
  const dialogOpen = moveToMachine.movingId !== null || reviewFan.reviewOpen || reviewFan.fanOutAt !== null || reviewFan.comparing !== null || openAsk !== null || settingsSection !== null || renameId !== null || historyId !== null || specialistsId !== null || worktreeIn !== null || worktreeFrom !== null || projectWorktreeFrom !== null || renamingMachine !== null || recentOpen || importOpen || openProject !== null || openWorktreeFor !== null || keptWorktreesOpen
  // After a restart, the sessions it cut mid-reply, asked about once no other dialog is up.
  const cutOff = useMemo(() => cutOffSessions(sessions, dismissedRestores), [sessions, dismissedRestores])
  const cutOffOpen = cutOff.length > 0 && online && !dialogOpen && !welcomeOpen
  // Offered once, when nothing else asks for the window: not over a question, the palette, the first run or the Resume window.
  const offerImport = useCallback(() => { setImportOpen(true) }, [setImportOpen])
  useImportOffer(online && !dialogOpen && !overlayOpen && !welcomeOpen && cutOff.length === 0, offerImport)
  // Every paused session, put off or not: what the panes and the sidebar show, and what the count reopens.
  const modalOpen = dialogOpen || overlayOpen || (cutOffOpen && !preferences.autoResume)
  useShortcutKeys({ runShortcut, dialogOpen, overlayOpen, paletteOpen, focusMode, drawerShown, welcomeOpen, shortcutsOpen, setPaletteOpen, setSettingsSection, setDrawerOpen, setFocusMode, platform, keyOverrides: preferences.keyOverrides })

  // The folder each session sits in, for the notices and the palette.
  const projectOf = useMemo(() => new Map(sessions.map((member) => [member.id, { name: folderNameOf(member), key: member.repoRoot ?? member.cwd }])), [sessions])

  useEffect(() => {
    const gained = () => { setWindowFocused(true) }
    const lost = () => { setWindowFocused(false) }
    window.addEventListener('focus', gained)
    window.addEventListener('blur', lost)
    return () => {
      window.removeEventListener('focus', gained)
      window.removeEventListener('blur', lost)
    }
  }, [])
  // What the tray menu lists: every session that needs you or finished.
  const attentionSessions = useMemo(() => {
    const activity = (id: string) => tracks.get(id)?.changedAt ?? 0
    return sessions
      .filter((item) => sectionOf(item) === 'needs' || sectionOf(item) === 'done')
      .sort(byPriority(activity))
  }, [sessions, tracks])
  useTrayItem(attentionSessions, showSessionById)
  const needsElsewhere = sessions.filter((item) => sectionOf(item) === 'needs' && item.id !== focusedId).length

  // The side panel's Files and Changes look at the focused session's own repository, through its pane or a chat's folder.
  // One of another machine is asked of that machine's daemon, and only for its changes.
  const repoPaneOf = useCallback((session: SessionView): number | null => (online && isDesktop() ? repoPlace(session) : null), [online])
  // A restore writes the checkout `repoPaneOf` names, so that one is compared. A chat in its project's main checkout
  // has no worktree of its own.
  const sharedFolderRefusalOf = useCallback((session: SessionView): string | null => {
    const checkout = session.checkout ?? null
    return sharedCheckoutRefusal(sessions, { machine: session.machine, checkout }, new Set([session.id, ...(ownedShells.get(session.id) ?? [])]))
  }, [sessions, ownedShells])
  const inspectTerm = focusedSession ? repoPaneOf(focusedSession) : null
  const { openDocument, openPath } = useDocuments({ layout, setLayout, showSessionById })
  // Opening a finished session acknowledges it: the daemon that runs it turns its done to idle (it decides; this only
  // says the person looked). Needs-you stays until the agent is answered.
  const viewedId = focusedSession?.id
  const viewedStatus = focusedSession?.status
  useEffect(() => {
    if (!online || !windowFocused || viewedId === undefined || viewedStatus !== 'done') return
    markSeenOnDaemon({ id: viewedId })
      .then(() => queryClient.invalidateQueries({ queryKey: ['conversations'] }))
      .catch((error: unknown) => { console.warn('Could not mark the session seen', error) })
  }, [online, windowFocused, viewedId, viewedStatus, queryClient])
  const { answerSession, sendTo, resumeInterrupted } = useSessionReplies({ sessionMap, flash, showSessionById, setDismissedRestores })
  // Back after an outage: a toast, unless a restart cut replies, which the cut-off dialog asks about instead.
  const cutOffCount = cutOff.length
  const sayBack = useCallback(() => { sayBackOnline(cutOffCount) }, [cutOffCount])
  const putOff = useCallback((listed: readonly SessionView[]) => {
    setDismissedRestores((current) => new Set([...current, ...listed.map((session) => session.id)]))
  }, [])
  // Continue: the agent runs its resume command in its pane.
  const continueCut = useCallback((session: SessionView) => {
    putOff([session])
    resumeInterrupted(session)
  }, [putOff, resumeInterrupted])
  // What is not resumed closes rather than staying paused; the service keeps each in Recent, where it reopens.
  const resumeAfterRestart = useCallback((picked: readonly SessionView[], always: boolean) => {
    putOff(cutOff)
    // In place: resuming several does not walk the window through each of them.
    for (const session of picked) resumeInterrupted(session, false)
    const resuming = new Set(picked.map((session) => session.id))
    const closing = cutOff.filter((session) => !resuming.has(session.id)).map((session) => session.id)
    if (closing.length > 0) endSessions(closing)
    if (always) setPreferences((current) => ({ ...current, autoResume: true }))
    toast.info(resumedLine(picked.length, closing.length), { id: 'resumed', duration: RESUMED_TOAST_MS })
  }, [cutOff, putOff, resumeInterrupted, endSessions, setPreferences])
  const closeAllCutOff = useCallback(() => {
    putOff(cutOff)
    endSessions(cutOff.map((session) => session.id))
    toast.info(resumedLine(0, cutOff.length), { id: 'resumed', duration: RESUMED_TOAST_MS })
  }, [cutOff, putOff, endSessions])
  useAutoResume(preferences.autoResume && cutOffOpen, cutOff, resumeAfterRestart)
  const service = useServiceStage({ online, mismatch: Boolean(mismatch), onBack: sayBack })
  const moveToWorktree = useMoveToWorktree({ sessionMap, sendTo })

  // A request said by its own toast (`useOutsideAsks`) is not said a second time by the plain needs-you card.
  const saidByOwnToast = useCallback((session: SessionView) => asksOutside(session), [])
  useSessionAlerts({ sessions, sessionMap, machines, projectOf, online, focusedId, preferences, showSessionById, answerSession, saidByOwnToast })
  useConnectInstalledAgents()
  useStopToasts({ sessions, listed: sessionsQuery.data !== undefined, online, showSessionById })
  const paneOfSession = useLatest((sessionId: string) => layout.arrangements.flatMap((each) => each.panes).find((pane) => pane.sessionId === sessionId && !pane.doc)?.id)
  const restartSession = useCallback((sessionId: string) => { const paneId = paneOfSession(sessionId); if (paneId !== undefined) restartPane(paneId) }, [paneOfSession, restartPane])
  const closeSessionPane = useCallback((sessionId: string) => { const paneId = paneOfSession(sessionId); if (paneId !== undefined) closePaneById(paneId) }, [paneOfSession, closePaneById])
  useOutsideAsks({ openAsk, setOpenAsk, sessions: paneSessions, listed: sessionsQuery.data !== undefined, online, showSessionById, restartSession, closeSessionPane })
  // With broadcast on, what is typed in one pane also goes to the layout's other panes, but only the idle ones: never into a busy agent.
  const mirrorInput = useCallback((fromSessionId: string, data: string | Uint8Array) => {
    const showing = activeArrangement(layout)
    if (!showing?.broadcast || typeof data !== 'string') return
    for (const pane of showing.panes) {
      const other = pane.sessionId === fromSessionId ? undefined : sessionMap.get(pane.sessionId)
      if (other?.status === 'idle') void sendTo(other, data).catch((error: unknown) => { toast.failed('Could not broadcast to a pane', error) })
    }
  }, [layout, sessionMap, sendTo])
  // The project the palette's Workspace… opens, found only while the palette is open, as its items are.
  const { paletteItems, paletteOutputItem } = usePaletteItems({ paletteOpen, platform, layout, sessions, projectOf, showSessionById, focusedMachineNumber, newTerminal, focusedSession, addAgentTerminal, runShortcut, heads, online, preferences, setPreferences, split, setSettingsSection, inspectRefusal, setInspectOpen, showPanelView, setFindOpen, setFocusMode, setShortcutsOpen, setLayout, startAgent, setRecentOpen, setImportOpen, setOpenProject, setKeptWorktreesOpen, reviewFan, moveToMachine })
  const { offlineDetail, restartOffer, appBehindOffer } = useServiceOffers({ mismatch, serviceNewer, restartStatusQuery, refetchSessions, updater, restartNow, sessionsQuery, restartServiceWhenIdle: preferences.restartServiceWhenIdle, starting, afterAppUpdate })
  const { tab, mountedTabs } = useMountedTabs({ layout })
  const { shownPull, openPull, closePull, togglePullMax } = useOpenPull(tab, focusedSession, inspectOpen)
  const canStart = online && !starting
  // The slim width is the window's, not a choice: the saved width comes back with a wider window.
  const sidebarWidth = liveSidebarWidth ?? dockedSidebarWidth(preferences.sidebarWidth, slim, sidebarWidthPicked)
  const rootStyle = { ...themeStyle(theme), ...sizeVariables(sidebarWidth) } as CSSProperties

  useAttentionBadge(sessions, sessionsQuery.data !== undefined)
  // Until the first list arrives nothing is known about the sessions: "none running" would be a guess, and wrong.
  const sessionsListed = sessionsQuery.data !== undefined
  const away = useAwaySummary(sessions, preferences.awayAfterMinutes, sessionsListed)
  return { away, reviewFan, moveToMachine, shownPull, openPull, closePull, togglePullMax, worktreeIn, setWorktreeIn, showPanelView, showFilesOf, confirm, pendingConfirm, openDocument, sessionsListed, inspectRefusal, signInGitHub, gitHubSignInsEnded, terminalOpen, terminalShown, canDock, toggleTerminal, dockFocused, setDockFocused, tabsOf, toggleInspect, signInAgent, activeTerminals, setActiveTerminals, closeAgentTerminals, ownsTerminals, repoPaneOf, sharedFolderRefusalOf, inspectOpen, focusMode, inspectTerm, focusedSession, projectOf, turnDiff, setTurnDiff, setInspectOpen, panelOf, changePanel, pinTerminal, unpinTerminals, panelFocused, setPanelFocused, flash, shortcutsOpen, platform, root, setShortcutsOpen, welcomeOpen, preferences, setPreferences, setWelcomeOpen, focusedMachineNumber, paletteOpen, paletteItems, paletteOutputItem, setPaletteOpen, tracks, showSessionById, focusedId, sessionMap, needsElsewhere, setFocusMode, focusModeChord, worktreeFrom, createWorktree, setWorktreeFrom, projectWorktreeFrom, setProjectWorktreeFrom, openWorktreeFor, setOpenWorktreeFor, keptWorktreesOpen, setKeptWorktreesOpen, heads, sessions, home, updateAsk, setUpdateAsk, updateNamed, renamingMachine, machineNicknames, setMachineNicknames, setRenamingMachine, renameId, saveName, setRenameId, historyId, setHistoryId, settingsSection, setSettingsSection, systemReducedMotion, systemDark, previewThemeSoon, showTestNotice, updater, restartNow, setPreviewTheme, online, runningVersion, machinesKnown, retryNamed, removeNamed, grantNamed, copyCommand, addNamed, openLoginNamed, cancelAdding, usageInfo, chooseStartFolder, updatedTo, setUpdatedTo, restarting, sidebarMachineHeads, startNewChat, findOpen, terminalHandles, setFindOpen, dismissedRestores, resumeInterrupted, setDismissedRestores, cutOff, cutOffOpen, continueCut, resumeAfterRestart, closeAllCutOff, failures, mismatch, retryAt, offlineDetail, service, sessionsQuery, restartOffer, appBehindOffer, refetchSessions, tab, mountedTabs, layout, narrow, setLayout, closingPanes, canStart, starting, theme, setTextSize, sidebarSessions, openSubagent, sidebarWidth, setLiveSidebarWidth, keepSidebarWidth, newTerminal, showSubagent, addAgentTerminal, copyPathOf, copyText, endSession, endSessions, updateProgress, skippedVersion, setSkippedVersion, updateOffer, serviceNotice, updateWindowOpen, setUpdateWindowOpen, stopOpeningUpdateWindow, sidebarMode, toggleSidebar, drawerShown, setDrawerOpen, reducedMotion, setRoot, rootStyle, machineSaid, paneSessions, agentTerminals, outsidePanes, dropId, dragId, dropLeaf, dropZone, dragLeaf, showChanges, setOpenSubagent, openPanel, handoffSession, look, modalOpen, mirrorInput, openPath, pasteImage, split, closePaneById, sendTo, restartPane, moveToWorktree, recentOpen, setRecentOpen, reopenSession, resumeEnded, importOpen, setImportOpen, importSessions, closeSessions, specialistsId, setSpecialistsId, afterAppUpdate, startAgent, openProject, setOpenProject, openedProjects, startFolder, machineHomes, openAsk, setOpenAsk, splitsOf, paneCountOf, splitRefusalOf, focusSplit, resizeSplit, closeSplit }
}
