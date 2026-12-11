import { useEffect } from 'react'
import { LOCAL_MACHINE } from '@/api/machines'
import { readMarkdownFile, watchOpenedDocuments } from '@/api/markdownFile'
import { revealInExplorer } from '@/api/reveal'
import { Dialog, DialogContent, DialogTitle } from '@/components/ui/dialog'
import { toast } from '@/lib/toast'
import { DocumentView } from './DocumentView'
import { closeOutsideDocument, showOutsideDocument, useOutsideDocument } from './outsideDocument'
import type { DocumentIO } from './useDocument'
import './outsideDocument.css'

/** Reads only: with no version to name, the viewer offers no Edit mode. */
const hostDocumentIO: DocumentIO = {
  read: async (_term, _machine, path) => ({ text: (await readMarkdownFile(path)).text, version: null }),
  save: () => Promise.reject(new Error('A file outside a project is read-only here')),
}

type Props = {
  wrap: { on: boolean; toggle: () => void }
  onCopyPath: (path: string) => void
}

/**
 * A Markdown file that belongs to no session's project (a link to `~/.claude`, `/tmp`, or "Open with Maiker"), in the
 * file viewer over the window. It needs no session, so a file opens with nothing running.
 */
export function OutsideDocumentViewer({ wrap, onCopyPath }: Props) {
  const shown = useOutsideDocument()
  useEffect(() => watchOpenedDocuments(showOutsideDocument), [])
  if (shown === null) return null
  const { path, line, key } = shown
  return (
    <Dialog open onOpenChange={(open) => { if (!open) closeOutsideDocument() }}>
      <DialogContent unstyled className="mx-outside-doc" aria-describedby={undefined}>
        <DialogTitle className="sr-only">{path}</DialogTitle>
        <DocumentView
          key={path}
          // No session reads this file: the host does.
          term={0}
          machine={LOCAL_MACHINE}
          path={path}
          root="outside"
          ask={{ mode: line === undefined ? 'preview' : 'file', ...(line === undefined ? {} : { line }), key }}
          io={hostDocumentIO}
          onOpenPath={(next) => { showOutsideDocument(next) }}
          onClose={closeOutsideDocument}
          wrap={wrap}
          onCopyPath={() => { onCopyPath(path) }}
          onReveal={() => { revealInExplorer(path).catch((error: unknown) => { toast.failed('Could not show the file', error) }) }}
        />
      </DialogContent>
    </Dialog>
  )
}
