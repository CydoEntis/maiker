import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import type { PullRequest, PullRequestsAnswer } from '@/api/pullRequests'
import { PullRequestList } from './PullRequestList'

function pull(number: number, more: Partial<PullRequest> = {}): PullRequest {
  return { number, url: `https://github.com/o/r/pull/${String(number)}`, title: `Change ${String(number)}`, author: 'someone', branch: 'work', draft: false, checks: 'none', review: 'none', conflicting: false, mine: false, reviewRequested: false, needsYou: false, updatedAt: '', ...more }
}

function show(answer: PullRequestsAnswer | null) {
  const actions = { onOpen: vi.fn(), onRefresh: vi.fn(), onSignIn: vi.fn() }
  render(<PullRequestList answer={answer} loading={false} where="this computer" {...actions} />)
  return actions
}
const listed = (items: PullRequest[]): PullRequestsAnswer => ({ state: 'listed', login: 'me', more: false, items })

describe('the pull request list', () => {
  it('shows each title, number, author and check status, the ones that need you first', () => {
    show(listed([pull(142, { checks: 'passed', author: 'ana' }), pull(139, { needsYou: true, reviewRequested: true, checks: 'failed' })]))

    const rows = within(screen.getByRole('list', { name: 'Pull requests' })).getAllByRole('button')
    expect(rows[0]).toHaveTextContent('Change 139')
    expect(rows[0]).toHaveTextContent('#139')
    expect(rows[0]).toHaveTextContent('Checks failed')
    expect(rows[0]).toHaveTextContent('Needs you')
    expect(rows[1]).toHaveTextContent('ana')
    expect(rows[1]).toHaveTextContent('Checks passed')
    expect(rows[1]).not.toHaveTextContent('Needs you')
  })

  it('draws markup in a title as the text it is', () => {
    show(listed([pull(1, { title: '<img src=x onerror=alert(1)>' })]))

    expect(screen.getByText('<img src=x onerror=alert(1)>')).toBeInTheDocument()
    expect(screen.queryByRole('img')).toBeNull()
  })

  it('opens a pull request when its row is pressed, and reads again on Refresh', async () => {
    const actions = show(listed([pull(7)]))

    await userEvent.click(screen.getByRole('button', { name: /#7/ }))
    await userEvent.click(screen.getByRole('button', { name: 'Refresh pull requests' }))

    expect(actions.onOpen).toHaveBeenCalledWith('https://github.com/o/r/pull/7')
    expect(actions.onRefresh).toHaveBeenCalledOnce()
  })

  it('offers the sign-in when nobody is signed in', async () => {
    const actions = show({ state: 'not-signed-in' })

    await userEvent.click(screen.getByRole('button', { name: /sign in/i }))

    expect(actions.onSignIn).toHaveBeenCalledOnce()
  })

  it('gives the reason for a failure and asks again', async () => {
    const actions = show({ state: 'failed', why: 'error connecting to api.github.com' })

    expect(screen.getByRole('status')).toHaveTextContent('error connecting to api.github.com')
    await userEvent.click(screen.getByRole('button', { name: /check again/i }))

    expect(actions.onRefresh).toHaveBeenCalledOnce()
  })

  it('says to restart a service that is too old to list them', () => {
    show({ state: 'failed', why: 'This was removed from Maiker' })

    expect(screen.getByRole('status')).toHaveTextContent('needs a restart')
  })
})
