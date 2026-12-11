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
import { type DraftOwner, dropDraft, editDraft, onDraftSaved, saveDraft, useDraft } from './draftGuard'
import { isMarkdownPath, resolveDocumentLink } from './documentPaths'
import { toEditable } from './lineEndings'
import { modeKey, rememberedMode, rememberMode } from './modeMemory'
import { CannotShow } from './CannotShow'
import { daemonDocumentIO, type DocumentIO, useDocument } from './useDocument'
import './documents.css'

const MODE_LABEL: Record<FileMode, string> = { preview: 'Preview', changes: 'Changes', file: 'File', edit: 'Edit' }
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
  /** Closes this viewer (a pane). The caller asks first when a draft would be lost: `guardDrafts` knows of it. */
  onClose?: (() => void) | undefined
  /** Where this viewer lives, so closing that pane or session asks about its draft. */
  owner?: DraftOwner | undefined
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
 * One file of a checkout, in the modes it offers: Preview (markdown), Changes (its diff), File (its text, numbered and
 * coloured) and Edit (a plain text box, for markdown). While there are unsaved edits, Preview and File show them. The
 * text of the file is untrusted: it is only ever drawn as text or by the markdown reader, which makes elements and
 * never HTML. Saving goes through the daemon with the version that was read.
 */
