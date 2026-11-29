import { Fragment, useState } from 'react'
import { HighlightedLine } from '@/components/HighlightedLine'
import { errorMessage } from '@/lib/error-message'
import { commentMessage, patchLines, splitRows, type PatchLine } from './patchLines'

/** Lets a line of the diff be commented on: the comment goes to the agent as a message. */
export type PatchComments = {
  /** The file the diff is of, as the agent knows it. */
  path: string
  /** The agent's name, for the button. */
  agent: string
  onSend: (message: string) => Promise<void>
  /** The comments already sent on this file, kept by whoever shows the diff so they outlast a look at another file. */
  sent: readonly SentComment[]
  onSent: (comment: SentComment) => void
}

/** A comment that went to the agent: the diff line it is pinned under, and what it said. */
export type SentComment = { index: number; text: string }

function canComment(line: PatchLine): boolean {
  return line.line !== null
}

/**
 * A diff line: its number in the file as it is now (a removed line has none), then its text. The number, and the `+` or
 * `−` before the text, are drawn by the stylesheet so that copying the diff copies only the code.
 */
function Line({ line, path, number = line.newLine }: { line: PatchLine; path: string; number?: number | null }) {
  const code = line.kind === 'add' || line.kind === 'remove' || (line.kind === 'context' && line.line !== null)
  return (
    <>
      <i className="mx-src-no" data-no={number ?? ''} aria-hidden="true" />
      <span className="mx-src-text">{code ? <HighlightedLine line={line.text.slice(1)} path={path} /> : line.text}</span>
      {'\n'}
    </>
  )
}

/**
 * One file's unified diff, each line tinted by what it did, numbered, and coloured as the file's own
 * language. Git's own header lines are left out: the pane already names the file. With `comments`, a
 * click on a line opens a box to tell the agent about it. `split` draws the old and the new side by side.
 */
export function PatchView({ patch, path, comments, split = false }: { patch: string; /** The file the diff is of, which decides its syntax colours. */ path: string; comments?: PatchComments | undefined; split?: boolean }) {
  const [open, setOpen] = useState<number | null>(null)
  const [draft, setDraft] = useState('')
  const [sending, setSending] = useState(false)
  const [failure, setFailure] = useState<string | null>(null)
  const sent = comments?.sent ?? []
  const lines = patchLines(patch)
  const firstHunk = lines.findIndex((line) => line.kind === 'hunk')

  const openAt = (index: number) => {
    if (sending) return
    setOpen(index)
    setDraft('')
    setFailure(null)
  }
  const send = (index: number, line: PatchLine) => {
    if (!comments || draft.trim() === '') return
    const text = draft.trim()
    setSending(true)
    setFailure(null)
    comments.onSend(commentMessage(comments.path, line, text))
      .then(() => {
        comments.onSent({ index, text })
        setOpen(null)
      })
      .catch((error: unknown) => { setFailure(errorMessage(error, `Could not send the comment to ${comments.agent}`)) })
      .finally(() => { setSending(false) })
  }

  /** One line, a button where it can be commented on. */
  const drawn = (line: PatchLine, index: number, number: number | null) => {
    if (comments === undefined || !canComment(line)) return <span className={`mx-src-line is-${line.kind}`} data-line={line.line ?? ''}><Line line={line} path={path} number={number} /></span>
    return (
      <span
        className={`mx-src-line is-${line.kind} is-commentable`}
        data-line={line.line ?? ''}
        role="button"
        tabIndex={0}
        title="Click to comment"
        onClick={() => { openAt(index) }}
        onKeyDown={(event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); openAt(index) } }}
      ><Line line={line} path={path} number={number} /></span>
    )
  }
  /** What stands under a line: the comments sent on it, and the box for one being written. */
  const under = (line: PatchLine, index: number) => (
    <>
      {sent.filter((comment) => comment.index === index).map((comment, at) => (
        <span key={at} className="mx-patch-sent"><b>You → {comments?.agent}</b>{comment.text} <i>· sent to {comments?.agent}</i></span>
      ))}
      {comments !== undefined && open === index && (
        <span className="mx-patch-comment">
          <textarea
            className="mx-patch-comment-text"
            aria-label={`Comment on line ${String(line.line ?? '')}`}
            placeholder={`Tell ${comments.agent} about this line`}
            rows={2}
            autoFocus
            value={draft}
            disabled={sending}
            onChange={(event) => { setDraft(event.target.value) }}
            onKeyDown={(event) => {
              // Esc closes the box, not the whole panel.
              if (event.key === 'Escape') { event.stopPropagation(); setOpen(null) }
              if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) { event.preventDefault(); send(index, line) }
            }}
          />
          {failure !== null && <span className="mx-patch-comment-error" role="alert">{failure}</span>}
          <span className="mx-patch-comment-actions">
            <button type="button" className="mx-text-button" disabled={sending} onClick={() => { setOpen(null) }}>Cancel</button>
            <button type="button" className="mx-text-button is-primary" disabled={sending || draft.trim() === ''} onClick={() => { send(index, line) }}>{sending ? 'Sending…' : `Send to ${comments.agent}`}</button>
          </span>
        </span>
      )}
    </>
  )

  if (split) {
    return (
      <pre className="mx-src is-diff is-split" tabIndex={0} aria-label="Diff, old beside new">
        {splitRows(lines).map((row) => {
          if (row.kind === 'gap') return <span key={row.index} className="mx-src-gap" aria-hidden="true" />
          if (row.kind === 'note') return <span key={row.index} className="mx-src-note">{drawn(row.line, row.index, null)}</span>
          const { left, right } = row
          return (
            <Fragment key={left?.index ?? right?.index}>
              <span className="mx-src-half" data-empty={left === null ? '' : undefined}>{left !== null && drawn(left.line, left.index, left.line.oldLine)}</span>
              <span className="mx-src-half" data-empty={right === null ? '' : undefined}>{right !== null && drawn(right.line, right.index, right.line.newLine)}</span>
              <span className="mx-src-under">
                {left !== null && under(left.line, left.index)}
                {right !== null && right.index !== left?.index && under(right.line, right.index)}
              </span>
            </Fragment>
          )
        })}
      </pre>
    )
  }
  return (
    <pre className="mx-src is-diff" tabIndex={0} aria-label="Diff">
      {lines.map((line, index) => {
        // The first hunk's header only says where the file starts; a later one marks a gap in it.
        if (index <= firstHunk) return null
        if (line.kind === 'hunk') return <span key={index} className="mx-src-gap" aria-hidden="true" />
        return <Fragment key={index}>{drawn(line, index, line.newLine)}{under(line, index)}</Fragment>
      })}
    </pre>
  )
}
