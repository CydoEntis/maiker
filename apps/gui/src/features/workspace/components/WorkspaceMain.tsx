import { guardDrafts, inPane } from '@/features/documents/draftGuard'
import { ADD_MACHINE } from '../useOpenProject'
import { Fragment, useState } from 'react'
import { useShortcutText } from '@/features/shortcuts/platform'
import { SplitHandle } from './SplitHandle'
import { FindBar } from '@/features/find/FindBar'
import { LookingForSessions } from './states'
import { EmptyStart } from './EmptyStart'
import { paneColumns, setColumnWidths, setPaneHeights } from '../model/layout'
import { sheetInPanel, sheetOf } from '../model/filePane'
import { PullPane } from './PullPane'
import { displayName } from '../model/session'
import { WorkspacePane } from './WorkspacePane'
import { DocPane } from './DocPane'
import { usePresence } from '@/lib/usePresence'
import { useReducedMotion } from './motion'
import { useWorkspace } from '../workspaceContext'
import { TerminalDock, TERMINAL_DOCK_EXIT_MS } from './TerminalDock'

/** The main area with no tab in it: the empty state once the service has listed its sessions. */
function MainEmpty() {
  const { sessionsListed, sessions, canStart, newTerminal, setOpenProject } = useWorkspace()
  const shortcutText = useShortcutText()
  if (!sessionsListed) return <LookingForSessions />
  return <EmptyStart running={sessions.length > 0} canStart={canStart} newTerminalKeys={shortcutText('new-terminal')} onNewTerminal={() => { newTerminal() }} onAddMachine={() => { setOpenProject(ADD_MACHINE) }} />
}

