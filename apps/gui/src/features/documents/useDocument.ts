import { useCallback, useEffect, useRef, useState } from 'react'
import { messageOf } from '@/features/inspect/useRepoQuery'
import { LOCAL_MACHINE } from '@/api/machines'
import { OLDER_SERVICE_WORDS, repoFile, repoFileStamped, saveProjectFile, type SaveResult } from '@/features/inspect/api'

/** A file's text on disk, and the version a save names. A null version is a service that cannot save with a version check, an empty one a text that was changed to be shown safely: neither is edited. */
export type DiskText = { text: string; version: string | null }

/** How a document is read and saved. The real one asks the daemon; a test or the gallery gives its own. */
export type DocumentIO = {
  read: (term: number, machine: number, path: string) => Promise<DiskText>
  save: (term: number, machine: number, path: string, contents: string, version: string | null) => Promise<SaveResult>
}

export const daemonDocumentIO: DocumentIO = {
  async read(term, machine, path) {
    try {
      return await repoFileStamped(term, path, machine)
    } catch (error) {
      // An older service on this computer cannot answer the stamped read. Another machine's is never older than this
      // app: the window turns it away when it connects.
      if (machine !== LOCAL_MACHINE || !messageOf(error).includes(OLDER_SERVICE_WORDS)) throw error
      return { text: await repoFile(term, path), version: null }
    }
  },
  save: saveProjectFile,
}

export type DocumentState = {
  /** `off` while the file is not to be read at all: it was deleted, or its machine keeps it. */
  phase: 'off' | 'loading' | 'ready' | 'error'
  text: string
  version: string | null
  error: string | null
  reload: () => void
  /** Takes what a save just wrote as what is on disk, without reading it again. */
  adopt: (disk: DiskText) => void
}

/**
 * One file of a pane's checkout: read once, and read again when the window gets the focus (the app watches no files, so
 * that is when an agent's edit is noticed). An unsaved edit is not kept here but in `draftGuard.ts`.
 */
export function useDocument({ term, machine, path, enabled = true, io = daemonDocumentIO }: { term: number; machine: number; path: string; /** False for a file that cannot be read whole from here: nothing is asked. */ enabled?: boolean; io?: DocumentIO }): DocumentState {
  const [round, setRound] = useState(0)
  // What was read for the file this hook is on now. A result for another file or an earlier read is not shown: the key tells.
  const readKey = `${String(machine)}\u0000${String(term)}\u0000${path}\u0000${String(round)}`
  const [read, setRead] = useState<{ key: string; disk: DiskText | null; error: string | null }>({ key: '', disk: null, error: null })
  const fresh = read.key === readKey
  const disk = fresh ? read.disk : null
  const error = fresh ? read.error : null
  const diskRef = useRef<DiskText | null>(null)

  useEffect(() => {
    let current = true
    diskRef.current = null
    if (!enabled) return undefined
    io.read(term, machine, path).then(
      (next) => { if (current) { diskRef.current = next; setRead({ key: readKey, disk: next, error: null }) } },
      (reason: unknown) => { if (current) setRead({ key: readKey, disk: null, error: messageOf(reason) }) },
    )
    return () => { current = false }
  }, [io, term, machine, path, readKey, enabled])

  useEffect(() => {
    let current = true
    const recheck = () => {
      if (diskRef.current === null) return
      io.read(term, machine, path).then((next) => {
        const before = diskRef.current
        if (!current || before === null || (next.text === before.text && next.version === before.version)) return
        diskRef.current = next
        setRead((state) => ({ ...state, disk: next }))
      }, () => undefined)
    }
    window.addEventListener('focus', recheck)
    return () => { current = false; window.removeEventListener('focus', recheck) }
  }, [io, term, machine, path])

  return {
    phase: !enabled ? 'off' : error !== null ? 'error' : disk === null ? 'loading' : 'ready',
    text: disk?.text ?? '',
    version: disk?.version ?? null,
    error,
    reload: useCallback(() => { setRound((n) => n + 1) }, []),
    adopt: useCallback((next: DiskText) => {
      if (diskRef.current === null) return
      diskRef.current = next
      setRead((state) => ({ ...state, disk: next }))
    }, []),
  }
}
