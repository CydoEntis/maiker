import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { SharedSettingsSchema } from '@/api/sharedSettings'
import { SoundsSection } from './SoundsSection'

const daemon = vi.hoisted(() => ({
  said: null as ((settings: unknown) => void) | null,
  requestSharedSettings: vi.fn<() => Promise<void>>(),
  setSoundSetting: vi.fn<(key: string, value: string) => Promise<void>>(),
  playSound: vi.fn<(id: string, volume: string) => Promise<void>>(),
}))

vi.mock('@/api/sharedSettings', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/api/sharedSettings')>()),
  listenSharedSettings: (onSettings: (settings: unknown) => void) => {
    daemon.said = onSettings
    return Promise.resolve(() => { daemon.said = null })
  },
  requestSharedSettings: daemon.requestSharedSettings,
  setSoundSetting: daemon.setSoundSetting,
}))
vi.mock('@/data/notificationSound', async (importOriginal) => ({
  ...(await importOriginal<typeof import('@/data/notificationSound')>()),
  listSounds: () => Promise.resolve([{ id: 'rising', label: 'Rising' }, { id: 'soft', label: 'Soft' }, { id: 'bell', label: 'Bell' }]),
  playSound: daemon.playSound,
}))

// jsdom has no pointer capture, which the dropdown reads on a press; every real browser does.
Element.prototype.hasPointerCapture = () => false

const SAID = SharedSettingsSchema.parse({ default_agent: 'claude', new_session_view: 'terminal', sidebar_side: 'left', theme_dark: 'night', theme_light: 'day', appearance: 'dark', spinner: ['a'], start_dir: '', reduce_motion: false })

async function open() {
  render(<SoundsSection />)
  await vi.waitFor(() => { expect(daemon.said).not.toBeNull() })
  await vi.waitFor(() => { expect(daemon.requestSharedSettings).toHaveBeenCalled() })
}

describe('Settings › Notifications › Sounds', () => {
  beforeEach(() => {
    daemon.said = null
    daemon.requestSharedSettings.mockReset().mockResolvedValue(undefined)
    daemon.setSoundSetting.mockReset().mockResolvedValue(undefined)
    daemon.playSound.mockReset().mockResolvedValue(undefined)
  })

  it('shows what the daemon says, and nothing can be picked before it does', async () => {
    await open()
    expect(screen.getByRole('combobox', { name: 'Needs you sound' })).toBeDisabled()
    act(() => { daemon.said?.(SAID) })
    expect(screen.getByRole('combobox', { name: 'Needs you sound' })).toHaveTextContent('Rising')
    expect(screen.getByRole('combobox', { name: 'Finished sound' })).toHaveTextContent('Soft')
    expect(screen.getByRole('radio', { name: 'Normal' })).toBeChecked()
  })

  it('asks the daemon for a picked sound and shows it only once the daemon says it', async () => {
    const user = userEvent.setup()
    await open()
    act(() => { daemon.said?.(SAID) })
    await user.click(screen.getByRole('combobox', { name: 'Finished sound' }))
    await user.click(await screen.findByRole('option', { name: 'Bell' }))
    expect(daemon.setSoundSetting).toHaveBeenCalledExactlyOnceWith('sound_done', 'bell')
    expect(screen.getByRole('combobox', { name: 'Finished sound' })).toHaveTextContent('Soft')
    act(() => { daemon.said?.({ ...SAID, sound_done: 'bell' }) })
    expect(screen.getByRole('combobox', { name: 'Finished sound' })).toHaveTextContent('Bell')
  })

  it('picks off, and a volume', async () => {
    const user = userEvent.setup()
    await open()
    act(() => { daemon.said?.(SAID) })
    await user.click(screen.getByRole('combobox', { name: 'Needs you sound' }))
    await user.click(await screen.findByRole('option', { name: 'Off' }))
    expect(daemon.setSoundSetting).toHaveBeenCalledWith('sound_needs', 'off')
    await user.click(screen.getByRole('radio', { name: 'Loud' }))
    expect(daemon.setSoundSetting).toHaveBeenCalledWith('sound_volume', 'loud')
  })

  it('plays the sound shown at the volume shown, and has nothing to play for off', async () => {
    const user = userEvent.setup()
    await open()
    act(() => { daemon.said?.({ ...SAID, sound_volume: 'loud', sound_done: 'off' }) })
    await user.click(screen.getByRole('button', { name: 'Play needs you sound' }))
    expect(daemon.playSound).toHaveBeenCalledExactlyOnceWith('rising', 'loud')
    expect(screen.getByRole('button', { name: 'Play finished sound' })).toBeDisabled()
  })

  it('waits for a sound to finish before it can be played again', async () => {
    const user = userEvent.setup()
    let finish = () => {}
    daemon.playSound.mockImplementation(() => new Promise<void>((resolve) => { finish = resolve }))
    await open()
    act(() => { daemon.said?.(SAID) })
    await user.click(screen.getByRole('button', { name: 'Play needs you sound' }))
    expect(screen.getByRole('button', { name: 'Play needs you sound' })).toBeDisabled()
    expect(screen.getByRole('button', { name: 'Play finished sound' })).toBeEnabled()
    await act(() => { finish(); return Promise.resolve() })
    expect(screen.getByRole('button', { name: 'Play needs you sound' })).toBeEnabled()
  })

  it('says why a sound cannot be saved or played', async () => {
    const user = userEvent.setup()
    daemon.playSound.mockRejectedValue(new Error('Could not play the sound: no sound player worked'))
    await open()
    act(() => { daemon.said?.(SAID) })
    await user.click(screen.getByRole('button', { name: 'Play needs you sound' }))
    expect(await within(document.body).findByRole('alert')).toHaveTextContent('no sound player worked')
  })
})
