import { useEffect, useMemo, useRef, useState } from 'react'
import { windowRoot } from './windowRoot'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { ResultsList, ResultsOption } from '@/components/ui/results-list'
import { firstHitPerPane, searchPalette, shortcutKeys, withOutputHits, type PaletteItem, type PaletteSection } from '../model/palette'
import type { SearchHit } from '@/features/find/api'
import { usePaletteOutput } from '../usePaletteOutput'
import { Icon, type IconName } from './glyphs'
import { StatusIcon } from '@/components/ui/status-icon'

type Group = { id: string; name: string; holds: (item: PaletteItem) => boolean }

const inSection = (section: PaletteSection) => (item: PaletteItem): boolean => item.kind === 'Action' && (item.section ?? 'session') === section

/**
 * The palette's sections, in the order they are listed: the sessions first ("Recent sessions" until something is typed),
 * then the actions under named sections, then projects, themes and what sessions printed.
 */
const groupsFor = (filtering: boolean): readonly Group[] => [
  { id: 'chats', name: filtering ? 'Sessions' : 'Recent sessions', holds: (item) => item.kind === 'Session' },
  { id: 'session', name: 'Session actions', holds: inSection('session') },
  { id: 'panel', name: 'Panel', holds: inSection('panel') },
  { id: 'machines', name: 'Machines', holds: inSection('machines') },
  { id: 'app', name: 'App', holds: (item) => inSection('app')(item) || item.kind === 'Theme' },
  { id: 'projects', name: 'Projects', holds: (item) => item.kind === 'Project' },
  { id: 'in-sessions', name: 'In sessions', holds: (item) => item.kind === 'Output' },
]


/** The mark at a row's left, so a chat, a project and an action read apart before their words do. */
const MARKS: Record<PaletteItem['kind'], IconName> = { Session: 'chat', Project: 'folder', Action: 'prompt', Theme: 'palette', Output: 'terminal' }
const optionId = (index: number) => `mx-palette-option-${String(index)}`

type Props = {
  items: readonly PaletteItem[]
  /** A line a session printed as a row; null when it belongs to no session the window shows. */
  outputItem: (hit: SearchHit, query: string) => PaletteItem | null
  onClose: () => void
}

/** ⌘K: jump to a session, project, action or theme by typing a few letters of its name, or to a session by what it printed. */
export function CommandPalette({ items, outputItem, onClose }: Props) {
  const [query, setQuery] = useState('')
  const [selected, setSelected] = useState(0)
  const hits = usePaletteOutput(query)
  const results = useMemo(() => withOutputHits(searchPalette(items, query), firstHitPerPane(hits).flatMap((hit) => outputItem(hit, query) ?? [])), [items, query, hits, outputItem])
  // Each group keeps the search's ranking inside it; the arrows walk the rows in the order they are drawn.
  const filtering = query.trim() !== ''
  const groups = useMemo(() => groupsFor(filtering).map((group) => ({ ...group, items: results.filter(group.holds) })).filter((group) => group.items.length > 0), [results, filtering])
  const shown = useMemo(() => groups.flatMap((group) => group.items), [groups])
  const active = Math.min(selected, Math.max(0, shown.length - 1))
  const list = useRef<HTMLDivElement>(null)

  useEffect(() => {
    list.current?.querySelector<HTMLElement>('[aria-selected="true"]')?.scrollIntoView({ block: 'nearest' })
  }, [active, shown])

  const run = (item: PaletteItem | undefined) => {
    if (!item) return
    onClose()
    item.run()
  }
  const row = (item: PaletteItem, index: number) => (
    <ResultsOption key={item.id} id={optionId(index)} selected={index === active} className={`mx-palette-row${index === active ? ' is-selected' : ''}`} onMouseMove={() => { setSelected(index) }} onClick={() => { run(item) }}>
      <span className="mx-palette-mark" aria-hidden="true">{item.status ? <StatusIcon status={item.status} /> : <Icon name={item.icon ?? MARKS[item.kind]} size={15} />}</span>
      <span className="mx-palette-label">{item.label}</span>
      {item.detail && <span className={`mx-palette-detail${item.kind === 'Output' ? ' is-output' : ''}`}>{item.detail}</span>}
      <span className="mx-spacer" />
      {item.badge && <span className="mx-palette-badge">{item.badge}</span>}
      {item.shortcut && <span className="mx-palette-keys" aria-label={item.shortcut}>{shortcutKeys(item.shortcut).map((key, index) => <kbd key={`${key}-${String(index)}`} className="mx-keycap">{key}</kbd>)}</span>}
    </ResultsOption>
  )
  const onKeyDown = (event: React.KeyboardEvent) => {
    if (event.key === 'Escape') {
      event.stopPropagation()
    } else if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault()
      if (shown.length > 0) setSelected((active + (event.key === 'ArrowDown' ? 1 : -1) + shown.length) % shown.length)
    } else if (event.key === 'Enter') {
      event.preventDefault()
      run(shown[active])
    }
  }
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled container={windowRoot()} overlayClassName="mx-palette-scrim" aria-label="Command palette" aria-describedby={undefined} className="mx-palette" onKeyDown={onKeyDown} onOpenAutoFocus={(event) => { event.preventDefault() }}>
        <DialogTitle className="sr-only">Command palette</DialogTitle>
        <div className="mx-palette-input">
          <svg width="15" height="15" viewBox="0 0 24 24" fill="none" stroke="currentColor" strokeWidth="1.8" strokeLinecap="round" aria-hidden="true"><circle cx="11" cy="11" r="7" /><path d="m20 20-3.5-3.5" /></svg>
          <input
            autoFocus
            role="combobox"
            aria-expanded="true"
            aria-controls="mx-palette-list"
            {...(shown.length > 0 ? { 'aria-activedescendant': optionId(active) } : {})}
            aria-label="Search the palette"
            placeholder="Search sessions, projects and actions…"
            value={query}
            spellCheck={false}
            onChange={(event) => { setQuery(event.target.value); setSelected(0) }}
          />
          <kbd className="mx-keycap">Esc</kbd>
        </div>
        <ResultsList ref={list} id="mx-palette-list" aria-label="Results" className="mx-palette-list">
          {groups.map((group, at) => {
            const first = groups.slice(0, at).reduce((count, before) => count + before.items.length, 0)
            return (
              <div key={group.id} role="group" aria-labelledby={`mx-palette-${group.id}`} className="mx-palette-group">
                <div id={`mx-palette-${group.id}`} role="presentation" className="mx-palette-section">{group.name}</div>
                {group.items.map((item, index) => row(item, first + index))}
              </div>
            )
          })}
          {shown.length === 0 && <div className="mx-palette-empty">{`No matches for "${query}"`}</div>}
        </ResultsList>
        <div className="mx-palette-foot"><span><kbd className="mx-keycap">↑</kbd><kbd className="mx-keycap">↓</kbd>move</span><span><kbd className="mx-keycap">Enter</kbd>run</span><span><kbd className="mx-keycap">Esc</kbd>close</span></div>
      </DialogContent>
    </Dialog>
  )
}
