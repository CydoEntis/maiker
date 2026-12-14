import { beforeEach, describe, expect, it, vi } from 'vitest'

const host = vi.hoisted(() => ({ invoke: vi.fn<(command: string, args?: Record<string, unknown>) => Promise<unknown>>() }))
vi.mock('@tauri-apps/api/core', () => ({ invoke: host.invoke, isTauri: () => true }))

const played = vi.hoisted(() => ({ started: 0, decoded: 0 }))

class FakeAudioContext {
  state = 'running'
  destination = {}
  resume = () => Promise.resolve()
  decodeAudioData = () => {
    played.decoded += 1
    return Promise.resolve({} as AudioBuffer)
  }
  createBufferSource = () => ({ buffer: null, connect: () => undefined, start: () => { played.started += 1 } })
}
vi.stubGlobal('AudioContext', FakeAudioContext)

import { playAttentionSound, playSound, rememberSoundChoices } from './notificationSound'

describe('the alert sounds', () => {
  beforeEach(() => {
    host.invoke.mockReset().mockResolvedValue([82, 73, 70, 70])
    played.started = 0
    played.decoded = 0
  })

  it('asks the host for the sound at the volume, plays it, and keeps it decoded for the next time', async () => {
    await playSound('bell', 'loud')
    await playSound('bell', 'loud')
    expect(host.invoke).toHaveBeenCalledExactlyOnceWith('sound_wav', { id: 'bell', volume: 'loud' })
    expect(played).toEqual({ started: 2, decoded: 1 })
  })

  it('plays nothing for off', async () => {
    await playSound('off', 'normal')
    expect(host.invoke).not.toHaveBeenCalled()
    expect(played.started).toBe(0)
  })

  it('plays the sound chosen for the kind of alert, at the chosen volume', async () => {
    rememberSoundChoices({ needs: 'ping', done: 'off', volume: 'quiet' })
    playAttentionSound('needs')
    playAttentionSound('done')
    await vi.waitFor(() => { expect(played.started).toBe(1) })
    expect(host.invoke).toHaveBeenCalledExactlyOnceWith('sound_wav', { id: 'ping', volume: 'quiet' })
  })

  it('says why a sound did not play, and tries again next time', async () => {
    host.invoke.mockRejectedValueOnce(new Error('There is no sound called nope'))
    await expect(playSound('nope', 'normal')).rejects.toThrow('no sound called nope')
    await playSound('nope', 'normal')
    expect(played.started).toBe(1)
  })
})
