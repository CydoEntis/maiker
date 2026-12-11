import { TitleBar } from '@/components/TitleBar'
import { MaikerMark } from '@/components/ui/maiker-mark'
import { useShortcutText, useTipWithKeys } from '@/features/shortcuts/platform'
import { CoachMark } from '@/features/welcome/CoachMark'
import { useWorkspace } from '../workspaceContext'
import { shortcutKeys } from '../model/palette'
import { Icon } from './glyphs'
import { SidePanelButton } from './SidePanelButton'
import { WindowServiceChip } from './WindowServiceStatus'

/**
 * The window's title bar as the workspace fills it: the Maiker mark and name at the left, then the service's chip while
 * it cannot be reached; in the middle of the window the bar that opens the command palette; at the right the one
 * side-panel button (with its one-time tip after the first run) and the window buttons.
 */
export function AppTitleBar() {
  const { inspectOpen, inspectRefusal, focusedSession, focusMode, toggleInspect, modalOpen, welcomeOpen, setPaletteOpen } = useWorkspace()
  const tip = useTipWithKeys()
  const shortcutText = useShortcutText()
  const paletteKeys = shortcutText('palette')
  // Pressed only while the panel is drawn: it is kept open across sessions, and one it has nothing for has no panel.
  const shown = inspectOpen && !focusMode && focusedSession !== undefined && inspectRefusal === null
  const start = (
    <>
      <span className="mx-tbar-logo" data-tauri-drag-region>
        <MaikerMark />
        <span className="mx-tbar-word">Maiker</span>
      </span>
      <WindowServiceChip />
      {/* Centred on the window, not on the room left, so it stays put when the sidebar folds. */}
      <button type="button" className="mx-tbar-search" disabled={modalOpen || welcomeOpen} onClick={() => { setPaletteOpen(true) }}>
        <Icon name="search" size={13} />
        <span className="mx-tbar-search-words">Search sessions, projects and actions</span>
        {paletteKeys !== '' && <span className="mx-tbar-search-keys" aria-label={paletteKeys}>{shortcutKeys(paletteKeys).map((key, index) => <kbd key={`${key}-${String(index)}`} className="mx-keycap">{key}</kbd>)}</span>}
      </button>
    </>
  )
  const end = (
    <span className="mx-tbar-panels">
      <span className="mx-coach-anchor">
        <SidePanelButton shown={shown} available={focusedSession !== undefined && !focusMode} tip={tip('Side panel', 'inspect')} onToggle={toggleInspect} />
        <CoachMark panelShown={shown} covered={modalOpen || welcomeOpen} />
      </span>
    </span>
  )
  return <TitleBar start={start} end={end} />
}
