import { act, renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { readSettingsPreferences } from '@/features/settings/preferences'
import type { UpdaterState } from '@/features/updates/useUpdater'
import { useUpdateWindow } from './useUpdateWindow'

type Props = { state: UpdaterState; blocked?: boolean; settingsOpen?: boolean }

function mount(initial: Props) {
  return renderHook(({ state, blocked = false, settingsOpen = false }: Props) => useUpdateWindow({
    updaterState: state,
    skippedVersion: null,
    // Turned off, so only the ready update can open it.
    preferences: { ...readSettingsPreferences(), openUpdateWindow: false },
    setPreferences: () => undefined,
    blocked,
    settingsOpen,
  }), { initialProps: initial })
}

const flush = () => act(async () => { await vi.advanceTimersByTimeAsync(0) })

beforeEach(() => { vi.useFakeTimers() })
afterEach(() => { vi.useRealTimers() })

describe('the update window for a downloaded update', () => {
  it('opens when an update is ready to restart, in place of a toast', async () => {
    const view = mount({ state: { status: 'downloading', version: '1.2.3', progress: 0.5, transfer: null } })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(false)

    view.rerender({ state: { status: 'ready', version: '1.2.3' } })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(true)
  })

  it('does not open again for the same version once it was closed, and does again for a newer one', async () => {
    const view = mount({ state: { status: 'ready', version: '1.2.3' } })
    await flush()
    act(() => { view.result.current.setUpdateWindowOpen(false) })
    view.rerender({ state: { status: 'ready', version: '1.2.3' } })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(false)

    view.rerender({ state: { status: 'ready', version: '1.2.4' } })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(true)
  })

  it('waits while the welcome or a restart is on screen', async () => {
    const view = mount({ state: { status: 'ready', version: '1.2.3' }, blocked: true })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(false)

    view.rerender({ state: { status: 'ready', version: '1.2.3' }, blocked: false })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(true)
  })

  it('never opens over Settings, nor once Settings closes, when the update became ready there', async () => {
    const view = mount({ state: { status: 'ready', version: '1.2.3' }, settingsOpen: true })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(false)

    view.rerender({ state: { status: 'ready', version: '1.2.3' }, settingsOpen: false })
    await flush()
    expect(view.result.current.updateWindowOpen).toBe(false)
  })
})
