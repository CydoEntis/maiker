import { describe, expect, it } from 'vitest'
import { dayOf, opensByItself } from './updateWindowRule'

describe('the update window opening by itself', () => {
  const today = '2026-11-30'

  it('opens the first time an update waits on a day', () => {
    expect(opensByItself({ wanted: true, waiting: true, today, shownOn: null })).toBe(true)
    expect(opensByItself({ wanted: true, waiting: true, today, shownOn: '2026-11-29' })).toBe(true)
  })

  it('does not open again that day', () => {
    expect(opensByItself({ wanted: true, waiting: true, today, shownOn: today })).toBe(false)
  })

  it('never opens once turned off, or with nothing waiting', () => {
    expect(opensByItself({ wanted: false, waiting: true, today, shownOn: null })).toBe(false)
    expect(opensByItself({ wanted: true, waiting: false, today, shownOn: null })).toBe(false)
  })

  it('counts days by the local calendar', () => {
    expect(dayOf(new Date(2026, 0, 5, 23, 59))).toBe('2026-01-05')
    expect(dayOf(new Date(2026, 0, 6, 0, 1))).toBe('2026-01-06')
  })
})
