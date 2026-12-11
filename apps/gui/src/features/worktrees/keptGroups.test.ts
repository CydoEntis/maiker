import { describe, expect, it } from 'vitest'
import { byRepository, linkedCount } from './keptGroups'

const at = (repo: string, path: string, main = false) => ({ path, branch: path.split('/').at(-1) ?? '', main, repo })

describe('a machine’s kept worktrees by repository', () => {
  it('starts a repository at each main checkout and keeps the order the machine gave', () => {
    const groups = byRepository([
      at('shop', '/code/shop', true), at('shop', '/w/shop/fix'), at('shop', '/w/shop/feat'),
      at('notes', '/code/notes', true), at('notes', '/w/notes/draft'),
    ])
    expect(groups.map((group) => [group.name, group.main, group.worktrees.length])).toEqual([['shop', '/code/shop', 3], ['notes', '/code/notes', 2]])
    expect(linkedCount(groups)).toBe(3)
  })

  it('gives worktrees listed with no main checkout a repository of their own', () => {
    const groups = byRepository([at('bare', '/w/bare/one'), at('bare', '/w/bare/two'), at('shop', '/w/shop/fix')])
    expect(groups.map((group) => [group.name, group.main, group.worktrees.length])).toEqual([['bare', null, 2], ['shop', null, 1]])
  })
})
