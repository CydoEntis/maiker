import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { LOCAL_MACHINE } from '@/api/machines'
import { IconButton } from '@/components/ui/icon-button'
import { Segmented, SegmentedItem } from '@/components/ui/radio-group'
import { machineLabel } from '@/data/machineNicknames'
import { Markdown } from '@/features/markdown/components/Markdown'
import { CodeView } from '@/features/inspect/CodeView'
import { commentHint, deletedText } from '@/features/inspect/patchLines'
import { PatchView, type PatchComments } from '@/features/inspect/PatchView'
import { Icon } from '@/features/workspace/components/glyphs'
import { documentTargetOf, routeDocumentLinks } from './documentLinks'
import { isDiffLayout, rememberLayout, rememberedLayout } from './diffLayout'
import { BESIDE_MIN_PX, type FileAsk, type FileMode, isFileMode, modesOffered, shownMode } from './documentEdit'
import { isMarkdownPath, resolveDocumentLink } from './documentPaths'
import { modeKey, rememberedMode, rememberMode } from './modeMemory'
import { CannotShow } from './CannotShow'
import { daemonDocumentIO, type DocumentIO, useDocument } from './useDocument'
import './documents.css'

const MODE_LABEL: Record<FileMode, string> = { preview: 'Preview', changes: 'Changes', file: 'File' }
const BARS = 10

const TARGET_ATTRIBUTE = 'data-document-target'

/** What a click on a link button names: the target noted on it once its title was rewritten. */
function linkTargetOf(element: HTMLElement): string | null {
  return element.closest(`button[${TARGET_ATTRIBUTE}]`)?.getAttribute(TARGET_ATTRIBUTE) ?? null
}

function nameOf(path: string): string {
  return path.slice(path.lastIndexOf('/') + 1)
}

/** The folders a file is in, as the header's crumbs before its name: `src / engine`. */
function foldersOf(path: string): string[] {
  return path.split('/').slice(0, -1).filter((part) => part !== '')
}

/** What a file's diff says: the patch, and whether there is a file left to read beside it. */
export type FileChange = { patch: string; binary: boolean; deleted: boolean }

type Props = {
  term: number
  machine: number
  /** The machine's name when the file is on another machine, for the words about what stays there. */
  machineName?: string | null
  /** The project path of the file, with `/`. */
  path: string
  /** Names the checkout, for remembering how this file is read. */
  root: string
  /** The project's name, before the file's in the header. */
  project?: string | undefined
  /** The file's diff, when it has one. */
  change?: FileChange | null
  /** The foot's line while the diff shows: the branch and how much changed. */
  changeLine?: string | undefined
  /** Lets a line of the diff be commented on, for an agent's session. */
  comments?: PatchComments | undefined
  /** How to open: the mode asked for (the diff, from Changes) and a line to show. */
  ask?: FileAsk | undefined
  /** Another document of the project was asked for by a link inside this one. */
  onOpenPath: (path: string) => void
  /** Closes this viewer (a pane). */
  onClose?: (() => void) | undefined
  /** Widens the viewer over the terminals and back. */
  expand?: { on: boolean; toggle: () => void } | undefined
  /** Whether long lines wrap (a setting of the whole app), and the way to switch it. */
  wrap?: { on: boolean; toggle: () => void } | undefined
  /** Shows the file in this computer's file manager, offered when it cannot be shown here. */
  onReveal?: (() => void) | undefined
  /** Copies the file's whole path, offered likewise. */
  onCopyPath?: (() => void) | undefined
  io?: DocumentIO
}

/** How long the mode switch takes to slide (`--t-base`). */
const SWITCH_SLIDE_MS = 180

/**
 * The mode the body draws: the picked one, once the switch has slid to it. Drawing a long file takes long enough to
 * freeze the window, which swallowed the slide whole when both happened at once.
 */
