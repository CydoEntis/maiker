import { useState } from 'react'
import { revealInExplorer } from '@/api/reveal'
import { modeAskedBy } from '@/features/documents/documentEdit'
import { isMarkdownPath } from '@/features/documents/documentPaths'
import { LOCAL_MACHINE } from '@/api/machines'
import { repoDiff, repoTree } from '@/features/inspect/api'
import { CHANGES_REFRESH_MS } from '@/features/inspect/ChangesTab'
import type { FileActions } from '@/features/inspect/fileMenu'
import { fullPathOf } from '@/features/inspect/format'
import { closeOtherTabs, closeTab, openTab, showTab, tabOf, type PanelTab, type SurfaceKind } from '@/features/inspect/panelTabs'
import { RepoSurface } from '@/features/inspect/RepoSurface'
import { guardDrafts, inPane } from '@/features/documents/draftGuard'
import { SidePanel } from '@/features/inspect/SidePanel'
import { SURFACES } from '@/features/inspect/surfaces'
import { usePreloadFiles, useRepoQuery } from '@/features/inspect/useRepoQuery'
import { machineLabel } from '@/data/machineNicknames'
import { PullRequestsSurface } from '@/features/pull-requests/PullRequestsSurface'
import { SkillsTab } from '@/features/skills/SkillsTab'
import { toast } from '@/lib/toast'
import { usePresence } from '@/lib/usePresence'
import { useReducedMotion } from './motion'
import { suggestedCommitMessage } from '../model/agentMessage'
import { openFileOf, panelPlacement, PICKING_A_FILE_HIDES_THE_PANEL, sheetInPanel, sheetOf } from '../model/filePane'
import { toggleMaximize } from '../model/layout'
import type { Arrangement, PaneSlot } from '../model/layout'
import type { OpenPull } from '../model/pullSheet'
import { projectColor, projectOf } from '../model/sidebar'
import { terminalName } from '../model/terminalTabs'
import { useDiscardFile } from '../useDiscardFile'
import { useWorkspace } from '../workspaceContext'
import { DocPane } from './DocPane'
import { PullPane } from './PullPane'
import { PanelTerminal } from './PanelTerminal'
import { WorktreesSurface } from './WorktreesSurface'

const loadTopFolder = (term: number) => repoTree(term, null)

/** What the switcher offers: every session is a terminal already, and a split gives it a second shell. */
const OFFERED: readonly SurfaceKind[] = ['files', 'changes', 'pulls', 'worktrees', 'skills']

/** How many files the focused session's checkout has changed, for the switcher's count; the query Files and Changes share. */
function useChangedCount(term: number | null, machine: number): number {
  const machineKey = machine === LOCAL_MACHINE ? [] : [machine]
  const diff = useRepoQuery(term ?? -1, ['diff', ...machineKey], () => repoDiff(term ?? -1, null, machine), CHANGES_REFRESH_MS, term !== null)
  return diff.data?.files.length ?? 0
}

/** How long the panel takes to slide out (`--panel-out`); it stays drawn until then. */
const PANEL_EXIT_MS = 220
/** How long a closed file takes to slide out of the panel (`--t-slow`). */
const SHEET_EXIT_MS = 260

/** What the panel's sheet holds: a file's pane, or a pull request. */
type Sheet = { sessionId: string; max: boolean } & ({ pane: PaneSlot; shown: Arrangement } | { pull: OpenPull })

function sameSheet(a: Sheet, b: Sheet): boolean {
  if (a.max !== b.max) return false
  if ('pull' in a) return 'pull' in b && a.pull === b.pull
  return 'pane' in b && a.pane === b.pane && a.shown === b.shown
}

/**
 * The side panel for the focused session: Files, Changes, Pull requests, Worktrees and Skills. It floats over the panes' edge (or, pinned, takes a column),
 * and while it floats a file or a pull request picked in it opens as a sheet inside it.
 */
