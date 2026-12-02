import { highlights } from '@/lib/highlight'
import type { CommandEvent } from './chatEvents'
import { readFile } from './commandIntent'

/**
 * How a command's output is drawn: as the code of the one file it printed, as a diff, or (null) by tone as it always was
 * (`commandOutput.ts`). Only what is recognised for certain is coloured as code.
 */
export type OutputView = { readonly kind: 'code'; readonly path: string } | { readonly kind: 'diff'; readonly lines: readonly DiffOutputLine[] }

/** One line of a printed diff: its part, and the file whose syntax colours the code after its sign. */
export type DiffOutputLine = {
  readonly text: string
  readonly part: 'head' | 'hunk' | 'add' | 'remove' | 'context'
  /** The file the line belongs to; null in a head, or before the first file of the diff. */
  readonly path: string | null
}

/** Only the first lines of a long output are coloured, and the rest is plain text: a span for every word of thousands of
 * lines takes a moment to draw (docs/PERFORMANCE.md, *Coloured command output*). */
export const COLOURED_LINES = 300
/** A hunk head (`@@ -3,7 +3,8 @@`) and a new file's name (`+++ b/src/a.ts`): together, the output is a unified diff. */
const HUNK = /^@@ -\d+(?:,\d+)? \+\d+(?:,\d+)? @@/
const NEW_FILE = /^\+\+\+ (?:b\/)?([^\t]+?)\s*(?:\t.*)?$/
const GIT_FILE = /^diff --git a\/.+ b\/(.+)$/
/** What a line inside a hunk starts with: a change, an unchanged line, or git's "\ No newline at end of file". */
const IN_HUNK = /^[ +\-\\]/

/** `lines` as a diff's lines, or null when they hold no hunk under a file's name. */
function diffLines(lines: readonly string[]): DiffOutputLine[] | null {
  if (!lines.some((line) => HUNK.test(line)) || !lines.some((line) => NEW_FILE.test(line))) return null
  let path: string | null = null
  let inHunk = false
  return lines.map((text, index): DiffOutputLine => {
    // The next file's head: `diff --git`, or the `---`/`+++` pair of a plain `diff -u`.
    const nextFile = text.startsWith('diff ') || (text.startsWith('--- ') && (lines[index + 1] ?? '').startsWith('+++ '))
    if (nextFile || (text !== '' && !IN_HUNK.test(text))) inHunk = false
    if (HUNK.test(text)) {
      inHunk = true
      return { text, part: 'hunk', path: null }
    }
    if (!inHunk) {
      const named = GIT_FILE.exec(text) ?? NEW_FILE.exec(text)
      if (named?.[1] !== undefined && named[1] !== '/dev/null') path = named[1]
      return { text, part: 'head', path: null }
    }
    if (text.startsWith('+')) return { text, part: 'add', path }
    if (text.startsWith('-')) return { text, part: 'remove', path }
    return { text, part: 'context', path }
  })
}

/** How `event`'s `text` (its output, trailing newlines cut) is drawn; null for by tone. */
export function outputView(event: Pick<CommandEvent, 'command' | 'exitCode'>, text: string): OutputView | null {
  // A failed command printed why, not the file.
  if (event.exitCode !== null && event.exitCode !== 0) return null
  const lines = text.split('\n')
  const file = readFile(event.command)
  if (file !== null) return highlights(file) ? { kind: 'code', path: file } : null
  const diff = diffLines(lines)
  return diff === null ? null : { kind: 'diff', lines: diff }
}
