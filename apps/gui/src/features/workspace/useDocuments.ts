import { type Dispatch, type SetStateAction, useCallback } from 'react'
import { toast } from '@/lib/toast'
import { useLatest } from '@/lib/useLatest'
import type { FileAsk } from '@/features/documents/documentEdit'
import { guardDrafts, inPane } from '@/features/documents/draftGuard'
import { repoLocate } from '@/features/inspect/api'
import { guardLocal } from '@/lib/localOnly'
import { type Layout, MAX_PANES, openDocumentBeside } from './model/layout'
import type { SessionView } from './model/session'
import { makeId } from './makeId'

/** The window's ways to open a file of a session's checkout in the file pane, the card beside the session's own pane. */
export function useDocuments({ layout, setLayout, showSessionById }: {
  layout: Layout
  setLayout: Dispatch<SetStateAction<Layout>>
  showSessionById: (sessionId: string) => void
}) {
  const layoutNow = useLatest(() => layout)
  /**
   * Shows `path` in the file pane next to the pane showing `sessionId`; said in words when the window is full. A file
   * pane that holds an unsaved draft asks before another file takes its place. The file is read by the daemon of the
   * session's own machine (ADR 0014). `ask` is how to open it: as its diff, at a line.
   */
  const openDocument = useCallback((sessionId: string, path: string, ask?: FileAsk) => {
    const open = () => {
      const next = openDocumentBeside(layoutNow(), sessionId, path, makeId, ask)
      if (next === null) {
        toast.info(`A window holds ${String(MAX_PANES)} panes at most. Close one to open this file.`)
        return
      }
      // A file is a sheet, never a pane among the terminals: nothing moves, so nothing glides. A glide would redraw the
      // whole window, and the side panel the file opens in would seem to close and open again.
      setLayout(next)
    }
    // Another file takes over the session's file pane, so its unsaved edits are asked about first.
    const replaced = layoutNow().arrangements.flatMap((tab) => tab.panes).find((pane) => pane.sessionId === sessionId && pane.doc !== undefined && pane.doc.path !== path)
    if (replaced === undefined) open()
    else guardDrafts(inPane(replaced.id), open)
  }, [layoutNow, setLayout])

  /** Cmd/Ctrl-click on a file name in a pane's output: find it in that pane's repository, then open it at its line. */
  const openPath = useCallback((session: SessionView, path: string, line?: number) => {
    // The name is looked up in this computer's checkouts; a pane of another machine has none here.
    const refusal = guardLocal(session, 'path-links')
    if (refusal !== null) {
      toast.info(refusal)
      return
    }
    void repoLocate(session.pane, path)
      .then((relative) => {
        showSessionById(session.id)
        openDocument(session.id, relative, { mode: 'file', ...(line === undefined ? {} : { line }), key: Date.now() })
      })
      .catch((error: unknown) => { toast.failed('Could not open that file', error) })
  }, [openDocument, showSessionById])

  return { openDocument, openPath }
}