function useAfterSwitch(mode: FileMode | null): FileMode | null {
  const [drawnMode, setDrawnMode] = useState(mode)
  // The first mode has nothing to slide from, so it is drawn at once.
  if (drawnMode === null && mode !== null) setDrawnMode(mode)
  useEffect(() => {
    if (drawnMode === mode) return undefined
    const timer = window.setTimeout(() => { setDrawnMode(mode) }, SWITCH_SLIDE_MS)
    return () => { window.clearTimeout(timer) }
  }, [mode, drawnMode])
  return drawnMode
}

/**
 * One file of a checkout, read only, in the modes it offers: Preview (markdown), Changes (its diff) and File (its
 * text, numbered and coloured). The text of the file is untrusted: it is only ever drawn as text or by the markdown
 * reader, which makes elements and never HTML.
 */
export function DocumentView({ term, machine, machineName = null, path, root, project, change = null, changeLine, comments, ask, onOpenPath, onClose, expand, wrap, onReveal, onCopyPath, io = daemonDocumentIO }: Props) {
  const key = modeKey(root, path)
  const [chosen, setChosen] = useState<FileMode | null>(() => ask?.mode ?? rememberedMode(key))
  const [seenAsk, setSeenAsk] = useState(ask?.key)
  const [wide, setWide] = useState(false)
  const [layout, setLayout] = useState(rememberedLayout)
  const shell = useRef<HTMLElement>(null)

  const markdown = isMarkdownPath(path)
  // Another machine hands over its markdown documents only (ADR 0014), and a deleted file has no text left to read.
  const onDisk = (machine === LOCAL_MACHINE || markdown) && change?.deleted !== true
  const live = useDocument({ term, machine, path, enabled: onDisk, io })
  // A deleted file still reads as itself: its last committed text is every line its diff takes out.
  const gone = change?.deleted === true && !change.binary ? deletedText(change.patch) : null
  const doc = gone === null ? live : { ...live, phase: 'ready' as const, text: gone }
  const readable = onDisk || gone !== null
  // A change that is gone (committed, or discarded from the file's menu) may have left other text on disk than the
  // one shown: read it again.
  const changed = change !== null
  const wasChanged = useRef(changed)
  const reread = doc.reload
  useEffect(() => {
    if (wasChanged.current && !changed) reread()
    wasChanged.current = changed
  }, [changed, reread])
  // The same file asked for again (picked in Changes while it shows as text): adjusted while rendering, not in an effect.
  if (ask !== undefined && ask.key !== seenAsk) {
    setSeenAsk(ask.key)
    if (ask.mode != null) setChosen(ask.mode)
  }
  const modes = modesOffered({ markdown, changed, readable })
  const mode = shownMode(chosen, modes)
  const bodyMode = useAfterSwitch(mode)

  // Whether the drawn page fits beside the text, and old beside new: measured, not guessed from the window.
  useEffect(() => {
    const node = shell.current
    if (node === null || typeof ResizeObserver === 'undefined') return undefined
    const watch = new ResizeObserver(([entry]) => {
      if (entry !== undefined) setWide(entry.contentRect.width >= BESIDE_MIN_PX)
    })
    watch.observe(node)
    return () => { watch.disconnect() }
  }, [])

  // The link buttons of a document that names a neighbour carry its address in their title; show where they lead.
  useLayoutEffect(() => {
    for (const button of Array.from(shell.current?.querySelectorAll<HTMLElement>('button[title]') ?? [])) {
      const target = documentTargetOf((button.getAttribute('title') ?? '').split(' ')[0] ?? '')
      if (target === null) continue
      button.setAttribute(TARGET_ATTRIBUTE, target)
      button.setAttribute('title', `${target} (opens here)`)
    }
  })

  const pick = (next: FileMode) => { setChosen(next); rememberMode(key, next) }

  const clickInside = (event: React.MouseEvent) => {
    const target = event.target instanceof HTMLElement ? linkTargetOf(event.target) : null
    if (target === null) return
    // The reader's own handler would try to open an address in the browser; this one is ours.
    event.preventDefault()
    event.stopPropagation()
    const next = resolveDocumentLink(path, target)
    if (next !== null) onOpenPath(next)
  }

  const drawn = (text: string) => (
    <div className="mx-docview-drawn" onClickCapture={clickInside}>
      <Markdown text={routeDocumentLinks(text)} className="mx-docview-page" />
    </div>
  )
  const name = nameOf(path)

  return (
    <section ref={shell} className="mx-docview" aria-label={`File ${path}`}>
      <header className="mx-docview-bar">
        <h3 className="mx-pane-title mx-docview-crumbs" title={project === undefined ? path : `${project}/${path}`}>
          {foldersOf(path).map((folder, index) => <span key={`${folder}-${String(index)}`} className="mx-docview-crumb">{folder}<span className="mx-pane-slash" aria-hidden="true">/</span></span>)}
          <span className="mx-pane-name">{name}</span>
        </h3>
        {mode === 'changes' && change?.binary === false && wide && (
          <Segmented aria-label="How to draw the changes" value={layout} onValueChange={(value) => { if (isDiffLayout(value)) { setLayout(value); rememberLayout(value) } }}>
            <SegmentedItem value="unified">Unified</SegmentedItem>
            <SegmentedItem value="split">Split</SegmentedItem>
          </Segmented>
        )}
        {/* Preview has nothing to wrap, but the button keeps its room so nothing beside it moves. */}
        {wrap !== undefined && mode !== null && (doc.phase !== 'error' || mode === 'changes') && <IconButton style={mode === 'preview' ? { visibility: 'hidden' } : undefined} label="Wrap long lines" tip={wrap.on ? 'Stop wrapping long lines' : 'Wrap long lines'} aria-pressed={wrap.on} onClick={wrap.toggle}><Icon name="wrapLines" /></IconButton>}
        {mode !== null && modes.length > 1 && (
          <Segmented aria-label="How to show this file" value={mode} onValueChange={(value) => { if (isFileMode(value)) pick(value) }}>
            {modes.map((one) => <SegmentedItem key={one} value={one}>{MODE_LABEL[one]}</SegmentedItem>)}
          </Segmented>
        )}
        {expand !== undefined && <IconButton label={expand.on ? `Narrow ${name}` : `Widen ${name}`} tip={expand.on ? 'Exit full screen' : 'Full screen'} aria-pressed={expand.on} onClick={expand.toggle}><Icon name="maximize" /></IconButton>}
        {onClose !== undefined && <IconButton label={`Close ${name}`} tip="Close file (Esc)" onClick={onClose}><Icon name="close" /></IconButton>}
      </header>

      {mode === null && (
        <p className="mx-docview-note" role="status">
          {change?.deleted === true ? 'This file was deleted, and its old text cannot be shown.' : `Only Markdown documents open from ${machineLabel(machineName) ?? 'another machine'}; its other files stay there.`}
        </p>
      )}
      {mode !== 'changes' && doc.phase === 'loading' && (
        <div aria-busy="true" className="mx-docview-wait"><p className="sr-only">Reading the file</p>{Array.from({ length: BARS }, (_, i) => <span key={i} aria-hidden="true" />)}</div>
      )}
      <div className="mx-docview-body">
        {bodyMode !== 'changes' && doc.phase === 'error' && <CannotShow error={doc.error ?? ''} onRetry={doc.reload} onReveal={onReveal} onCopyPath={onCopyPath} />}
        {bodyMode === 'changes' && change !== null && (change.binary
          ? <p className="mx-docview-note" role="status">Binary file; no diff to show.</p>
          : <PatchView key={path} patch={change.patch} path={path} comments={comments} split={wide && layout === 'split'} />)}
        {doc.phase === 'ready' && bodyMode === 'preview' && drawn(doc.text)}
        {doc.phase === 'ready' && bodyMode === 'file' && <CodeView path={path} text={doc.text} target={ask?.line} />}
      </div>

      <footer className="mx-docview-foot">
        <span className="mx-docview-where" title={path}>{mode === 'changes' && changeLine !== undefined ? changeLine : path}</span>
        {mode === 'changes' && comments !== undefined && change?.binary === false && <span>{commentHint(comments.sent.length)}</span>}
      </footer>
    </section>
  )
}
