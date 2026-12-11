export type PatchLineKind = 'meta' | 'hunk' | 'add' | 'remove' | 'context'

/**
 * One line of a unified diff. `line` is its number in the new file, or in the old file for a removed
 * line; null for a line of the diff itself. `oldLine` and `newLine` are its place on each side, null
 * on the side it is not on.
 */
export type PatchLine = { kind: PatchLineKind; text: string; line: number | null; oldLine: number | null; newLine: number | null }

const HUNK_HEADER = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/
const NO_NEWLINE_NOTE = '\\'

/**
 * A file's unified diff as numbered lines. A hunk header says how many old and new lines follow, so a
 * removed line that happens to start with `-- ` is still read as code, not as a file header.
 */
export function patchLines(patch: string): PatchLine[] {
  let oldLine = 0
  let newLine = 0
  let oldLeft = 0
  let newLeft = 0
  return patch.split(/\r?\n/).map((text): PatchLine => {
    const header = HUNK_HEADER.exec(text)
    if (header) {
      oldLine = Number(header[1])
      oldLeft = Number(header[2] ?? 1)
      newLine = Number(header[3])
      newLeft = Number(header[4] ?? 1)
      return { kind: 'hunk', text, line: null, oldLine: null, newLine: null }
    }
    const inHunk = oldLeft > 0 || newLeft > 0
    if (!inHunk || text.startsWith(NO_NEWLINE_NOTE)) return { kind: text === '' ? 'context' : 'meta', text, line: null, oldLine: null, newLine: null }
    if (text.startsWith('+')) {
      newLeft -= 1
      newLine += 1
      return { kind: 'add', text, line: newLine - 1, oldLine: null, newLine: newLine - 1 }
    }
    if (text.startsWith('-')) {
      oldLeft -= 1
      oldLine += 1
      return { kind: 'remove', text, line: oldLine - 1, oldLine: oldLine - 1, newLine: null }
    }
    oldLeft -= 1
    newLeft -= 1
    oldLine += 1
    newLine += 1
    return { kind: 'context', text, line: newLine - 1, oldLine: oldLine - 1, newLine: newLine - 1 }
  })
}

/** One line and its place in the diff. */
type Placed = { index: number; line: PatchLine }

/** A deleted file's last text, from its diff: every line the diff takes out, in order, without the leading `-`. */
export function deletedText(patch: string): string {
  return patchLines(patch).filter((line) => line.kind === 'remove').map((line) => line.text.slice(1)).join('\n')
}

/** A row of the side-by-side view: the old line and the new one, a gap between two hunks, or git's own note across both. */
export type SplitRow =
  | { kind: 'lines'; left: Placed | null; right: Placed | null }
  | { kind: 'gap'; index: number }
  | { kind: 'note'; index: number; line: PatchLine }

/**
 * A diff's lines as rows of two columns, from the one after its first hunk header. Each removed line of a run stands
 * beside the added line in the same place of the run that replaced it; the longer run's rest stands alone.
 */
export function splitRows(lines: readonly PatchLine[]): SplitRow[] {
  const rows: SplitRow[] = []
  let removed: Placed[] = []
  let added: Placed[] = []
  const endRun = () => {
    for (let at = 0; at < Math.max(removed.length, added.length); at += 1) {
      rows.push({ kind: 'lines', left: removed[at] ?? null, right: added[at] ?? null })
    }
    removed = []
    added = []
  }
  const first = lines.findIndex((line) => line.kind === 'hunk')
  lines.forEach((line, index) => {
    if (index <= first) return
    if (line.kind === 'remove') {
      // A removal after an addition starts another run: the two it follows are already a pair.
      if (added.length > 0) endRun()
      removed.push({ index, line })
      return
    }
    if (line.kind === 'add') {
      added.push({ index, line })
      return
    }
    endRun()
    if (line.kind === 'hunk') rows.push({ kind: 'gap', index })
    else if (line.kind === 'context' && line.line !== null) rows.push({ kind: 'lines', left: { index, line }, right: { index, line } })
    else if (line.text !== '') rows.push({ kind: 'note', index, line })
  })
  endRun()
  return rows
}

/** What the agent is sent for a comment on a line: where it is, the line itself, then the comment. */
export function commentMessage(path: string, line: PatchLine, comment: string): string {
  const where = line.line === null ? path : `${path}, line ${String(line.line)}${line.kind === 'remove' ? ' (removed)' : ''}`
  return `About ${where}:\n> ${line.text.slice(1)}\n\n${comment.trim()}`
}

/** What the pane says about commenting: how to, or how many were sent. */
export function commentHint(count: number): string {
  if (count === 0) return 'Click a line to comment'
  return count === 1 ? '1 comment' : `${String(count)} comments`
}
