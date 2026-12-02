import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { listFolders, type FolderListing } from '@/api/folders'
import { LOCAL_HEAD, type MachineHead } from './model/machines'
import type { SessionView } from './model/session'
import { useMachineHomes } from './useMachineHomes'

vi.mock('@/api/folders', () => ({ listFolders: vi.fn() }))

const UP: MachineHead = { ...LOCAL_HEAD, key: 'machine-4', machine: 4, name: 'DevBox', label: 'DevBox', chip: { glyph: '●', word: 'connected', tone: 'ok' } }
const CONNECTING: MachineHead = { ...UP, chip: { glyph: '○', word: 'connecting', tone: 'quiet' } }
const THERE = [{ id: 'm4:t1', machineName: 'DevBox' } as SessionView]

const listing = (path: string): FolderListing => ({ path, exists: true, entries: [], truncated: false, can_create: false })

function wrapper({ children }: { children: ReactNode }) {
  return <QueryClientProvider client={new QueryClient({ defaultOptions: { queries: { retry: false } } })}>{children}</QueryClientProvider>
}

describe('other machines\' home folders', () => {
  beforeEach(() => { vi.mocked(listFolders).mockReset() })

  it('are asked of each machine that is up, by its name in lower case, and holding back saving only while asked', async () => {
    let answer: (listing: FolderListing) => void = () => undefined
    vi.mocked(listFolders).mockReturnValue(new Promise((resolve) => { answer = resolve }))
    const { result } = renderHook(() => useMachineHomes([LOCAL_HEAD, UP], THERE), { wrapper })
    expect(result.current.known).toBe(false)
    expect(listFolders).toHaveBeenCalledWith(4, '~')

    answer(listing('/home/dev'))
    await waitFor(() => { expect(result.current.known).toBe(true) })
    expect(result.current.homes).toEqual(new Map([['devbox', '/home/dev']]))
  })

  it('are not asked of a machine that is not up, which holds nothing back', () => {
    const { result } = renderHook(() => useMachineHomes([LOCAL_HEAD, CONNECTING], THERE), { wrapper })
    expect(listFolders).not.toHaveBeenCalled()
    expect(result.current).toEqual({ homes: new Map(), known: true })
  })

  it('count a machine that could not say as asked, after it is asked once more', async () => {
    vi.mocked(listFolders).mockRejectedValue(new Error('The machine did not answer in time'))
    const { result } = renderHook(() => useMachineHomes([LOCAL_HEAD, UP], THERE), { wrapper })
    await waitFor(() => { expect(result.current.known).toBe(true) }, { timeout: 3000 })
    expect(listFolders).toHaveBeenCalledTimes(2)
    expect(result.current.homes.size).toBe(0)
  })
})
