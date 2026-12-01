import { invoke, isTauri } from '@tauri-apps/api/core'
import { z } from 'zod'

const PreviewSchema = z.object({
  parts: z.array(z.object({ title: z.string(), included: z.boolean(), note: z.string() })),
  summary: z.string(),
  text: z.string(),
})
export type DiagnosticsPreview = z.infer<typeof PreviewSchema>

/** The problem a report is about, what was shown before it, and the machine it happened on (null: this computer). */
export type Reported = { problem: string; before: string[]; machine: number | null }

/** Reads what an export or a report would hold, and keeps that text for `saveDiagnostics`. Nothing is sent anywhere. */
export async function prepareDiagnostics(reported?: Reported): Promise<DiagnosticsPreview> {
  if (!isTauri()) throw new Error('Reports are available in the desktop app')
  return PreviewSchema.parse(await invoke<unknown>('prepare_diagnostics', { reported: reported ?? null }))
}

/** Asks where to save the prepared text in the system's save dialog. Resolves to the place, or null when the dialog was closed. */
export async function saveDiagnostics(): Promise<string | null> {
  if (!isTauri()) throw new Error('Reports are available in the desktop app')
  return z.string().nullable().parse(await invoke<unknown>('save_diagnostics'))
}

/** Puts one line about an error in the app's own log. */
export async function logProblem(line: string): Promise<void> {
  if (!isTauri()) return
  await invoke('log_problem', { line })
}
