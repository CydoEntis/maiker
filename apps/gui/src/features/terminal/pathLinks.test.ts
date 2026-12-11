import { describe, expect, it } from 'vitest'
import { findPathLinks, hyperlinkTarget } from './pathLinks'

describe('links to Markdown files, the ways an agent writes them', () => {
  const paths = (line: string) => findPathLinks(line).map((link) => link.path)

  it.each([
    ['wrote /tmp/plan.md', '/tmp/plan.md'],
    ['wrote ~/.claude/plans/plan.md.', '~/.claude/plans/plan.md'],
    ['see [the plan](docs/plan.md)', 'docs/plan.md'],
    ['see [the plan](file:///home/me/plan.md)', '/home/me/plan.md'],
    ['see file:///home/me/My%20Notes/plan.md, then', '/home/me/My Notes/plan.md'],
    ['see file:///C:/Users/me/plan.md', 'C:/Users/me/plan.md'],
    ['see [the plan](My Notes/plan.md)', 'My Notes/plan.md'],
    ['see [the plan](<~/My Notes/plan.md>)', '~/My Notes/plan.md'],
    ['Write(/home/me/My Notes/plan.md)', '/home/me/My Notes/plan.md'],
    ['saved to "~/My Notes/plan.md" now', '~/My Notes/plan.md'],
    ["saved to 'C:\\My Notes\\plan.md'", 'C:\\My Notes\\plan.md'],
    ['saved to `./My Notes/plan.md`', './My Notes/plan.md'],
    ['  ⎿  /home/me/My Notes/plan.md', '/home/me/My Notes/plan.md'],
  ])('%s', (line, path) => {
    expect(paths(line)).toEqual([path])
  })

  it('underlines the whole name and keeps its line number', () => {
    const line = 'at "/tmp/a b.md:12" and file:///tmp/c.md#L7'
    const links = findPathLinks(line)
    expect(links.map((link) => [link.path, link.line, line.slice(link.start, link.end)])).toEqual([
      ['/tmp/a b.md', 12, '/tmp/a b.md:12'],
      ['/tmp/c.md', 7, 'file:///tmp/c.md#L7'],
    ])
  })

  it('does not read prose or a command as one long file name', () => {
    expect(paths('(see docs/notes.md for this)')).toEqual(['docs/notes.md'])
    expect(paths('ran `/bin/cat /tmp/a.md`')).toEqual(['/tmp/a.md'])
    expect(paths("it's in the user's notes.md")).toEqual(['notes.md'])
  })

  it("leaves another computer's file address alone", () => {
    expect(paths('file://build-box/etc/notes.md')).toEqual([])
  })

  it('reads where a hyperlink leads, and opens no other kind of address', () => {
    expect(hyperlinkTarget('https://example.com')).toEqual({ url: 'https://example.com' })
    expect(hyperlinkTarget('file://localhost/tmp/a%20b.md')).toEqual({ path: '/tmp/a b.md' })
    expect(hyperlinkTarget('docs/a.md:3')).toEqual({ path: 'docs/a.md', line: 3 })
    for (const uri of ['javascript:alert(1)', 'vscode://file/tmp/a.md', 'file://elsewhere/a.md', 'file:///%zz.md']) {
      expect(hyperlinkTarget(uri), uri).toBeNull()
    }
  })
})

describe('findPathLinks', () => {
  it('finds a relative path with its line number', () => {
    expect(findPathLinks('error at src/main.rs:42:7 here')).toEqual([{ start: 9, end: 25, path: 'src/main.rs', line: 42 }])
  })

  it('finds a path with no line and drops trailing punctuation', () => {
    expect(findPathLinks('edited ./a/b.ts.')).toEqual([{ start: 7, end: 15, path: './a/b.ts' }])
  })

  it('finds a Windows path', () => {
    expect(findPathLinks('see C:\\dev\\notes.md')[0]?.path).toBe('C:\\dev\\notes.md')
  })

  it('leaves versions, numbers, bare words and URLs alone', () => {
    expect(findPathLinks('v1.2.3 took 3.5s, see https://example.com/page.html and e.g. this')).toEqual([])
  })

  it('leaves a dotfile with no extension alone', () => {
    expect(findPathLinks('.gitignore')).toEqual([])
  })
})

describe('web addresses in terminal output', () => {
  it('finds an address with its scheme and a bare site name, without the punctuation that ends the sentence', async () => {
    const { findWebLinks } = await import('./pathLinks')
    const line = '1. Sign in to app.hubspot.com with the account, or see https://example.com/a?b=1&c=2.'
    const links = findWebLinks(line)
    expect(links.map((link) => link.url)).toEqual(['https://app.hubspot.com', 'https://example.com/a?b=1&c=2'])
    expect(links.map((link) => line.slice(link.start, link.end))).toEqual(['app.hubspot.com', 'https://example.com/a?b=1&c=2'])
    expect(findWebLinks('docs.rs/tokio/latest.').map((link) => link.url)).toEqual([])
    expect(findWebLinks('see github.com/CydoEntis/maiker, then go').map((link) => link.url)).toEqual(['https://github.com/CydoEntis/maiker'])
  })

  it('leaves file names, emails and versions alone', async () => {
    const { findWebLinks } = await import('./pathLinks')
    for (const line of ['src/main.rs:42', 'notes.md and a.b.ts', 'mail me@example.com now', 'v1.2.3 released', './app.config.ts']) {
      expect(findWebLinks(line), line).toEqual([])
    }
  })

  it('no longer offers a site name as a file to open', () => {
    expect(findPathLinks('Sign in to app.hubspot.com today').map((link) => link.path)).toEqual([])
    expect(findPathLinks('edit src/app.com.ts and notes.md').map((link) => link.path)).toEqual(['src/app.com.ts', 'notes.md'])
  })
})
