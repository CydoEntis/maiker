import { revealInExplorer } from '@/api/reveal'
import { modeAskedBy } from '@/features/documents/documentEdit'
import { repoTree } from '@/features/inspect/api'
import type { FileActions } from '@/features/inspect/fileMenu'
import { fullPathOf } from '@/features/inspect/format'
import { closeOtherTabs, closeTab, openTab, showTab, SURFACE_KINDS, tabOf, type PanelTab, type SurfaceKind } from '@/features/inspect/panelTabs'
import { RepoSurface } from '@/features/inspect/RepoSurface'
import { SidePanel } from '@/features/inspect/SidePanel'
import { SURFACES } from '@/features/inspect/surfaces'
import { usePreloadFiles } from '@/features/inspect/useRepoQuery'
import { toast } from '@/lib/toast'
import { usePresence } from '@/lib/usePresence'
import { useReducedMotion } from './motion'
import { suggestedCommitMessage } from '../model/agentMessage'
import { openFileOf, panelPlacement, PICKING_A_FILE_HIDES_THE_PANEL } from '../model/filePane'
import { terminalName } from '../model/terminalTabs'
import { useDiscardFile } from '../useDiscardFile'
import { useWorkspace } from '../workspaceContext'
import { PanelTerminal } from './PanelTerminal'

const loadTopFolder = (term: number) => repoTree(term, null)

/** How long the panel takes to slide out (`--panel-out`); it stays drawn until then. */
const PANEL_EXIT_MS = 220

/**
 * The side panel for the focused session: the session's own tabs of surfaces. A card beside the main pane, or, while
 * a file is open in the file pane, a float over that pane's right.
 */
export function WorkspaceSidePanel() {
  const { inspectOpen, inspectRefusal, focusMode, inspectTerm, focusedSession, turnDiff, setTurnDiff, setInspectOpen, flash, openDocument, copyText, tab: arrangement, narrow, panelOf, changePanel, pinTerminal, addAgentTerminal, closeAgentTerminals, agentTerminals, setPanelFocused, root, preferences, setPreferences } = useWorkspace()
  const presence = usePresence(inspectOpen, PANEL_EXIT_MS, useReducedMotion())
  const discardFile = useDiscardFile()
  // Files reads this computer's checkouts, so nothing is read ahead for a session of another machine.
  usePreloadFiles(focusedSession?.machineName === null ? inspectTerm : null, loadTopFolder)
  if (!presence.shown || focusMode || !focusedSession || inspectRefusal !== null) return null
  const session = focusedSession
  const panel = panelOf(session.id)
  const terminals = agentTerminals.get(session.id) ?? []
  const nameOf = (tab: PanelTab) => (tab.kind === 'terminal' ? terminalName(terminals, tab.id) : SURFACES[tab.kind].label)
  // Files and Changes only: every session is a terminal already, and a split gives it a second shell. A terminal tab
  // opened before stays until it is closed.
  const offered = SURFACE_KINDS.filter((kind) => kind !== 'terminal')
  const open = (kind: SurfaceKind) => {
    if (SURFACES[kind].many) addAgentTerminal(session.id)
    else changePanel(session.id, (current) => openTab(current, tabOf(kind)))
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
      openDocument(session.id, path, { mode: how?.asChanges === true ? 'changes' : modeAskedBy(source), ...(how?.range === undefined ? {} : { range: how.range }), key: Date.now() })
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
      case 'terminal':
        return <PanelTerminal terminalId={tab.id} leaving={presence.leaving} />
      case 'files':
      case 'changes':
        // With the service away nothing can be asked, and no terminal started either.
        if (inspectTerm === null) return <p className="mx-inspect-note" role="status">{SURFACES[tab.kind].label} can’t be read while the Maiker service is not connected.</p>
        return (
          <RepoSurface
            kind={tab.kind}
            term={inspectTerm}
            {...(session.branch ? { branch: session.branch } : {})}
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
      offered={offered}
      nameOf={nameOf}
      menuRoot={root}
      leaving={presence.leaving}
      floating={panelPlacement(narrow, preferences.panelPinned) === 'floating'}
      {...(narrow ? {} : { pinned: { on: preferences.panelPinned, toggle: () => { setPreferences((current) => ({ ...current, panelPinned: !current.panelPinned })) } } })}
      onOpen={open}
      onShow={(id, by) => {
        changePanel(session.id, (current) => showTab(current, id))
        // A clicked terminal tab takes the keys; one reached with the arrows leaves them on the tabs, to walk on.
        setPanelFocused(by === 'pointer' && panel.tabs.some((tab) => tab.id === id && tab.kind === 'terminal'))
      }}
      onClose={close}
      onCloseOthers={closeOthers}
      onPin={(id) => { pinTerminal(session.id, id) }}
      onClosePanel={() => { setInspectOpen(false); setTurnDiff(null) }}
    >
      {body}
    </SidePanel>
  )
}
