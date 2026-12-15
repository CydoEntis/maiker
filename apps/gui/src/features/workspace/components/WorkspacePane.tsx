import { paneColour } from '../model/paneColour'
import { movePanes } from './paneTransition'
import { toast } from '@/lib/toast'
import { TerminalView } from '@/TerminalView'
import { useTipWithKeys } from '@/features/shortcuts/platform'
import { useWorkspace } from '../workspaceContext'
import { PaneCard } from './PaneCard'
import { leafKey } from './dragSession'
import { SplitPane, SplitPlaceholder } from './SplitPane'
import { SplitTree } from './SplitTree'
import { AGENT_LEAF, leavesOf } from '../model/splitTree'
import { type Arrangement, focusPane, type PaneSlot, toggleMaximize } from '../model/layout'
import { isShell } from '../model/sidebar'
import { agentElsewhere, takesKeys } from '../model/session'
import { ShowSidebarButton } from './ShowSidebarButton'

/** Ctrl+L: a shell clears its screen and keeps what was typed. */
const CLEAR_SCREEN = '\x0c'

/**
 * One pane of the layout: its header and the session's terminal.
 * A pane of a tab kept out of sight keeps its terminal mounted and paused, so going back to the tab shows it at once.
 */
export function WorkspacePane({ shown, pane, kept }: {
  shown: Arrangement
  pane: PaneSlot
  kept: boolean
}) {
  const { paneSessions, ownsTerminals, panelFocused, outsidePanes, dropId, dragId, dropLeaf, dragLeaf, dropZone, online, setOpenAsk, preferences, addAgentTerminal, root, look, modalOpen, mirrorInput, openPath, pasteImage, terminalHandles, setLayout, split, closePaneById, sendTo, copyPathOf, restartPane, setRenameId, splitsOf, splitRefusalOf, focusSplit, resizeSplit, closeSplit, sessionMap, dockFocused, sidebarMode, toggleSidebar, focusMode } = useWorkspace()
  const tip = useTipWithKeys()
  const session = paneSessions.get(pane.sessionId)
  if (!session) return null
  const focused = pane.id === shown.focus && !kept
  // The session's own panes: its agent's, and a shell for each split. One pane is the whole tree.
  const splits = splitsOf(session)
  const isSplit = leavesOf(splits.tree).length > 1
  const splitRefusal = splitRefusalOf(session)
  const focusLeafOf = (leaf: string) => {
    setLayout((current) => focusPane(current, pane.id))
    focusSplit(session.id, leaf)
  }
  const terminals = ownsTerminals(session)
  // A shell is a terminal already: its menu keeps Clear and Copy folder path in place of New terminal.
  const shell = isShell(session)
  const agentPane = (
    <PaneCard
      pane={pane}
      index={shown.panes.findIndex((candidate) => candidate.id === pane.id)}
      leading={sidebarMode === 'hidden' && !focusMode && shown.panes[0]?.id === pane.id ? <ShowSidebarButton onShow={toggleSidebar} tip={tip('Show sidebar', 'toggle-sidebar')} /> : undefined}
      session={session}
      paneCount={shown.panes.length}
      leaf={isSplit ? leafKey(session.id, AGENT_LEAF) : undefined}
      // A file's sheet is not a pane beside it: only terminals make a pane a card of its own.
      card={isSplit || shown.panes.filter((each) => each.doc === undefined).length > 1}
      colour={paneColour(session, preferences.paneColourBy)}
      tinted={preferences.paneTint}
      splitRefusal={splitRefusal}
      broadcast={shown.broadcast === true}
      focused={focused && !outsidePanes && splits.focus === AGENT_LEAF}
      maximized={shown.max === pane.id}
      dropTarget={dropId === pane.id && dragId !== pane.id}
      dragging={dragId === pane.id}
      dropWord={dragId === null ? 'Drop to show it here' : 'Drop to swap'}
      {...(terminals && !shell ? { onNewTerminal: () => { addAgentTerminal(session.id) } } : {})}
      online={online}
      portalContainer={root}
      terminal={
        <TerminalView
          key={session.id}
          conversation={session.conversation}
          desktop
          fontSize={preferences.terminalFontSize}
          look={look}
          label={`Shell in ${session.cwdLabel}`}
          inputDisabled={!takesKeys(session, online)}
          ended={session.ended}
          focused={focused && splits.focus === AGENT_LEAF && !modalOpen && !dockFocused && !panelFocused}
          paused={kept}
          onInput={(data) => { mirrorInput(session.id, data) }}
          onOpenPath={(path, line) => { openPath(session, path, line) }}
          onPasteImage={(image) => { pasteImage(session.id, image) }}
          agentElsewhere={agentElsewhere(session)}
          onHandle={(handle) => {
            if (handle) terminalHandles.current.set(session.id, handle)
            else terminalHandles.current.delete(session.id)
          }}
        />
      }
      onFocus={() => { focusLeafOf(AGENT_LEAF) }}
      onSplit={(paneId, direction) => {
        focusLeafOf(AGENT_LEAF)
        split(paneId, direction, AGENT_LEAF)
      }}
      onToggleMaximize={(paneId) => { movePanes(() => { setLayout((current) => toggleMaximize(current, paneId)) }) }}
      onClose={closePaneById}
      onClear={() => { void sendTo(session, CLEAR_SCREEN).catch((error: unknown) => { toast.failed('Could not clear the screen', error) }) }}
      onCopyPath={() => { copyPathOf(session.id) }}
      onRename={() => { setRenameId(session.id) }}
      onRestart={restartPane}
      outsideAsks={{ onHelpers: () => { setOpenAsk({ kind: 'helpers', sessionId: session.id }) }, onSecret: (askId) => { setOpenAsk({ kind: 'secret', sessionId: session.id, askId }) } }}
    />
  )
  return (
    <SplitTree
      tree={splits.tree}
      leafKeyOf={(leaf) => leafKey(session.id, leaf)}
      dropLeaf={dragLeaf !== null && dropLeaf !== dragLeaf ? dropLeaf : null}
      dropZone={dropZone}
      onResize={(path, ratio) => { resizeSplit(session.id, path, ratio) }}
      renderPane={(leaf) => {
        if (leaf === AGENT_LEAF) return agentPane
        const shell = sessionMap.get(leaf)
        // A shell's terminal is built when its session is on screen: one kept mounted out of sight would hold a GPU
        // context for a pane nobody is looking at, and a browser has few of those.
        if (kept) return null
        // A shell just started, or just closed, is not in the list yet or any more: its card stands in its room
        // meanwhile, so the split glides open around a pane and a close fades a pane out, never an empty gap.
        if (shell === undefined) return <SplitPlaceholder id={leaf} />
        return (
          <SplitPane
            slotId={pane.id}
            leaf={leafKey(session.id, leaf)}
            owner={session}
            shell={shell}
            number={splits.numbers[leaf]}
            focused={focused && !outsidePanes && splits.focus === leaf}
            splitRefusal={splitRefusal}
            onFocus={() => { focusLeafOf(leaf) }}
            onSplit={(direction) => {
              focusLeafOf(leaf)
              split(pane.id, direction, leaf)
            }}
            onClose={() => { closeSplit(session, leaf) }}
          />
        )
      }}
    />
  )
}
