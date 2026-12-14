import { invoke, isTauri } from '@tauri-apps/api/core'
import { z } from 'zod'

/** The word of a sound choice that plays nothing. */
export const SOUND_OFF = 'off'

const SoundListSchema = z.array(z.object({ id: z.string(), label: z.string() }))
export type SoundChoice = z.infer<typeof SoundListSchema>[number]

/** What the person picked, as the daemon last said it; the same words as `SharedSettings`. */
export type SoundChoices = { needs: string; done: string; volume: string }

/** Until the daemon says them: the config defaults. */
let chosen: SoundChoices = { needs: 'rising', done: 'soft', volume: 'normal' }

/** The daemon said the sound settings: they are what the next alert plays. */
export function rememberSoundChoices(next: SoundChoices): void {
  chosen = next
}

/** The built-in sounds to pick from, in the order to show them. The host makes the list, the same one the daemon plays from. */
export async function listSounds(): Promise<SoundChoice[]> {
  if (!isTauri()) return []
  return SoundListSchema.parse(await invoke<unknown>('list_sounds'))
}

let audioContext: AudioContext | null = null
/** A sound's decoded audio by `id` and loudness, so an alert plays the moment it is asked for. */
const decoded = new Map<string, Promise<AudioBuffer>>()

/** A window may play audio only once the person has clicked or typed in it; this starts it, and is safe to call again. */
export function enableNotificationSound(): boolean {
  try {
    audioContext ??= new AudioContext()
    if (audioContext.state === 'suspended') {
      void audioContext.resume().catch((error: unknown) => {
        console.error('Could not resume notification sound', error)
      })
    }
    return true
  } catch (error) {
    console.error('Could not enable notification sound', error)
    return false
  }
}

function bufferOf(context: AudioContext, id: string, volume: string): Promise<AudioBuffer> {
  const key = `${id}:${volume}`
  let buffer = decoded.get(key)
  if (buffer === undefined) {
    buffer = invoke<number[]>('sound_wav', { id, volume }).then((bytes) => context.decodeAudioData(new Uint8Array(bytes).buffer))
    // A failure is not kept: the next ask tries again.
    buffer.catch(() => { decoded.delete(key) })
    decoded.set(key, buffer)
  }
  return buffer
}

/** Plays the sound `id` at `volume` (`quiet`, `normal`, `loud`). Rejects when it cannot be made or played. */
export async function playSound(id: string, volume: string): Promise<void> {
  if (id === SOUND_OFF) return
  if (!isTauri()) throw new Error('Sounds are made by the desktop app')
  if (!enableNotificationSound() || audioContext === null) throw new Error('This window cannot play sound')
  const context = audioContext
  if (context.state !== 'running') throw new Error('Click or type in the window first, then try again')
  const source = context.createBufferSource()
  source.buffer = await bufferOf(context, id, volume)
  source.connect(context.destination)
  source.start()
}

/** The sound the person picked for an agent that needs them (`needs`) or finished (`done`), at their volume. A failure is logged: an alert never gets in the way. */
export function playAttentionSound(kind: 'needs' | 'done'): void {
  playSound(chosen[kind], chosen.volume).catch((error: unknown) => { console.warn('Could not play the alert sound', error) })
}
