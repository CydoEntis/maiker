import { describe, expect, it } from 'vitest'
import { folderOf, groupByFolder, selectionOf } from './changeGroups'

const file = (path: string, additions = 0, deletions = 0) => ({ path, additions, deletions })

describe('grouping changed files by folder', () => {
  it('names a file’s folder, and the project’s top as empty', () => {
    expect(folderOf('src/ui/app.ts')).toBe('src/ui')
    expect(folderOf('README.md')).toBe('')
  })

  it('puts the project’s top first, then the folders by name, keeping each folder’s files in the diff’s order', () => {
    const groups = groupByFolder([file('src/b.ts'), file('docs/a.md'), file('README.md'), file('src/a.ts'), file('Cargo.toml')])
    expect(groups.map((group) => [group.folder, group.files.map((entry) => entry.path)])).toEqual([
      ['', ['README.md', 'Cargo.toml']],
      ['docs', ['docs/a.md']],
      ['src', ['src/b.ts', 'src/a.ts']],
    ])
  })

  it('makes no group for no files', () => {
    expect(groupByFolder([])).toEqual([])
  })
})

describe('the summary of a commit’s selection', () => {
  const files = [file('a.ts', 3, 1), file('b.ts', 10, 0), file('c.ts', 0, 4)]
  const totals = { additions: 20, deletions: 9 }

  it('counts the whole diff while every file is ticked, files the list leaves out included', () => {
    expect(selectionOf(files, new Set(), totals)).toEqual({ label: '3 changed', additions: 20, deletions: 9 })
  })

  it('counts only the ticked files once one is left out', () => {
    expect(selectionOf(files, new Set(['b.ts']), totals)).toEqual({ label: '2 of 3 selected', additions: 3, deletions: 5 })
  })

  it('says none are selected with every file unticked', () => {
    expect(selectionOf(files, new Set(['a.ts', 'b.ts', 'c.ts']), totals)).toEqual({ label: '0 of 3 selected', additions: 0, deletions: 0 })
  })
})
