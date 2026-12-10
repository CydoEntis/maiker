import { useEffect } from 'react'
import type { SessionView } from './model/session'

/** With "Resume without asking" on (`due`), resumes at once what the Resume sessions window would have offered. */
export function useAutoResume(due: boolean, paused: readonly SessionView[], resume: (picked: readonly SessionView[], always: boolean) => void): void {
  useEffect(() => {
    if (due) resume(paused, false)
  }, [due, paused, resume])
}
