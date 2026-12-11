import { useSyncExternalStore } from 'react'
import { messageOf } from '@/features/inspect/useRepoQuery'
import { dominantEnding, toDisk, toEditable } from './lineEndings'
import type { DiskText, DocumentIO } from './useDocument'

/**
 * The one place that holds unsaved edits. They live here, not in the viewer, because a file's viewer is drawn anew
 * whenever it moves (the side panel pinned or put away, another session shown) and an edit must outlast that. Every way
 * a document can go away (its pane closing, its session ending, another file taking its pane, the window closing) asks
 * `guardDrafts` first, so nothing is thrown away without the person saying so.
 */

/** Where a draft lives: the pane that shows it, and the session whose checkout the file belongs to. */
export type DraftOwner = { readonly paneId: string | null; readonly sessionId: string | null }

/** Where a draft is saved to. */
export type DraftTarget = { readonly term: number; readonly machine: number; readonly io: DocumentIO }

export type SaveStep = { kind: 'idle' } | { kind: 'saving' } | { kind: 'changed' } | { kind: 'failed'; message: string }

export type Draft = {
  readonly id: string
  readonly path: string
  readonly owner: DraftOwner
  readonly target: DraftTarget
  /** The edited text, with `\n` endings as the editor has it. */
  readonly text: string
  /** The file as it was when the edit began, or as last saved: a save names its version. */
  readonly base: DiskText
  readonly step: SaveStep
}

const drafts = new Map<string, Draft>()
const saving = new Map<string, Promise<boolean>>()
const savedListeners = new Map<string, (disk: DiskText) => void>()

type Ask = { readonly drafts: readonly Draft[]; readonly resolve: (goOn: boolean) => void }
let pending: Ask | null = null

const listeners = new Set<() => void>()
const subscribe = (listener: () => void) => { listeners.add(listener); return () => { listeners.delete(listener) } }
function publish() {
  for (const listener of listeners) listener()
}

function put(draft: Draft) {
  drafts.set(draft.id, draft)
  publish()
}

export function useDraft(id: string): Draft | undefined {
  return useSyncExternalStore(subscribe, () => drafts.get(id))
}

/** The editor's text changed. Text that is back to what the file says is no draft any more. */
export function editDraft(of: { id: string; path: string; owner: DraftOwner; target: DraftTarget; disk: DiskText }, text: string): void {
  const before = drafts.get(of.id)
  const base = before?.base ?? of.disk
  if (text === toEditable(base.text) && !saving.has(of.id)) { dropDraft(of.id); return }
  // A refused save stays on screen until the person answers it; a failed one is old news after another edit.
  const step: SaveStep = before === undefined || before.step.kind === 'failed' ? { kind: 'idle' } : before.step
  put({ id: of.id, path: of.path, owner: of.owner, target: of.target, text, base, step })
}

export function dropDraft(id: string): void {
  if (drafts.delete(id)) publish()
}

/** Tells the viewer showing a file what a save just wrote to it. */
export function onDraftSaved(id: string, listener: (disk: DiskText) => void): () => void {
  savedListeners.set(id, listener)
  return () => { if (savedListeners.get(id) === listener) savedListeners.delete(id) }
}

/**
 * Writes a draft with the file's own line endings; false when it did not land (a conflict or an error the viewer
 * shows). `overwrite` skips the version check, and is only ever the person's answer to a conflict.
 */
export function saveDraft(id: string, overwrite = false): Promise<boolean> {
  const running = saving.get(id)
  if (running !== undefined) return running
  const draft = drafts.get(id)
  if (draft === undefined) return Promise.resolve(true)
  const run = write(draft, overwrite).finally(() => { saving.delete(id) })
  saving.set(id, run)
  return run
}

async function write(draft: Draft, overwrite: boolean): Promise<boolean> {
  const { id, path, target, text, base } = draft
  const contents = toDisk(text, dominantEnding(base.text))
  put({ ...draft, step: { kind: 'saving' } })
  const settle = (change: Partial<Draft>) => {
    const now = drafts.get(id)
    if (now !== undefined) put({ ...now, ...change })
  }
  try {
    const result = await target.io.save(target.term, target.machine, path, contents, overwrite ? null : base.version)
    if (result.kind === 'changed') { settle({ step: { kind: 'changed' } }); return false }
    const disk = { text: contents, version: result.version }
    savedListeners.get(id)?.(disk)
    // Typed on while it was being written: that part is still unsaved, on top of what was just saved.
    if (drafts.get(id)?.text === text) dropDraft(id)
    else settle({ base: disk, step: { kind: 'idle' } })
    return true
  } catch (reason) {
    settle({ step: { kind: 'failed', message: messageOf(reason) } })
    return false
  }
}

export function draftsMatching(matches: (owner: DraftOwner) => boolean): Draft[] {
  return [...drafts.values()].filter((draft) => matches(draft.owner))
}

export function hasDrafts(): boolean {
  return drafts.size > 0
}

export const inPane = (paneId: string) => (owner: DraftOwner) => owner.paneId === paneId
export const ofSessions = (ids: ReadonlySet<string>) => (owner: DraftOwner) => owner.sessionId !== null && ids.has(owner.sessionId)

function setPending(next: Ask | null) {
  pending = next
  publish()
}

/** What the dialog shows: the open question, if there is one. */
export function useDraftAsk(): { drafts: readonly Draft[]; answer: (goOn: boolean) => void } | null {
  const ask = useSyncExternalStore(subscribe, () => pending)
  return ask === null ? null : { drafts: ask.drafts, answer: (goOn) => { setPending(null); ask.resolve(goOn) } }
}

/** Asks about these drafts; true when the caller may go on (each was saved or discarded), false for "keep editing". */
export function askAboutDrafts(asked: readonly Draft[]): Promise<boolean> {
  if (asked.length === 0) return Promise.resolve(true)
  // One question at a time: a second one while the first is open is answered "keep editing".
  if (pending !== null) return Promise.resolve(false)
  return new Promise((resolve) => { setPending({ drafts: asked, resolve }) })
}

/** Saves each draft in turn; stops and says false at the first that did not land. */
export async function saveAll(asked: readonly Draft[]): Promise<boolean> {
  for (const draft of asked) {
    if (!(await saveDraft(draft.id))) return false
  }
  return true
}

export function discardAll(asked: readonly Draft[]): void {
  for (const draft of asked) dropDraft(draft.id)
}

/** Runs `go` now when no draft is in the way, else after the person's answer; never when they keep editing. */
export function guardDrafts(matches: (owner: DraftOwner) => boolean, go: () => void): void {
  const found = draftsMatching(matches)
  if (found.length === 0) { go(); return }
  void askAboutDrafts(found).then((goOn) => { if (goOn) go() })
}
