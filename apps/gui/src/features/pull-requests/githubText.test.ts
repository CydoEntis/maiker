import { describe, expect, it } from 'vitest'
import { githubParts } from './githubText'

describe('what GitHub text is drawn as', () => {
  it('keeps a details block as a fold with its summary, and no tags', () => {
    expect(githubParts('<!-- bot -->\n<details>\n<summary><a href="https://x.dev/1">ABC-1 Title</a></summary>\n<p>\n\n## What\n\n</p>\n</details>')).toEqual([
      { kind: 'fold', summary: 'ABC-1 Title', open: false, parts: [{ kind: 'text', text: '## What' }] },
    ])
  })

  it('turns links into Markdown links', () => {
    expect(githubParts('see <a href="https://x.dev">this</a><br>now')).toEqual([{ kind: 'text', text: 'see [this](https://x.dev)\nnow' }])
  })

  it('leaves code, and angle brackets that are no tag, as written', () => {
    const text = 'Vec<String> and `<p>` here\n\n```html\n<details>kept</details>\n```'
    expect(githubParts(text)).toEqual([{ kind: 'text', text }])
  })
})
