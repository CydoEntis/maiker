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

/**
 * Plays the sound `id` at `volume` (`quiet`, `normal`, `loud`) with this computer's own player, as the daemon plays it
 * when no window is open; resolves once it has played. Rejects with the host's words when it cannot be played.
 */
export async function playSound(id: string, volume: string): Promise<void> {
  if (id === SOUND_OFF) return
  if (!isTauri()) throw new Error('Sounds are played by the desktop app')
  await invoke('play_sound', { id, volume })
}

/** The sound the person picked for an agent that needs them (`needs`) or finished (`done`), at their volume. A failure is logged: an alert never gets in the way. */
export function playAttentionSound(kind: 'needs' | 'done'): void {
  playSound(chosen[kind], chosen.volume).catch((error: unknown) => { console.warn('Could not play the alert sound', error) })
}
