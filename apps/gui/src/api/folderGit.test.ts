import { beforeEach, describe, expect, it, vi } from 'vitest'
import { loadFolderBranches, type FolderBranchList } from './folderGit'

const shell = vi.hoisted(() => ({
  invoke: vi.fn<(command: string, args: { tag: number }) => Promise<unknown>>(),
  handler: null as null | ((event: { payload: unknown }) => void),
}))

vi.mock('@tauri-apps/api/core', () => ({ invoke: shell.invoke }))
vi.mock('@tauri-apps/api/event', () => ({
  listen: (_name: string, handler: (event: { payload: unknown }) => void) => {
    shell.handler = handler
    return Promise.resolve(() => undefined)
  },
}))

function lastTag(): number {
  const tag = shell.invoke.mock.lastCall?.[1].tag
  if (tag === undefined) throw new Error('nothing was asked')
  return tag
}

function answer(machine: number, fields: Record<string, unknown>) {
  shell.handler?.({ payload: { machine, tag: lastTag(), why: null, listing: null, branch: null, ...fields } })
}

const LISTING: FolderBranchList = {
  current: 'main',
  branches: [
    { name: 'main', current: true, when: 5, remote: false },
    { name: 'origin/main', current: false, when: 5, remote: true },
    { name: 'origin/feature', current: false, when: 4, remote: true },
  ],
  worktrees: [],
}

beforeEach(() => {
  shell.invoke.mockReset()
  shell.invoke.mockResolvedValue(undefined)
})

describe('a folder\'s branches on a machine', () => {
  it('asks this computer without naming a machine and gives the listing', async () => {
    const loaded = loadFolderBranches(0, '/code/shop')
    await vi.waitFor(() => { expect(shell.invoke).toHaveBeenCalledOnce() })
    expect(shell.invoke).toHaveBeenCalledWith('folder_git', { folder: '/code/shop', request: 'Branches', tag: lastTag() })
    answer(0, { state: 'branches', listing: LISTING })
    await expect(loaded).resolves.toEqual(LISTING)
  })

  it('names another machine and gives null for a folder that is not a repository', async () => {
    const loaded = loadFolderBranches(3, '~/notes')
    await vi.waitFor(() => { expect(shell.invoke).toHaveBeenCalledOnce() })
    expect(shell.invoke).toHaveBeenCalledWith('folder_git', { machine: 3, folder: '~/notes', request: 'Branches', tag: lastTag() })
    answer(3, { state: 'not-a-repo' })
    await expect(loaded).resolves.toBeNull()
  })

  it('passes on the words the host refuses with', async () => {
    shell.invoke.mockRejectedValue('kingdom is not connected')
    await expect(loadFolderBranches(3, '/c')).rejects.toThrow('kingdom is not connected')
  })
})
