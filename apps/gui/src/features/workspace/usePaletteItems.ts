import { type Dispatch, type SetStateAction, useCallback, useMemo } from 'react'
import { type Platform, type ShortcutAction, shortcutText } from './model/shortcuts'
import type { RunShortcut } from './useShortcuts'
import type { MachineHead } from './model/machines'
import { toast } from '@/lib/toast'
import type { DesktopSettingsSection } from '@/features/settings/components/DesktopSettings'
import type { SettingsPreferences } from '@/features/settings/preferences'
import { activeArrangement, type Layout, setColumnWidths } from './model/layout'
import type { SplitDir } from './model/splitTree'
import type { SessionView } from './model/session'
import { byUrgency, isShell, rowTitle } from './model/sidebar'
import { outputSnippet, type PaletteItem } from './model/palette'
import type { SearchHit } from '@/features/find/api'
import { THEMES } from './theme/themes'
import { SETUP_AGENTS } from '@/features/welcome/setup'
import { ADD_MACHINE, type OpenProjectRequest } from './useOpenProject'

/** The command palette's list: sessions, actions and themes. */
export function usePaletteItems({ paletteOpen, platform, layout, sessions, projectOf, showSessionById, focusedMachineNumber, newTerminal, focusedSession, addAgentTerminal, runShortcut, heads, online, preferences, setPreferences, split, setSettingsSection, inspectRefusal, setInspectOpen, showPanelView, setFindOpen, setFocusMode, setShortcutsOpen, setLayout, startAgent, setRecentOpen, setImportOpen, setOpenProject }: {
  /** The project Workspace… opens (`workspaceTargetOf`); null when no project on this computer is in front or picked. */
  /** Asks for a file to pull from the machine of a session. */
  paletteOpen: boolean
  platform: Platform
  layout: Layout
  sessions: SessionView[]
  projectOf: Map<string, { name: string; key: string }>
  showSessionById: (sessionId: string) => void
  focusedMachineNumber: number
  newTerminal: (machine?: number, folder?: string) => void
  focusedSession: SessionView | undefined
  addAgentTerminal: (agentId: string) => void
  runShortcut: RunShortcut
  heads: MachineHead[]
  online: boolean
  preferences: SettingsPreferences
  setPreferences: Dispatch<SetStateAction<SettingsPreferences>>
  split: (paneId: string | null, direction: SplitDir) => void
  setSettingsSection: Dispatch<SetStateAction<DesktopSettingsSection | null>>
  inspectRefusal: string | null
  setInspectOpen: Dispatch<SetStateAction<boolean>>
  /** Opens the focused session's side panel on one surface. */
  showPanelView: (view: 'changes' | 'files') => void
  setFindOpen: Dispatch<SetStateAction<boolean>>
  setFocusMode: Dispatch<SetStateAction<boolean>>
  setShortcutsOpen: Dispatch<SetStateAction<boolean>>
  setLayout: Dispatch<SetStateAction<Layout>>
  startAgent: (program: string) => void
  setRecentOpen: Dispatch<SetStateAction<boolean>>
  setImportOpen: Dispatch<SetStateAction<boolean>>
  setOpenProject: (request: OpenProjectRequest) => void
}) {
  const paletteItems: PaletteItem[] = useMemo(() => {
    // Thirty-odd items with closures, built only while the palette can show them.
    if (!paletteOpen) return []
    const keys = (shortcut: ShortcutAction) => shortcutText(shortcut, platform, preferences.keyOverrides)
    const action = (id: string, label: string, run: () => void, shortcut?: string): PaletteItem => ({ id, label, kind: 'Action', run, ...(shortcut ? { shortcut } : {}) })
    const showing = activeArrangement(layout)
    // Sessions first, most urgent first, then actions: what the palette is mostly for is jumping.
    const urgent = byUrgency(sessions)
    const sessionItems: PaletteItem[] = urgent.map((member) => ({
      id: `session-${member.id}`,
      label: rowTitle(member),
      detail: `${member.process} · ${projectOf.get(member.id)?.name ?? member.cwdLabel}`,
      kind: 'Session',
      status: member.status,
      ...(member.status === 'needs' ? { badge: 'Needs you' } : {}),
      run: () => { showSessionById(member.id) },
    }))
    const items: PaletteItem[] = [
      ...sessionItems,
      action('recent-sessions', 'Recent sessions…', () => { setRecentOpen(true) }),
      action('import-sessions', 'Bring in sessions…', () => { setImportOpen(true) }),
      // Everything here acts where the palette was opened: a new terminal opens in the folder of the session in front.
      action('new-terminal', 'New terminal', () => { newTerminal(focusedMachineNumber, focusedSession?.cwd) }, keys('new-terminal')),
      ...(focusedSession && !isShell(focusedSession) ? [action('open-terminal', 'New terminal for this session', () => { addAgentTerminal(focusedSession.id) })] : []),
      ...heads.filter((head) => head.name !== null && head.chip?.tone === 'ok' && online).flatMap((head) => [
        action(`new-terminal-on-${head.key}`, `New terminal on ${head.label}…`, () => { newTerminal(head.machine) }),
      ]),
      // Splits are of the pane in front.
      ...(!focusedSession ? [] : [
        action('split-right', 'Split right', () => { split(null, 'right') }, keys('split-right')),
        action('split-down', 'Split down', () => { split(null, 'down') }, keys('split-down')),
      ]),
      action('usage', 'Open usage and cost', () => { setSettingsSection('usage') }, keys('usage')),
      action('jump-needs', 'Jump to the next session that needs you', () => { runShortcut('jump-needs') }, keys('jump-needs')),
      // The side panel shows the session in front, so with none there is nothing for it to show.
      ...(focusedSession ? [
        action('inspect', 'Show the side panel', () => { if (inspectRefusal !== null) toast.info(inspectRefusal); else setInspectOpen(true) }, keys('inspect')),
        action('show-changes', 'Show changes', () => { showPanelView('changes') }, keys('changes')),
        action('show-files', 'Show files', () => { showPanelView('files') }, keys('files')),
      ] : []),
      ...(focusedSession ? [action('new-worktree', 'New worktree', () => { runShortcut('new-worktree') }, keys('new-worktree'))] : []),
      action('find', 'Find in the pane or every session', () => { setFindOpen(true) }, keys('find')),
      action('broadcast', showing?.broadcast ? 'Stop broadcasting' : 'Broadcast typing to all panes', () => { runShortcut('broadcast') }, keys('broadcast')),
      action('focus', 'Focus mode', () => { setFocusMode(true) }, keys('focus-mode')),
      action('settings', 'Open settings', () => { setSettingsSection('general') }, keys('settings')),
      action('machines', 'Add a remote machine…', () => { setOpenProject(ADD_MACHINE) }, keys('add-machine')),
      action('shortcuts', 'Keyboard shortcuts', () => { setShortcutsOpen(true) }, keys('shortcuts')),
      ...(showing?.widths ? [action('reset-widths', 'Reset pane widths', () => { setLayout((current) => setColumnWidths(current, showing.id, null)) })] : []),
      ...SETUP_AGENTS.map(({ program, label }) => ({ ...action(`start-${program}`, `Start ${label}`, () => { startAgent(program) }), needsQuery: true })),
    ]
    for (const candidate of THEMES) items.push({ id: `theme-${candidate.name}`, label: candidate.name, detail: candidate.family, kind: 'Theme', needsQuery: true, run: () => { setPreferences((current) => ({ ...current, themeMode: candidate.light ? 'light' : 'dark', ...(candidate.light ? { lightTheme: candidate.name } : { darkTheme: candidate.name }) })) } })
    return items
  }, [paletteOpen, layout, sessions, focusedSession, heads, preferences.keyOverrides, platform, projectOf, showSessionById, focusedMachineNumber, newTerminal, addAgentTerminal, runShortcut, online, setPreferences, split, setSettingsSection, inspectRefusal, setInspectOpen, showPanelView, setFindOpen, setFocusMode, setShortcutsOpen, setLayout, startAgent, setRecentOpen, setImportOpen, setOpenProject])
  /** A line some session printed, as a row that opens that session; null when the pane is not one of the window's sessions. */
  const paletteOutputItem = useCallback((hit: SearchHit, query: string): PaletteItem | null => {
    const owner = sessions.find((member) => member.machine === hit.machine && member.pane === hit.term)
    if (!owner) return null
    return { id: `output-${String(hit.machine)}/${String(hit.term)}:${String(hit.line)}`, label: rowTitle(owner), detail: outputSnippet(hit.text, query), kind: 'Output', run: () => { showSessionById(owner.id) } }
  }, [sessions, showSessionById])
  return { paletteItems, paletteOutputItem }
}
