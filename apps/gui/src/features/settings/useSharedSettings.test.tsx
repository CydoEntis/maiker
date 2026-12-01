import { act, renderHook } from '@testing-library/react'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import type { SharedSettings } from '@/api/sharedSettings'

const api = vi.hoisted(() => ({ tell: vi.fn<(settings: unknown) => void>(), set: vi.fn(() => Promise.resolve()) }))
vi.mock('@/api/sharedSettings', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/sharedSettings')>()),
  listenSharedSettings: (listener: (settings: unknown) => void) => { api.tell.mockImplementation(listener); return Promise.resolve(() => undefined) },
  requestSharedSettings: () => Promise.resolve(),
  setSharedSetting: api.set,
}))

import { SharedSettingsSchema } from '@/api/sharedSettings'
import { readSettingsPreferences, type SettingsPreferences } from './preferences'
import { useSharedSettings } from './sharedSettings'

const DAEMON: SharedSettings = SharedSettingsSchema.parse({
  default_agent: 'claude', new_session_view: 'chat', sidebar_side: 'left', theme_dark: 'night', theme_light: 'day',
  appearance: 'dark', spinner: ['a'], start_dir: '', reduce_motion: false, bypass_off: [],
})

beforeEach(() => { api.set.mockClear() })

describe('a shared setting changed while the service is away', () => {
  it('is sent with the first answer, which does not undo it', async () => {
    let now: SettingsPreferences = readSettingsPreferences()
    const update = vi.fn((change: (current: SettingsPreferences) => SettingsPreferences) => { now = change(now) })
    const hook = renderHook(({ preferences, connected }) => { useSharedSettings(preferences, update, connected) }, { initialProps: { preferences: now, connected: false } })
    now = { ...now, bypassOff: ['codex'] }
    hook.rerender({ preferences: now, connected: false })
    expect(api.set).not.toHaveBeenCalled()

    hook.rerender({ preferences: now, connected: true })
    await act(async () => { await Promise.resolve() })
    act(() => { api.tell(DAEMON) })
    expect(now.bypassOff).toEqual(['codex'])
    expect(api.set.mock.calls).toEqual([['bypass_off', ['codex']]])

    act(() => { api.tell({ ...DAEMON, bypass_off: ['codex'] }) })
    expect(api.set).toHaveBeenCalledTimes(1)
  })
})
