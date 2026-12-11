import { useCallback, useEffect, useRef, useState } from 'react'
import { messageOf } from '@/features/inspect/useRepoQuery'
import { LOCAL_MACHINE } from '@/api/machines'
import { OLDER_SERVICE_WORDS, repoFile, repoFileStamped } from '@/features/inspect/api'

/** How a document is read. The real one asks the daemon; a test or the gallery gives its own. */
export type DocumentIO = {
  read: (term: number, machine: number, path: string) => Promise<string>
}

export const daemonDocumentIO: DocumentIO = {
  async read(term, machine, path) {
    try {
      return (await repoFileStamped(term, path, machine)).text
    } catch (error) {
      // An older service on this computer cannot answer the stamped read. Another machine's is never older than this
      // app: the window turns it away when it connects.
      if (machine !== LOCAL_MACHINE || !messageOf(error).includes(OLDER_SERVICE_WORDS)) throw error
      return repoFile(term, path)
    }
  },
}

export type DocumentState = {
  /** `off` while the file is not to be read at all: it was deleted, or its machine keeps it. */
  phase: 'off' | 'loading' | 'ready' | 'error'
  text: string
  error: string | null
  reload: () => void
}

/**
 * One file of a pane's checkout: read once, and read again when the window gets the focus (the app watches no files, so
 * that is when an agent's edit is noticed).
 */
export function useDocument({ term, machine, path, enabled = true, io = daemonDocumentIO }: { term: number; machine: number; path: string; /** False for a file that cannot be read whole from here: nothing is asked. */ enabled?: boolean; io?: DocumentIO }): DocumentState {
  const [round, setRound] = useState(0)
  // What was read for the file this hook is on now. A result for another file or an earlier read is not shown: the key tells.
  const readKey = `${String(machine)}\u0000${String(term)}\u0000${path}\u0000${String(round)}`
  const [read, setRead] = useState<{ key: string; text: string | null; error: string | null }>({ key: '', text: null, error: null })
  const fresh = read.key === readKey
  const text = fresh ? read.text : null
  const error = fresh ? read.error : null
  const textRef = useRef<string | null>(null)

  useEffect(() => {
    let current = true
    textRef.current = null
    if (!enabled) return undefined
    io.read(term, machine, path).then(
      (next) => { if (current) { textRef.current = next; setRead({ key: readKey, text: next, error: null }) } },
      (reason: unknown) => { if (current) setRead({ key: readKey, text: null, error: messageOf(reason) }) },
    )
    return () => { current = false }
  }, [io, term, machine, path, readKey, enabled])

  useEffect(() => {
    let current = true
    const recheck = () => {
      if (textRef.current === null) return
      io.read(term, machine, path).then((next) => {
        if (!current || textRef.current === null || next === textRef.current) return
        textRef.current = next
        setRead((before) => ({ ...before, text: next }))
      }, () => undefined)
    }
    window.addEventListener('focus', recheck)
    return () => { current = false; window.removeEventListener('focus', recheck) }
  }, [io, term, machine, path])

  return {
    phase: !enabled ? 'off' : error !== null ? 'error' : text === null ? 'loading' : 'ready',
    text: text ?? '',
    error,
    reload: useCallback(() => { setRound((n) => n + 1) }, []),
  }
}
