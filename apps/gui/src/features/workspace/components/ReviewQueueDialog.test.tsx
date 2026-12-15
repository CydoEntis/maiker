import { fireEvent, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { toSessionView, type SessionView } from '../model/session'
import type { ReviewItem } from '../model/reviewQueue'
import { ReviewQueueDialog } from './ReviewQueueDialog'

function done(id: string, title: string): SessionView {
  return toSessionView(
    { id, generation: 0, kind: 'terminal', title, project: '', folder: '/code/app', cwd: '/code/app', repo: 'app', branch: `agent/${id}`, provider: 'Claude', status: 'done', updated: null, model: '', permission: '', context: null, nativePane: 1, hasDiff: false, agent: 'claude', summary: '', details: { asking: '', interrupted: null, timeline: [], usage: { context: null, cost: null, tokens: null } } },
    '/home/me',
  )
}

const item = (id: string, mergeable: boolean): ReviewItem => ({ id, turn: { startedAtMs: 1, endedAtMs: 2 }, files: 3, at: 1, mergeable })

describe('the review queue window', () => {
  it('reads, approves, merges and sends feedback from the keyboard, on the row it is on', () => {
    const actions = { onRead: vi.fn(), onApprove: vi.fn(), onMerge: vi.fn(), onFeedback: vi.fn(), onClose: vi.fn() }
    render(<ReviewQueueDialog items={[item('a', false), item('b', true)]} sessions={new Map([['a', done('a', 'First')], ['b', done('b', 'Second')]])} {...actions} />)
    const queue = screen.getByLabelText('Review queue')
    expect(screen.getByText('Review · 2 finished')).toBeInTheDocument()

    fireEvent.keyDown(queue, { key: 'a' })
    expect(actions.onApprove).toHaveBeenCalledWith('a')
    fireEvent.keyDown(queue, { key: 'M' })
    expect(actions.onMerge).not.toHaveBeenCalled()
    fireEvent.keyDown(queue, { key: 'ArrowDown' })
    fireEvent.keyDown(queue, { key: 'M' })
    expect(actions.onMerge).toHaveBeenCalledWith('b')

    fireEvent.keyDown(queue, { key: 'f' })
    const box = screen.getByLabelText(/should change/)
    fireEvent.change(box, { target: { value: 'use the existing helper' } })
    fireEvent.keyDown(box, { key: 'Enter' })
    expect(actions.onFeedback).toHaveBeenCalledWith('b', 'use the existing helper')

    fireEvent.keyDown(queue, { key: 'Enter' })
    expect(actions.onRead).toHaveBeenCalledWith('b', { startedAtMs: 1, endedAtMs: 2 })
    expect(actions.onClose).toHaveBeenCalled()
  })

  it('says when there is nothing to review', () => {
    render(<ReviewQueueDialog items={[]} sessions={new Map()} onRead={vi.fn()} onApprove={vi.fn()} onMerge={vi.fn()} onFeedback={vi.fn()} onClose={vi.fn()} />)
    expect(screen.getByRole('status')).toHaveTextContent('Nothing to review')
  })
})
