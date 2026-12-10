import { explainError } from '@/lib/error-message'

const SECOND = 1000
const MINUTE = 60
const HOUR = 3600

/** "40s", "3m", "2h": how long ago a time in ms was. */
export function agoWords(since: number | null, now: number): string | null {
  if (since === null) return null
  const seconds = Math.max(0, Math.round((now - since) / SECOND))
  if (seconds < MINUTE) return `${String(seconds)}s`
  if (seconds < HOUR) return `${String(Math.floor(seconds / MINUTE))}m`
  return `${String(Math.floor(seconds / HOUR))}h`
}

/** What the codes a process is stopped with mean, in plain words. */
const KILLED: Readonly<Record<number, string>> = {
  130: 'It was interrupted',
  137: 'The system stopped it, most often because the computer ran out of memory',
  139: 'It crashed',
  143: 'Something asked it to stop',
}

/** Why the agent's process ended, as a sentence, with its exit code kept at the end for whoever reads the log. */
export function exitWords(code: number | null): string {
  if (code === null) return 'Its process ended.'
  const why = KILLED[code]
  return `${why ?? 'Its process ended with an error'} (exit code ${String(code)}).`
}

/** Why the agent stopped: the daemon's own reason when it gave one, else what its exit code says. */
export function stopWords(code: number | null, reason: string | null): string {
  return reason === null ? exitWords(code) : explainError(reason, '').reason
}
