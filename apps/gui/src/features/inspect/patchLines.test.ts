import { describe, expect, it } from 'vitest'
import { commentMessage, deletedText, patchLines, splitRows } from './patchLines'

const PATCH = [
  'diff --git a/src/a.ts b/src/a.ts',
  '--- a/src/a.ts',
  '+++ b/src/a.ts',
  '@@ -10,3 +10,4 @@ function a() {',
  ' const one = 1',
  '--- an old comment',
  '+const two = 2',
  '+const three = 3',
  ' return one',
  '\\ No newline at end of file',
].join('\n')

describe('a diff’s lines', () => {
  it('numbers added and kept lines by the new file and removed lines by the old one', () => {
    const lines = patchLines(PATCH)
    expect(lines.map((line) => [line.kind, line.line])).toEqual([
      ['meta', null], ['meta', null], ['meta', null], ['hunk', null],
      ['context', 10], ['remove', 11], ['add', 11], ['add', 12], ['context', 13], ['meta', null],
    ])
  })

  it('reads a removed line that looks like a file header as code', () => {
    expect(patchLines(PATCH)[5]).toEqual({ kind: 'remove', text: '--- an old comment', line: 11, oldLine: 11, newLine: null })
  })

  it('starts numbering again at each hunk', () => {
    const lines = patchLines('@@ -1 +1 @@\n-a\n+b\n@@ -40,2 +40,2 @@\n x\n-y\n+z')
    expect(lines.filter((line) => line.line !== null).map((line) => line.line)).toEqual([1, 1, 40, 41, 41])
  })
})

describe('a comment on a line', () => {
  it('tells the agent the file, the line and what it says, then the comment', () => {
    const added = patchLines(PATCH)[6]
    if (!added) throw new Error('no line')
    expect(commentMessage('src/a.ts', added, '  use a constant  ')).toBe('About src/a.ts, line 11:\n> const two = 2\n\nuse a constant')
  })

  it('says when the line was removed', () => {
    const removed = patchLines(PATCH)[5]
    if (!removed) throw new Error('no line')
    expect(commentMessage('src/a.ts', removed, 'keep this')).toContain('line 11 (removed)')
  })
})

describe('a diff side by side', () => {
  const rows = (...body: string[]) => {
    const old = body.filter((line) => !line.startsWith('+')).length
    const now = body.filter((line) => !line.startsWith('-')).length
    return splitRows(patchLines(['@@ -1,' + String(old) + ' +1,' + String(now) + ' @@', ...body].join('\n')))
      .map((row) => (row.kind === 'lines' ? [row.left?.line.text ?? null, row.right?.line.text ?? null] : row.kind))
  }

  it('puts each removed line beside the line that replaced it, and the rest alone', () => {
    expect(rows(' a', '-b', '-c', '+B', ' d')).toEqual([[' a', ' a'], ['-b', '+B'], ['-c', null], [' d', ' d']])
    expect(rows('-b', '+B', '+C')).toEqual([['-b', '+B'], [null, '+C']])
  })

  it('does not pair a removed line with an addition above it', () => {
    expect(rows('+A', '-b', ' c')).toEqual([[null, '+A'], ['-b', null], [' c', ' c']])
  })

  it('marks the gap between two hunks and leaves git’s header lines out', () => {
    const two = [PATCH.split('\n').slice(0, 3).join('\n'), '@@ -1 +1 @@', '-a', '+b', '@@ -9 +9 @@', ' z'].join('\n')
    expect(splitRows(patchLines(two)).map((row) => row.kind)).toEqual(['lines', 'gap', 'lines'])
  })
})

describe('a deleted file’s text', () => {
  it('is every line its diff takes out, without the minus, even a line that itself starts with dashes', () => {
    expect(deletedText('diff --git a/a b/a\ndeleted file mode 100644\n--- a/a\n+++ /dev/null\n@@ -1,3 +0,0 @@\n-one\n--- two\n-\n')).toBe('one\n-- two\n')
  })
})