export function WorkspaceSidePanel() {
  const { inspectOpen, inspectRefusal, focusMode, inspectTerm, focusedSession, turnDiff, setTurnDiff, setInspectOpen, flash, openDocument, copyText, tab: arrangement, narrow, panelOf, changePanel, pinTerminal, addAgentTerminal, closeAgentTerminals, agentTerminals, signInGitHub, gitHubSignInsEnded, setPanelFocused, root, preferences, setPreferences, closePaneById, setLayout, modalOpen, shownPull, openPull, closePull } = useWorkspace()
  const reducedMotion = useReducedMotion()
  const presence = usePresence(inspectOpen, PANEL_EXIT_MS, reducedMotion)
  const floating = panelPlacement(narrow, preferences.panelPinned) === 'floating'
  // The file open in front, drawn inside the panel while it floats (WorkspaceMain draws it over the terminals otherwise).
  const { sheet, sheetMax } = arrangement === undefined ? { sheet: undefined, sheetMax: false } : sheetOf(arrangement)
  const holds = sheetInPanel({ open: inspectOpen, focusMode, session: true, refused: false, narrow, pinned: preferences.panelPinned })
  const heldFile: Sheet | null = holds && sheet !== undefined && arrangement !== undefined ? { sessionId: sheet.sessionId, pane: sheet, shown: arrangement, max: sheetMax } : null
  // A pull request lies over an open file: it was picked after it.
  const held: Sheet | null = holds && shownPull !== null ? { sessionId: shownPull.sessionId, pull: shownPull, max: shownPull.max } : heldFile
  // A closed sheet stays drawn while it slides out, so the list beside it never moves.
  const [last, setLast] = useState(held)
  if (held !== null && (last === null || !sameSheet(last, held))) setLast(held)
  const sheetPresence = usePresence(held !== null, SHEET_EXIT_MS, reducedMotion)
  const drawnSheet = held ?? (sheetPresence.leaving && floating && last?.sessionId === focusedSession?.id ? last : null)
  const discardFile = useDiscardFile()
  // Files reads this computer's checkouts, so nothing is read ahead for a session of another machine.
  usePreloadFiles(focusedSession?.machineName === null ? inspectTerm : null, loadTopFolder)
  const changedCount = useChangedCount(inspectOpen ? inspectTerm : null, focusedSession?.machine ?? LOCAL_MACHINE)
  if (!presence.shown || focusMode || !focusedSession || inspectRefusal !== null) return null
  const session = focusedSession
  const panel = panelOf(session.id)
  const terminals = agentTerminals.get(session.id) ?? []
  const nameOf = (tab: PanelTab) => (tab.kind === 'terminal' ? terminalName(terminals, tab.id) : SURFACES[tab.kind].label)
  const closeFile = () => { if (sheet !== undefined) closePaneById(sheet.id) }
  // The drawer goes with whatever is open in it. A file with unsaved edits is asked about first, and keeping on
  // editing keeps the drawer as it is.
  const closeAll = () => {
    const close = () => { closePull(); if (heldFile !== null) closeFile(); setInspectOpen(false); setTurnDiff(null) }
    if (heldFile !== null && 'pane' in heldFile) guardDrafts(inPane(heldFile.pane.id), close)
    else close()
  }
  // Going to another tab puts away what was open beside the last one. Unsaved edits are asked about first.
  const leaveSheet = (go: () => void) => {
    if (held === null) { go(); return }
    const leave = () => { closePull(); if (heldFile !== null) closeFile(); go() }
    if (heldFile !== null && 'pane' in heldFile) guardDrafts(inPane(heldFile.pane.id), leave)
    else leave()
  }
  const open = (kind: SurfaceKind) => {
    leaveSheet(() => {
      if (SURFACES[kind].many) addAgentTerminal(session.id)
      else changePanel(session.id, (current) => openTab(current, tabOf(kind)))
    })
  }
  const close = (id: string) => {
    const tab = panel.tabs.find((each) => each.id === id)
    if (tab === undefined) return
    // A terminal's tab is its shell: closing it ends the shell, so it asks first, and the tab goes when the shell has.
    if (tab.kind === 'terminal') closeAgentTerminals([id], nameOf(tab))
    else changePanel(session.id, (current) => closeTab(current, id))
    if (tab.kind === 'changes') setTurnDiff(null)
  }
  const closeOthers = (id: string) => {
    const shells = panel.tabs.filter((tab) => tab.id !== id && tab.kind === 'terminal')
    const closeThem = () => { changePanel(session.id, (current) => closeOtherTabs(current, id)) }
    const only = shells.length === 1 ? shells[0] : undefined
    if (shells.length === 0) closeThem()
    else closeAgentTerminals(shells.map((tab) => tab.id), only ? nameOf(only) : `${String(shells.length)} terminals`, closeThem)
  }
  // The checkout's folder on its own machine, which a project path is under.
  const checkout = session.repoRoot ?? session.cwd
  const files: FileActions = {
    openPath: openFileOf(arrangement, session.id),
    onOpen: (path, source, how) => {
      openDocument(session.id, path, { mode: how?.asChanges === true ? 'changes' : modeAskedBy(source, isMarkdownPath(path)), ...(how?.range === undefined ? {} : { range: how.range }), key: Date.now() })
      if (PICKING_A_FILE_HIDES_THE_PANEL) setInspectOpen(false)
    },
    onCopyPath: (path) => { copyText(fullPathOf(checkout, path), 'Path') },
    onCopyRelativePath: (path) => { copyText(path, 'Relative path') },
    // The file manager is this computer's, so a file on another machine has nothing to show in it.
    onReveal: session.machineName === null ? (path) => { revealInExplorer(fullPathOf(checkout, path)).catch((error: unknown) => { toast.failed('Could not show the file', error) }) } : undefined,
    // The checkout is named by the pane the repository is read through, so there is nothing to discard from without one.
    onDiscard: inspectTerm === null ? undefined : (file) => { discardFile(session, inspectTerm, file) },
    menuRoot: root,
  }
  const body = (tab: PanelTab) => {
    switch (tab.kind) {
      case 'pulls': {
        const named = session.machineName === null ? null : machineLabel(session.machineName)
        return <PullRequestsSurface key={checkout} folder={checkout} machine={session.machine} where={named ?? 'this computer'} onSignInThere={() => { signInGitHub(session.machine, named ?? '') }} signInsEnded={gitHubSignInsEnded} openNumber={shownPull?.number ?? null} onOpen={(pull) => { openPull({ sessionId: session.id, machine: session.machine, folder: checkout, number: pull.number, url: pull.url }) }} />
      }
      case 'terminal':
        return <PanelTerminal terminalId={tab.id} leaving={presence.leaving} />
      case 'worktrees':
        if (inspectTerm === null) return <p className="mx-inspect-note" role="status">{SURFACES[tab.kind].label} can’t be read while the Maiker service is not connected.</p>
        return <WorktreesSurface session={session} term={inspectTerm} />
      case 'skills':
        // The service reads this computer's disk only.
        if (session.machineName !== null) return <p className="mx-inspect-note" role="status">Skills are shown for sessions on this computer. This one is on {session.machineName}.</p>
        return <SkillsTab key={checkout} folder={checkout} projectName={projectOf(session)} onOpenProjectFile={(path) => { files.onOpen(path, 'files') }} />
      case 'files':
      case 'changes':
        // With the service away nothing can be asked, and no terminal started either.
        if (inspectTerm === null) return <p className="mx-inspect-note" role="status">{SURFACES[tab.kind].label} can’t be read while the Maiker service is not connected.</p>
        return (
          <RepoSurface
            kind={tab.kind}
            term={inspectTerm}
            {...(session.branch ? { branch: session.branch } : {})}
            project={{ name: projectOf(session), colour: projectColor(projectOf(session)) }}
            machine={session.machine}
            files={files}
            {...(session.machineName === null && session.repoRoot !== null ? { changeActions: { folder: session.repoRoot, machine: session.machine, suggested: suggestedCommitMessage(session) } } : {})}
            {...(turnDiff?.sessionId === session.id ? { turnScope: { turn: turnDiff.turn, onAllChanges: () => { setTurnDiff(null) } } } : {})}
            {...(session.machineName !== null ? { changeActions: { folder: session.repoRoot ?? '', machine: session.machine, term: inspectTerm, suggested: suggestedCommitMessage(session) } } : {})}
            onNotice={flash}
          />
        )
    }
  }
  return (
    <SidePanel
      key={session.id}
      tabs={panel.tabs}
      active={panel.active}
      offered={OFFERED}
      counts={{ changes: changedCount }}
      {...(drawnSheet !== null ? { sheet: { node: 'pull' in drawnSheet ? <PullPane pull={drawnSheet.pull} /> : <DocPane shown={drawnSheet.shown} pane={drawnSheet.pane} kept={false} expand={{ on: drawnSheet.max, toggle: () => { setLayout((current) => toggleMaximize(current, drawnSheet.pane.id)) } }} />, max: drawnSheet.max, leaving: held === null } } : {})}
      nameOf={nameOf}
      menuRoot={root}
      leaving={presence.leaving}
      floating={floating}
      escapeFromAnywhere={floating && !modalOpen}
      {...(narrow ? {} : { pinned: { on: preferences.panelPinned, toggle: () => { setPreferences((current) => ({ ...current, panelPinned: !current.panelPinned })) } } })}
      onOpen={open}
      onShow={(id, by) => {
        const show = () => {
          changePanel(session.id, (current) => showTab(current, id))
          // A clicked terminal tab takes the keys; one reached with the arrows leaves them on the tabs, to walk on.
          setPanelFocused(by === 'pointer' && panel.tabs.some((tab) => tab.id === id && tab.kind === 'terminal'))
        }
        if (id === panel.active) show()
        else leaveSheet(show)
      }}
      onClose={close}
      onCloseOthers={closeOthers}
      onPin={(id) => { pinTerminal(session.id, id) }}
      // The file it holds goes with it, so it does not drop onto the terminals as the panel slides out.
      onClosePanel={closeAll}
    >
      {body}
    </SidePanel>
  )
}