/** The middle of the window: find, the service's state, and the panes of each mounted tab. */
export function WorkspaceMain() {
  const { sessions, focusedSession, preferences, findOpen, online, heads, focusedId, terminalHandles, showSessionById, setFindOpen, tab, mountedTabs, layout, narrow, setLayout, closingPanes, paneCountOf, terminalShown, setDockFocused, sessionMap, closePaneById, inspectOpen, focusMode, inspectRefusal, setInspectOpen, setTurnDiff, shownPull, closePull } = useWorkspace()
  // The side panel holds the file's sheet while it shows and floats (WorkspaceSidePanel); the terminals still dim behind it.
  const inPanel = sheetInPanel({ open: inspectOpen, focusMode, session: focusedSession !== undefined, refused: inspectRefusal !== null, narrow, pinned: preferences.panelPinned })
  const reduced = useReducedMotion()
  const terminal = usePresence(terminalShown, TERMINAL_DOCK_EXIT_MS, reduced)
  // The dock shows the focused session's terminals; while it slides out it keeps the session it was showing.
  const [dockAgentId, setDockAgentId] = useState(focusedSession?.id)
  if (terminalShown && focusedSession !== undefined && focusedSession.id !== dockAgentId) setDockAgentId(focusedSession.id)
  const dockAgent = dockAgentId === undefined ? undefined : sessionMap.get(dockAgentId)
  const dock = terminal.shown && dockAgent !== undefined ? preferences.terminalDock : null
  return (
    <div className="mx-main-wrap">
              <div className="mx-termwrap" data-dock={dock ?? undefined} data-leaving={terminal.leaving ? 'true' : undefined}>
              <main className="mx-main" aria-label="Terminals" onPointerDownCapture={() => { setDockFocused(false) }}>
                {findOpen && (
                  <FindBar
                    online={online}
                    otherMachines={heads.length > 0}
                    findInPane={(query, direction) => {
                      if (!focusedId) return false
                      return terminalHandles.current.get(focusedId)?.find(query, direction) ?? false
                    }}
                    clearPane={() => {
                      if (!focusedId) return
                      terminalHandles.current.get(focusedId)?.clearFind()
                    }}
                    nameOf={(term, machine) => { const found = sessions.find((item) => item.machine === machine && item.pane === term); return found ? displayName(found) : null }}
                    onOpenSession={(term, machine) => { const found = sessions.find((item) => item.machine === machine && item.pane === term); if (found) showSessionById(found.id) }}
                    onClose={() => { setFindOpen(false); if (focusedId) terminalHandles.current.get(focusedId)?.focus() }}
                  />
                )}
                {tab ? (
                  <div className="mx-pane-stack">
                  {mountedTabs.map((tab) => {
                  const kept = tab.id !== layout.activeId
                  // A file opens as a sheet over the terminals, never as a column beside them: a terminal told a new size
                  // redraws its shell and garbles. The newest file is the sheet; maximised, it covers the terminals.
                  const { sheet, sheetMax, terminals } = sheetOf(tab)
                  // A pull request being read lies where a file's sheet would, over one that is open.
                  const pull = kept ? null : shownPull
                  // Two panes or more on screen, whether the arrangement holds several or a session is split: each is a card of its own.
                  const onScreen = terminals.max === null ? terminals.panes : terminals.panes.filter((pane) => pane.id === terminals.max)
                  const paneCount = onScreen.reduce((count, pane) => count + paneCountOf(pane), 0)
                  return (
                  <div key={tab.id} className={`mx-panes${paneCount > 1 ? ' is-split' : ''}${kept ? ' is-kept' : ''}`} aria-hidden={kept ? true : undefined} inert={kept}>
                    {paneColumns(terminals, narrow).map((column, columnIndex, columns) => (
                      <Fragment key={column[0]?.id ?? columnIndex}>
                        {columnIndex > 0 && tab.max === null && !narrow && (
                          <SplitHandle
                            axis="columns"
                            index={columnIndex - 1}
                            onResize={(widths) => { setLayout((current) => setColumnWidths(current, tab.id, widths)) }}
                            onReset={() => { setLayout((current) => setColumnWidths(current, tab.id, null)) }}
                          />
                        )}
                      <div className={`mx-pane-column${column.every((pane) => closingPanes.has(pane.id)) ? ' is-closing' : ''}`} style={tab.widths && tab.max === null && !narrow && tab.widths.length === columns.length ? { flexGrow: tab.widths[columnIndex] } : undefined}>
                        {column.map((pane, rowIndex) => (
                          <Fragment key={pane.id}>
                            {rowIndex > 0 && tab.max === null && !narrow && (
                              <SplitHandle
                                axis="rows"
                                index={rowIndex - 1}
                                onResize={(heights) => { setLayout((current) => setPaneHeights(current, tab.id, pane.col, heights)) }}
                                onReset={() => { setLayout((current) => setPaneHeights(current, tab.id, pane.col, null)) }}
                              />
                            )}
                            <div className={`mx-pane-cell${closingPanes.has(pane.id) ? ' is-closing' : ''}`} style={pane.h !== undefined && tab.max === null && !narrow ? { flexGrow: pane.h } : undefined}>
                              {pane.doc ? <DocPane shown={tab} pane={pane} kept={kept} /> : <WorkspacePane shown={tab} pane={pane} kept={kept} />}
                            </div>
                          </Fragment>
                        ))}
                      </div>
                      </Fragment>
                    ))}
                    {/* While the side panel floats over them, or a sheet does, the terminals dim under a veil so what
                        lies over them reads; a click on it puts the sheet away first, then the panel. */}
                    {!kept && (
                      <SheetVeil
                        on={sheet !== undefined || pull !== null || inPanel}
                        reduced={reduced}
                        onDismiss={() => {
                          // The floating drawer goes whole, with what is open in it; unsaved edits are asked about first.
                          const close = () => {
                            if (pull !== null) closePull()
                            if (sheet !== undefined) closePaneById(sheet.id)
                            if (inPanel) { setInspectOpen(false); setTurnDiff(null) }
                          }
                          if (sheet !== undefined) guardDrafts(inPane(sheet.id), close)
                          else close()
                        }}
                      />
                    )}
                    {pull !== null && !inPanel && (
                      <div
                        className={`mx-sheet${pull.max ? ' is-max' : ''}`}
                        onKeyDown={(event) => {
                          if (event.key !== 'Escape' || event.defaultPrevented) return
                          event.stopPropagation()
                          closePull()
                        }}
                      >
                        <PullPane pull={pull} takeKeys />
                      </div>
                    )}
                    {sheet !== undefined && pull === null && (
                      <>
                        {!(inPanel && !kept) && <div
                          className={`mx-sheet${sheetMax ? ' is-max' : ''}`}
                          onKeyDown={(event) => {
                            if (event.key !== 'Escape' || event.defaultPrevented) return
                            event.stopPropagation()
                            closePaneById(sheet.id)
                          }}
                        >
                          <DocPane shown={tab} pane={sheet} kept={kept} />
                        </div>}
                      </>
                    )}
                  </div>
                  )
                  })}
                  </div>
                ) : <MainEmpty />}
              </main>
              {dock !== null && dockAgent !== undefined && <TerminalDock agent={dockAgent} leaving={terminal.leaving} />}
              </div>
            </div>
  )
}

/** How long the veil takes to fade away (`--panel-out`). */
const VEIL_EXIT_MS = 220

/** The dimming behind the side panel or a file's sheet. It fades out as they leave, taking no more clicks. */
function SheetVeil({ on, reduced, onDismiss }: { on: boolean; reduced: boolean; onDismiss: () => void }) {
  const { shown, leaving } = usePresence(on, VEIL_EXIT_MS, reduced)
  if (!shown) return null
  return <div className={`mx-sheet-veil${leaving ? ' is-leaving' : ''}`} aria-hidden="true" onPointerDown={leaving ? undefined : onDismiss} />
}
