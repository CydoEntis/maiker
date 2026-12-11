import type { Arrangement } from './layout'
import { sheetOf } from './filePane'

/** The pull request being read, as a sheet beside the side panel's list. */
export type OpenPull = {
  sessionId: string
  machine: number
  /** The project's folder on that machine. */
  folder: string
  number: number
  url: string
  /** Full screen. */
  max: boolean
  /** The file sheet that was open under it when it was picked (`fileUnder`). */
  over: string
}

/** Names the file sheet an arrangement shows, and which time it was asked for; empty with none. */
export function fileUnder(shown: Arrangement | undefined): string {
  const sheet = shown === undefined ? undefined : sheetOf(shown).sheet
  return sheet?.doc === undefined ? '' : `${sheet.id}\n${sheet.doc.path}\n${String(sheet.doc.ask?.key ?? '')}`
}

/**
 * Whether an open pull request is done with, judged while its session is the one in front: the panel it was picked in
 * was closed, or a file was opened since, which takes its place.
 */
export function pullDismissed(pull: OpenPull, now: { sessionId: string | undefined; panelOpen: boolean; under: string }): boolean {
  if (pull.sessionId !== now.sessionId) return false
  return !now.panelOpen || (now.under !== '' && now.under !== pull.over)
}
