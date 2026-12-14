import { act, render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { SharedSettingsSchema } from '@/api/sharedSettings'
import { WorktreesSection } from './WorktreesSection'

const daemon = vi.hoisted(() => ({
  said: null as ((settings: unknown) => void) | null,
  requestSharedSettings: vi.fn<() => Promise<void>>(),
  setWorktreeSetting: vi.fn<(key: string, value: boolean) => Promise<void>>(),
}))

vi.mock('@/api/sharedSettings', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/sharedSettings')>()),
  listenSharedSettings: (onSettings: (settings: unknown) => void) => {
    daemon.said = onSettings
    return Promise.resolve(() => { daemon.said = null })
  },
  requestSharedSettings: daemon.requestSharedSettings,
  setWorktreeSetting: daemon.setWorktreeSetting,
}))

const SAID = SharedSettingsSchema.parse({ default_agent: 'claude', new_session_view: 'terminal', sidebar_side: 'left', theme_dark: 'night', theme_light: 'day', appearance: 'dark', spinner: ['a'], start_dir: '', reduce_motion: false })
const perAgent = () => screen.getByRole('switch', { name: 'Own worktree for new sessions' })
const fromDefault = () => screen.getByRole('switch', { name: 'Branch from the default branch' })

describe('Settings › Agents › Worktrees', () => {
  beforeEach(() => {
    daemon.said = null
    daemon.requestSharedSettings.mockReset().mockResolvedValue(undefined)
    daemon.setWorktreeSetting.mockReset().mockResolvedValue(undefined)
  })

  it('waits for the daemon, then shows its answer, the config defaults when it is older', async () => {
    render(<WorktreesSection />)
    await vi.waitFor(() => { expect(daemon.said).not.toBeNull() })
    expect(perAgent()).toBeDisabled()
    act(() => { daemon.said?.(SAID) })
    expect(perAgent()).toBeChecked()
    expect(fromDefault()).not.toBeChecked()
  })

  it('asks the daemon for a change and shows it only once the daemon says it', async () => {
    const user = userEvent.setup()
    render(<WorktreesSection />)
    await vi.waitFor(() => { expect(daemon.said).not.toBeNull() })
    act(() => { daemon.said?.(SAID) })
    await user.click(perAgent())
    expect(daemon.setWorktreeSetting).toHaveBeenCalledExactlyOnceWith('worktree_per_agent', false)
    expect(perAgent()).toBeChecked()
    act(() => { daemon.said?.({ ...SAID, worktree_per_agent: false }) })
    expect(perAgent()).not.toBeChecked()
  })

  it('says why when the daemon refuses', async () => {
    const user = userEvent.setup()
    daemon.setWorktreeSetting.mockRejectedValue(new Error('The service is older than this app'))
    render(<WorktreesSection />)
    await vi.waitFor(() => { expect(daemon.said).not.toBeNull() })
    act(() => { daemon.said?.(SAID) })
    await user.click(fromDefault())
    expect(await screen.findByRole('alert')).toHaveTextContent('older than this app')
  })
})
