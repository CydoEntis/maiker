import { renderHook } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { LOCAL_HEAD } from '../model/machines'
import { toSessionView } from '../model/session'
import type { PriorityRow } from '../model/sidebarTree'
import { useStillOrder } from './useStillOrder'

const row = (pane: number): PriorityRow => ({
  session: toSessionView({ id: `t${String(pane)}`, generation: 0, kind: 'terminal', title: '', project: '', folder: '/home/me/a', cwd: '/home/me/a', repo: null, branch: '', provider: 'Claude', status: 'idle', updated: null, model: '', permission: '', context: null, nativePane: pane, hasDiff: false, agent: 'claude' }, '/home/me'),
  project: 'a',
  head: LOCAL_HEAD,
})
const idsOf = (rows: readonly PriorityRow[]) => rows.map((each) => each.session.id)

describe('the priority list while it holds still', () => {
  it('takes the true order at once while nothing is on it', () => {
    const { result, rerender } = renderHook(({ rows, still }) => useStillOrder(rows, still), { initialProps: { rows: [row(1), row(2)], still: false } })
    expect(idsOf(result.current)).toEqual(['t1', 't2'])
    rerender({ rows: [row(2), row(1)], still: false })
    expect(idsOf(result.current)).toEqual(['t2', 't1'])
  })

  it('keeps each row in its place under the pointer, puts a new one last, and drops one that went', () => {
    const { result, rerender } = renderHook(({ rows, still }) => useStillOrder(rows, still), { initialProps: { rows: [row(1), row(2), row(3)], still: false } })
    rerender({ rows: [row(1), row(2), row(3)], still: true })
    rerender({ rows: [row(3), row(2), row(4), row(1)], still: true })
    expect(idsOf(result.current)).toEqual(['t1', 't2', 't3', 't4'])
    rerender({ rows: [row(3), row(1)], still: true })
    expect(idsOf(result.current)).toEqual(['t1', 't3'])
  })

  it('moves to the true order the moment the pointer leaves', () => {
    const { result, rerender } = renderHook(({ rows, still }) => useStillOrder(rows, still), { initialProps: { rows: [row(1), row(2)], still: true } })
    rerender({ rows: [row(2), row(1)], still: true })
    expect(idsOf(result.current)).toEqual(['t1', 't2'])
    rerender({ rows: [row(2), row(1)], still: false })
    expect(idsOf(result.current)).toEqual(['t2', 't1'])
  })
})
