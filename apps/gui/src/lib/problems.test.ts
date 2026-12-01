import { beforeEach, describe, expect, it, vi } from 'vitest'
import { clearProblems, currentProblems, MAX_PROBLEMS, onProblem, problemCode, problemLine, recordProblem, SAME_PROBLEM_MS, textOf } from './problems'

describe('the problems shown', () => {
  beforeEach(() => { clearProblems(); vi.useRealTimers() })

  it('uses the code the service gave, else one the same error always has', () => {
    expect(problemCode('Could not send', 'Claude Code ended (E-7F3A)')).toBe('E-7F3A')
    expect(problemCode('Could not send', 'no reason')).toMatch(/^E-[0-9A-F]{4}$/)
    expect(problemCode('Could not send', 'no reason')).toBe(problemCode('Could not send', 'no reason'))
    expect(problemCode('Could not send', 'no reason')).not.toBe(problemCode('Could not send', 'another'))
  })

  it('counts one shown again, and tells the log about it once', () => {
    vi.useFakeTimers()
    const logged = vi.fn()
    const stop = onProblem(logged)
    recordProblem({ title: 'Failed', reason: 'why' })
    recordProblem({ title: 'Failed', reason: 'why' })
    expect(currentProblems()).toHaveLength(1)
    expect(currentProblems()[0]).toMatchObject({ count: 2 })
    expect(logged).toHaveBeenCalledOnce()
    // The same words on another machine are another problem, and so are they much later.
    recordProblem({ title: 'Failed', reason: 'why', machine: 2 })
    vi.advanceTimersByTime(SAME_PROBLEM_MS + 1)
    recordProblem({ title: 'Failed', reason: 'why' })
    expect(currentProblems()).toHaveLength(3)
    expect(logged).toHaveBeenCalledTimes(3)
    stop()
  })

  it('keeps the newest, cut', () => {
    for (let at = 0; at < MAX_PROBLEMS + 5; at += 1) recordProblem({ title: `Failed ${String(at)}`, reason: 'x'.repeat(5000) })
    expect(currentProblems()).toHaveLength(MAX_PROBLEMS)
    expect(currentProblems()[0]?.title).toBe(`Failed ${String(MAX_PROBLEMS + 4)}`)
    expect(currentProblems()[0]?.reason.length).toBeLessThan(1000)
  })

  it('is one line in the log', () => {
    const problem = { id: 1, at: 0, title: 'Failed', reason: 'why', code: 'E-0001', machine: null, count: 2 }
    expect(problemLine(problem)).toBe('1970-01-01T00:00:00.000Z E-0001 Failed: why (shown 2 times)')
  })

  it('reads the words of what is drawn', () => {
    expect(textOf(['a ', 1, null, false])).toBe('a 1')
  })
})
