import { beforeEach, describe, expect, it, vi } from 'vitest'

const host = vi.hoisted(() => ({ invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: host.invoke, isTauri: () => true }))

import { playAttentionSound, playSound, rememberSoundChoices } from './notificationSound'

describe('the alert sounds', () => {
  beforeEach(() => {
    host.invoke.mockReset().mockResolvedValue(undefined)
  })

  it('asks the host to play the sound at the volume', async () => {
    await playSound('bell', 'loud')
    expect(host.invoke).toHaveBeenCalledExactlyOnceWith('play_sound', { id: 'bell', volume: 'loud' })
  })

  it('plays nothing for off', async () => {
    await playSound('off', 'normal')
    expect(host.invoke).not.toHaveBeenCalled()
  })

  it('plays the sound chosen for the kind of alert, at the chosen volume', async () => {
    rememberSoundChoices({ needs: 'ping', done: 'off', volume: 'quiet' })
    playAttentionSound('needs')
    playAttentionSound('done')
    await vi.waitFor(() => { expect(host.invoke).toHaveBeenCalledTimes(1) })
    expect(host.invoke).toHaveBeenCalledWith('play_sound', { id: 'ping', volume: 'quiet' })
  })

  it('says why a sound did not play', async () => {
    host.invoke.mockRejectedValueOnce(new Error('There is no sound called nope'))
    await expect(playSound('nope', 'normal')).rejects.toThrow('no sound called nope')
  })
})
