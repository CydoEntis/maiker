import { describe, expect, it } from 'vitest'
import { outputView } from './outputView'

const ok = (command: string) => ({ command, exitCode: 0 })
const GIT_DIFF = [
  'diff --git a/src/total.ts b/src/total.ts',
  'index 1234567..89abcde 100644',
  '--- a/src/total.ts',
  '+++ b/src/total.ts',
  '@@ -1,3 +1,3 @@',
  ' export function total() {',
  '-  return 0',
  '+  return 1',
  '',
  'diff --git a/README.md b/README.md',
  '--- a/README.md',
  '+++ b/README.md',
  '@@ -1 +1 @@',
  '-old',
  '+new',
].join('\n')

describe('how a command output is drawn', () => {
  it('colours a file a reader printed by its own type', () => {
    expect(outputView(ok('cat src/total.ts'), 'const a = 1')).toEqual({ kind: 'code', path: 'src/total.ts' })
    expect(outputView(ok("sed -n '1,40p' crates/core/lib.rs"), 'fn main() {}')).toEqual({ kind: 'code', path: 'crates/core/lib.rs' })
    expect(outputView(ok('cd app && head -n 20 index.tsx'), 'x')).toEqual({ kind: 'code', path: 'index.tsx' })
  })

  it('reads every line of a diff under the file it belongs to', () => {
    const view = outputView(ok('git diff'), GIT_DIFF)
    if (view?.kind !== 'diff') throw new Error('not read as a diff')
    expect(view.lines.map((line) => line.part)).toEqual([
      'head', 'head', 'head', 'head', 'hunk', 'context', 'remove', 'add', 'context',
      'head', 'head', 'head', 'hunk', 'remove', 'add',
    ])
    expect(view.lines[7]).toEqual({ text: '+  return 1', part: 'add', path: 'src/total.ts' })
    expect(view.lines[14]?.path).toBe('README.md')
  })

  it('reads a plain diff -u, whose names carry a date', () => {
    const view = outputView(ok('diff -u a.py b.py'), '--- a.py\t2026-01-01\n+++ b.py\t2026-01-02\n@@ -1 +1 @@\n-x = 1\n+x = 2')
    if (view?.kind !== 'diff') throw new Error('not read as a diff')
    expect(view.lines.at(-1)).toEqual({ text: '+x = 2', part: 'add', path: 'b.py' })
  })

  it('leaves what it does not recognise for certain as it was', () => {
    expect(outputView(ok('pnpm test'), '✓ adds items')).toBeNull()
    expect(outputView(ok('cat notes.unknownkind'), 'text')).toBeNull()
    expect(outputView(ok('cat a.ts b.ts'), 'two files')).toBeNull()
    expect(outputView(ok('cat a.ts | head'), 'piped')).toBeNull()
    expect(outputView({ command: 'cat src/total.ts', exitCode: 1 }, 'cat: src/total.ts: No such file')).toBeNull()
    expect(outputView(ok('echo'), '+++ not a diff without a hunk')).toBeNull()
  })
})
