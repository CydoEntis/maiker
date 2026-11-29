import { describe, expect, it } from 'vitest'
import type { ClosedSession } from '@/api/daemon'
import { endedResume, interruptedStart, reopenRefusal, reopenRequest } from './recentSessions'

const closed = (over: Partial<ClosedSession> = {}): ClosedSession => ({
  agent: 'claude',
  session: '6f1c2a9e-1b2c-4d5e-8f90-123456789abc',
  cwd: '/dev/app',
  branch: 'dev',
  title: 'Fix the parser',
  at: 1_700_000_000,
  folder_present: true,
  worktree: null,
  repo: null,
  ...over,
})

describe('reopening a closed session', () => {
  it('starts its agent in its folder with its conversation', () => {
    expect(reopenRequest(closed())).toMatchObject({ agent: 'claude', folder: '/dev/app', resume: '6f1c2a9e-1b2c-4d5e-8f90-123456789abc', machine: 0, branch: null, message: '' })
    expect(reopenRequest(closed({ agent: 'codex' }))?.agent).toBe('codex')
  })

  it('refuses a session whose folder is gone and cannot be made again', () => {
    expect(reopenRefusal(closed({ folder_present: false }))).toBe('folder removed; cannot be made again')
    expect(reopenRequest(closed({ folder_present: false }))).toBeNull()
    const noBranch = closed({ folder_present: false, worktree: '/dev/app', repo: '/dev/main', branch: null })
    expect(reopenRefusal(noBranch)).toBe('folder removed; cannot be made again')
  })

  it('lets a session whose worktree is gone be picked, leaving the start to the service', () => {
    const remade = closed({ folder_present: false, worktree: '/dev/app', repo: '/dev/main' })
    expect(reopenRefusal(remade)).toBeNull()
    expect(reopenRequest(remade)).toBeNull()
  })

  it('refuses an id the shared rule would not type', () => {
    for (const session of ['--dangerous', 'a b', 'a;rm', '']) {
      expect(reopenRefusal(closed({ session }))).toBe('no conversation to resume')
      expect(reopenRequest(closed({ session }))).toBeNull()
    }
  })

  it('refuses an agent it cannot resume', () => {
    expect(reopenRefusal(closed({ agent: 'gemini' }))).toBe('cannot be reopened here')
    expect(reopenRequest(closed({ agent: 'gemini' }))).toBeNull()
  })
})

describe('endedResume', () => {
  const ended = { process: 'claude', machine: 0, cwd: '/dev/app', agentSession: '6f1c2a9e-1b2c-4d5e-8f90-123456789abc' }

  it('resumes the ended conversation in its folder', () => {
    const resume = endedResume(ended)
    expect(resume).toMatchObject({ kind: 'request', request: { folder: '/dev/app', agent: 'claude', resume: ended.agentSession } })
  })

  it('says why not: another machine, an agent that cannot resume, or no conversation id', () => {
    expect(endedResume({ ...ended, machine: 2 })).toMatchObject({ kind: 'refused' })
    expect(endedResume({ ...ended, process: 'gemini' })).toMatchObject({ kind: 'refused' })
    expect(endedResume({ ...ended, agentSession: null })).toEqual({ kind: 'refused', why: 'No conversation was saved to resume' })
  })
})

describe('resuming a terminal agent a restart cut as a chat', () => {
  const cut = (agent: string, resume: string, machine = 0) => interruptedStart({ machine, cwd: '/dev/app', interrupted: { agent, resume } })

  it('opens the conversation its command names, with the bypass that command names', () => {
    expect(cut('claude', 'claude --resume abc-1')).toMatchObject({ agent: 'claude', folder: '/dev/app', resume: 'abc-1', bypass: false })
    expect(cut('claude', 'claude --dangerously-skip-permissions --resume abc-1')).toMatchObject({ resume: 'abc-1', bypass: true })
    expect(cut('codex', 'codex resume 019a-x')).toMatchObject({ agent: 'codex', resume: '019a-x', bypass: false })
  })

  it('leaves to the terminal what names no conversation, another agent, and another machine', () => {
    expect(cut('codex', 'codex resume --last')).toBeNull()
    expect(cut('claude', 'claude --continue')).toBeNull()
    expect(cut('claude', 'claude --resume')).toBeNull()
    expect(cut('gemini', 'gemini --resume abc')).toBeNull()
    expect(cut('claude', 'claude --resume abc-1', 3)).toBeNull()
  })
})
