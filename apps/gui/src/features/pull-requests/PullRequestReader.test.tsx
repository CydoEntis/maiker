import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { PullRequestAnswer, PullRequestDetail } from '@/api/pullRequests'
import { withoutHtmlComments } from './model'
import { DIFF_LINES_FIRST } from './PullFiles'
import { PullRequestReader } from './PullRequestReader'

function detail(more: Partial<PullRequestDetail> = {}): PullRequestDetail {
  return {
    number: 12, url: 'https://github.com/o/r/pull/12', title: 'Fix the cart total', author: 'ana', state: 'open', draft: false, base: 'main', head: 'fix/cart',
    body: 'Why it **broke**.', bodyCut: false, review: 'none', conflicting: false,
    checks: [{ name: 'lint', state: 'passed' }, { name: 'test', state: 'failed' }],
    remarks: [{ author: 'bo', kind: 'changes-requested', body: 'Please add a test.', bodyCut: false, at: '2026-01-02T03:04:05Z' }],
    remarksLeftOut: 0,
    files: [{ path: 'src/cart.ts', additions: 1, deletions: 1, patch: 'diff --git a/src/cart.ts b/src/cart.ts\n@@ -1 +1 @@\n-const total = 0\n+const total = sum()', shown: 'shown' }],
    filesTotal: 1, additions: 1, deletions: 1, diffProblem: null, createdAt: '2026-01-01T00:00:00Z',
    ...more,
  }
}

function show(answer: PullRequestAnswer | null) {
  const actions = { onOpenOnGitHub: vi.fn(), onRefresh: vi.fn(), onSignIn: vi.fn(), onClose: vi.fn() }
  const view = render(<PullRequestReader number={12} answer={answer} loading={false} where="this computer" expand={{ on: false, toggle: vi.fn() }} {...actions} />)
  return { ...actions, view }
}
const read = (more: Partial<PullRequestDetail> = {}): PullRequestAnswer => ({ state: 'read', pull: detail(more) })

describe('a pull request, read in the app', () => {
  it('shows its title, state, author, branches, description, checks and comments', () => {
    show(read())

    expect(screen.getByRole('heading', { name: /Fix the cart total #12/ })).toBeInTheDocument()
    for (const text of ['Open', 'ana', 'fix/cart', 'main', 'broke']) expect(screen.getAllByText(text, { exact: false }).length).toBeGreaterThan(0)
    const checks = within(screen.getByRole('region', { name: 'Checks' })).getAllByRole('listitem')
    expect(checks.map((check) => check.textContent)).toEqual(['test', 'lint'])
    const talk = screen.getByRole('region', { name: 'Comments and reviews' })
    expect(talk).toHaveTextContent('bo requested changes')
    expect(talk).toHaveTextContent('Please add a test.')
  })

  it('draws a file’s diff only once the file is opened', async () => {
    show(read())
    expect(screen.queryByLabelText('Diff')).toBeNull()

    await userEvent.click(screen.getByRole('button', { name: /src\/cart\.ts/ }))

    expect(screen.getByLabelText('Diff')).toHaveTextContent('const total = sum()')
  })

  it('draws a very long diff in part until the rest is asked for', async () => {
    const lines = Array.from({ length: DIFF_LINES_FIRST + 50 }, (_, index) => `+line ${String(index)}`)
    show(read({ files: [{ path: 'big.txt', additions: lines.length, deletions: 0, patch: [`@@ -0,0 +1,${String(lines.length)} @@`, ...lines].join('\n'), shown: 'shown' }] }))

    await userEvent.click(screen.getByRole('button', { name: /big\.txt/ }))
    expect(screen.getByLabelText('Diff')).not.toHaveTextContent(`line ${String(DIFF_LINES_FIRST + 49)}`)
    await userEvent.click(screen.getByRole('button', { name: /show all/i }))

    expect(screen.getByLabelText('Diff')).toHaveTextContent(`line ${String(DIFF_LINES_FIRST + 49)}`)
  })

  it('says why a file has no diff, and how many files are not listed', async () => {
    show(read({ files: [{ path: 'logo.png', additions: 0, deletions: 0, patch: '', shown: 'too-large' }], filesTotal: 3 }))

    await userEvent.click(screen.getByRole('button', { name: /logo\.png/ }))

    expect(screen.getByText(/too large to show here/)).toBeInTheDocument()
    expect(screen.getByText('2 more files are on GitHub.')).toBeInTheDocument()
  })

  it('draws markup from GitHub as text, never as elements or a link that runs', () => {
    const { view } = show(read({ title: '<img src=x onerror=alert(1)>', body: '<script>alert(2)</script> [go](javascript:alert(3)) ![x](https://evil.example/x.png)' }))

    expect(view.container.querySelector('script, img, a')).toBeNull()
    expect(screen.getByRole('heading', { name: /<img src=x/ })).toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'go' })).toBeNull()
  })

  it('keeps the way to GitHub, and closes', async () => {
    const actions = show(read())

    await userEvent.click(screen.getByRole('button', { name: 'Open on GitHub' }))
    await userEvent.click(screen.getByRole('button', { name: 'Close pull request' }))

    expect(actions.onOpenOnGitHub).toHaveBeenCalledOnce()
    expect(actions.onClose).toHaveBeenCalledOnce()
  })

  it('holds the place while it reads', () => {
    show(null)

    expect(screen.getByRole('status', { name: 'Reading the pull request' })).toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Open on GitHub' })).toBeInTheDocument()
  })

  it('offers the sign-in when nobody is signed in, and says why a read failed', async () => {
    const signedOut = show({ state: 'not-signed-in' })
    await userEvent.click(screen.getByRole('button', { name: /sign in/i }))
    expect(signedOut.onSignIn).toHaveBeenCalledOnce()
    signedOut.view.unmount()

    const failed = show({ state: 'failed', why: 'error connecting to api.github.com' })
    expect(screen.getByRole('status')).toHaveTextContent('GitHub could not be reached')
    await userEvent.click(screen.getByRole('button', { name: /check again/i }))
    expect(failed.onRefresh).toHaveBeenCalledOnce()
  })
})

describe('a description written from a template', () => {
  it('loses its hidden comments and keeps everything else', () => {
    expect(withoutHtmlComments('<!-- say why -->\nBecause.<!-- two\nlines -->')).toBe('Because.')
    expect(withoutHtmlComments('open <!-- never closed')).toBe('open <!-- never closed')
  })
})
