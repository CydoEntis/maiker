import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { useLeaving, withLeaving } from './useLeaving'

const EXIT_MS = 200
const A = { id: 1 }
const B = { id: 2 }
const C = { id: 3 }

describe('useLeaving', () => {
  beforeEach(() => { vi.useFakeTimers() })
  afterEach(() => { vi.useRealTimers() })

  it('keeps an item that left at its place for the exit, then lets it go', () => {
    const { result, rerender } = renderHook(({ items }) => useLeaving(items, EXIT_MS), { initialProps: { items: [A, B, C] } })
    rerender({ items: [A, C] })
    expect(result.current).toEqual([{ item: B, at: 1 }])
    expect(withLeaving([A, C], result.current)).toEqual([
      { item: A, leaving: false }, { item: B, leaving: true }, { item: C, leaving: false },
    ])
    act(() => { vi.advanceTimersByTime(EXIT_MS) })
    expect(result.current).toEqual([])
  })

  it('keeps nothing when motion is reduced', () => {
    const { result, rerender } = renderHook(({ items }) => useLeaving(items, EXIT_MS, true), { initialProps: { items: [A, B] } })
    rerender({ items: [A] })
    expect(result.current).toEqual([])
  })

  it('stops showing an item as leaving once it is back', () => {
    const { result, rerender } = renderHook(({ items }) => useLeaving(items, EXIT_MS), { initialProps: { items: [A, B] } })
    rerender({ items: [A] })
    rerender({ items: [A, B] })
    expect(result.current).toEqual([])
  })
})