export function DocumentView({ term, machine, machineName = null, path, root, project, change = null, changeLine, comments, ask, onOpenPath, onClose, expand, wrap, onReveal, onCopyPath, owner, io = daemonDocumentIO }: Props) {
  const key = modeKey(root, path)
  // A pane's id outlasts its viewer, and unlike the checkout's name it does not change when a shell changes folder.
  const draftId = owner?.paneId == null ? key : modeKey(owner.paneId, path)
  const draft = useDraft(draftId)
  // A viewer drawn again over unsaved edits comes back to the editor.
  const [chosen, setChosen] = useState<FileMode | null>(() => (draft !== undefined ? 'edit' : ask?.mode ?? rememberedMode(key)))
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
  // An empty version is a text that was changed to be shown safely, none a service that cannot check one.
  const savable = live.phase === 'ready' && gone === null && live.version !== null && live.version !== ''
  const modes = modesOffered({ markdown, changed, readable, editable: markdown && (savable || draft !== undefined) })
  const mode = shownMode(chosen, modes)
  const bodyMode = useAfterSwitch(mode)
  const text = draft?.text ?? doc.text
  const hasText = draft !== undefined || doc.phase === 'ready'
  const readOnlyBecause = !markdown || savable || live.phase !== 'ready' || gone !== null ? null : live.version === null ? 'older' : 'unsafe'
  const step = draft?.step.kind
  // The file moved on under the draft. A save would be refused, so say it before one is tried.
  const behind = draft !== undefined && step !== 'changed' && live.phase === 'ready' && live.version !== draft.base.version

  const adopt = live.adopt
  useEffect(() => onDraftSaved(draftId, adopt), [draftId, adopt])
  const edit = (next: string) => {
    editDraft({ id: draftId, path, owner: owner ?? { paneId: null, sessionId: null }, target: { term, machine, io }, disk: { text: live.text, version: live.version } }, next)
  }
  const save = (overwrite = false) => { void saveDraft(draftId, overwrite) }
  const reload = () => { dropDraft(draftId); live.reload() }
  const saveKey = (event: React.KeyboardEvent) => {
    if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.key.toLowerCase() !== 's') return
    // Also with nothing to save, so the webview never offers to save the page.
    event.preventDefault()
    if (draft !== undefined) save()
  }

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
    <section ref={shell} className="mx-docview" aria-label={`File ${path}`} onKeyDown={saveKey}>
      <header className="mx-docview-bar">
        <h3 className="mx-pane-title mx-docview-crumbs" title={project === undefined ? path : `${project}/${path}`}>
          {foldersOf(path).map((folder, index) => <span key={`${folder}-${String(index)}`} className="mx-docview-crumb">{folder}<span className="mx-pane-slash" aria-hidden="true">/</span></span>)}
          <span className="mx-pane-name">{name}</span>
        </h3>
        {draft !== undefined && <span className="mx-docview-dirty" role="img" aria-label="Unsaved changes" title="Unsaved changes" />}
        {mode === 'changes' && change?.binary === false && wide && (
          <Segmented aria-label="How to draw the changes" value={layout} onValueChange={(value) => { if (isDiffLayout(value)) { setLayout(value); rememberLayout(value) } }}>
            <SegmentedItem value="unified">Unified</SegmentedItem>
            <SegmentedItem value="split">Split</SegmentedItem>
          </Segmented>
        )}
        {/* Preview has nothing to wrap, but the button keeps its room so nothing beside it moves. */}
        {wrap !== undefined && mode !== null && (doc.phase !== 'error' || mode === 'changes') && <IconButton style={mode === 'preview' || mode === 'edit' ? { visibility: 'hidden' } : undefined} label="Wrap long lines" tip={wrap.on ? 'Stop wrapping long lines' : 'Wrap long lines'} aria-pressed={wrap.on} onClick={wrap.toggle}><Icon name="wrapLines" /></IconButton>}
        {mode !== null && modes.length > 1 && (
          <Segmented aria-label="How to show this file" value={mode} onValueChange={(value) => { if (isFileMode(value)) pick(value) }}>
            {modes.map((one) => <SegmentedItem key={one} value={one}>{MODE_LABEL[one]}</SegmentedItem>)}
          </Segmented>
        )}
        {(mode === 'edit' || draft !== undefined) && <button type="button" className="mx-text-button is-primary" title="Save (Ctrl+S, ⌘S on a Mac)" disabled={draft === undefined || step === 'saving'} onClick={() => { save() }}>{step === 'saving' ? 'Saving…' : 'Save'}</button>}
        {expand !== undefined && <IconButton label={expand.on ? `Narrow ${name}` : `Widen ${name}`} tip={expand.on ? 'Exit full screen' : 'Full screen'} aria-pressed={expand.on} onClick={expand.toggle}><Icon name="maximize" /></IconButton>}
        {onClose !== undefined && <IconButton label={`Close ${name}`} tip="Close file (Esc)" onClick={onClose}><Icon name="close" /></IconButton>}
      </header>

      {mode === null && (
        <p className="mx-docview-note" role="status">
          {change?.deleted === true ? 'This file was deleted, and its old text cannot be shown.' : `Only Markdown documents open from ${machineLabel(machineName) ?? 'another machine'}; its other files stay there.`}
        </p>
      )}
      {mode !== 'changes' && readOnlyBecause !== null && (
        <p className="mx-docview-note" role="status">
          {readOnlyBecause === 'older'
            ? `${machine === LOCAL_MACHINE ? 'This computer’s' : 'This machine’s'} service is older: restart it to edit.`
            : 'This file has characters that cannot be shown safely, so it is read only here.'}
        </p>
      )}
      {draft?.step.kind === 'changed' && (
        <p className="mx-docview-note is-error" role="alert">
          This file changed on disk since you opened it. Nothing was saved.{' '}
          <button type="button" className="mx-text-button" onClick={reload}>Reload</button>{' '}
          <button type="button" className="mx-text-button" onClick={() => { save(true) }}>Overwrite</button>
        </p>
      )}
      {draft?.step.kind === 'failed' && (
        <p className="mx-docview-note is-error" role="alert">{draft.step.message} <button type="button" className="mx-text-button" onClick={() => { save() }}>Retry</button></p>
      )}
      {behind && (
        <p className="mx-docview-note" role="status">
          This file changed on disk while you were editing.{' '}
          <button type="button" className="mx-text-button" onClick={reload}>Reload</button>
        </p>
      )}
      {mode !== 'changes' && draft === undefined && doc.phase === 'loading' && (
        <div aria-busy="true" className="mx-docview-wait"><p className="sr-only">Reading the file</p>{Array.from({ length: BARS }, (_, i) => <span key={i} aria-hidden="true" />)}</div>
      )}
      <div className="mx-docview-body">
        {bodyMode !== 'changes' && draft === undefined && doc.phase === 'error' && <CannotShow error={doc.error ?? ''} onRetry={doc.reload} onReveal={onReveal} onCopyPath={onCopyPath} />}
        {bodyMode === 'changes' && change !== null && (change.binary
          ? <p className="mx-docview-note" role="status">Binary file; no diff to show.</p>
          : <PatchView key={path} patch={change.patch} path={path} comments={comments} split={wide && layout === 'split'} />)}
        {hasText && bodyMode === 'preview' && drawn(text)}
        {hasText && bodyMode === 'file' && <CodeView path={path} text={text} target={ask?.line} />}
        {hasText && bodyMode === 'edit' && <textarea className="mx-docview-editor" aria-label={`Edit ${path}`} spellCheck={false} value={draft?.text ?? toEditable(doc.text)} onChange={(event) => { edit(event.target.value) }} />}
      </div>

      <footer className="mx-docview-foot">
        <span className="mx-docview-where" title={path}>{mode === 'changes' && changeLine !== undefined ? changeLine : path}</span>
        {(mode === 'edit' || draft !== undefined) && <span role="status">{draft === undefined ? 'No unsaved changes' : 'Unsaved changes'}</span>}
        {mode === 'changes' && comments !== undefined && change?.binary === false && <span>{commentHint(comments.sent.length)}</span>}
      </footer>
    </section>
  )
}
