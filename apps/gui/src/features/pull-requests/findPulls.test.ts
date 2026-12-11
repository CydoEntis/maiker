import { describe, expect, it } from 'vitest'
import type { PullRequest } from '@/api/pullRequests'
import { findPulls } from './model'

const pull = (over: Partial<PullRequest>): PullRequest => ({ number: 1, url: '', title: '', author: '', branch: '', draft: false, checks: 'passed', review: 'none', conflicting: false, mine: false, reviewRequested: false, needsYou: false, updatedAt: '', ...over })
const pulls = [
  pull({ number: 12, title: 'Fix the login page', author: 'sam', branch: 'fix/login', mine: true }),
  pull({ number: 34, title: 'Bump vite', author: 'bot', branch: 'deps/vite', checks: 'failed' }),
]
const numbers = (found: readonly PullRequest[]) => found.map((one) => one.number)

describe('finding pull requests', () => {
  it('matches every word against the title, number, author and branch', () => {
    expect(numbers(findPulls(pulls, 'all', 'LOGIN sam'))).toEqual([12])
    expect(numbers(findPulls(pulls, 'all', '#34'))).toEqual([34])
    expect(numbers(findPulls(pulls, 'all', 'login bot'))).toEqual([])
  })

  it('keeps only what the filter asks for', () => {
    expect(numbers(findPulls(pulls, 'mine', ''))).toEqual([12])
    expect(numbers(findPulls(pulls, 'failing', ''))).toEqual([34])
    expect(numbers(findPulls(pulls, 'needs', ''))).toEqual([])
  })
})
