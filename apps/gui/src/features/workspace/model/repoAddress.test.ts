import { describe, expect, it } from 'vitest'
import { carriesCredentials, explainCloneFailure } from './repoAddress'

describe('reading a pasted repository address', () => {

  it('tells an address with a user name or token in it from one without', () => {
    expect(carriesCredentials('https://me:ghp_x@github.com/o/r.git')).toBe(true)
    expect(carriesCredentials('https://token@github.com/o/r.git')).toBe(true)
    expect(carriesCredentials('https://github.com/o/r.git')).toBe(false)
    expect(carriesCredentials('git@github.com:o/r.git')).toBe(false)
  })
})

describe('what a failed clone says', () => {
  it('names a folder that is already there, with the folder, so it can be used', () => {
    expect(explainCloneFailure('/home/me/Projects/widgets is already there')).toMatchObject({ kind: 'exists', folder: '/home/me/Projects/widgets', message: 'There is already a folder called widgets there. Use it, or pick another folder.' })
  })

  it.each([
    "fatal: repository 'https://github.com/o/r/' not found",
    "fatal: could not read Username for 'https://github.com': terminal prompts disabled",
    'fatal: Authentication failed for https://github.com/o/r.git/',
    'git@github.com: Permission denied (publickey).',
  ])('says a repository that needs a sign-in plainly: %s', (said) => {
    const problem = explainCloneFailure(said)
    expect(problem.kind).toBe('auth')
    expect(problem.message).toContain('Sign in to GitHub in Open a project')
    expect(problem.message).not.toContain('fatal')
  })

  it('says a link that is not a repository, and a server that cannot be reached', () => {
    expect(explainCloneFailure('Use an https://, ssh:// or git:// address, or the git@host:owner/name form').kind).toBe('bad-address')
    expect(explainCloneFailure("fatal: unable to access 'https://x.invalid/o/r.git/': Could not resolve host: x.invalid").kind).toBe('unreachable')
    expect(explainCloneFailure('There is no folder /nope').kind).toBe('no-folder')
  })

  it('shows a reason nothing here knows as it came', () => {
    expect(explainCloneFailure('git is not installed on this machine')).toEqual({ kind: 'other', message: 'git is not installed on this machine' })
    expect(explainCloneFailure('').message).toBe('The repository was not cloned.')
  })
})
