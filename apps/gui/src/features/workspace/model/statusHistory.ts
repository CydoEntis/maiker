import type { TerminalDetails, TurnKind } from '@/data/preview'

/** How a line of the status history is coloured: a status's own colour, a failed command's, or quieter for a refused report. */
export type HistoryTone = 'needs' | 'done' | 'err' | 'plain' | 'ignored'

/** One line of a session's status history, as the dialog shows it. */
export type HistoryLine = {
  /** Unix seconds. */
  at: number
  label: string
  /** What set it, in the daemon's words (`hook: Stop`, `screen: …`); empty when it gave none. */
  detail: string
  tone: HistoryTone
}

const LABEL: Record<TurnKind, string> = {
  Working: 'Started working',
  NeedsYou: 'Stopped for you',
  Done: 'Finished the turn',
  Idle: 'Idle',
  Prompt: 'Shell prompt',
  CommandStarted: 'Command started',
  CommandFinished: 'Command finished',
  Unknown: 'Something this version does not know',
}

function toneOf(kind: TurnKind, detail: string): HistoryTone {
  if (kind === 'NeedsYou') return 'needs'
  if (kind === 'Done') return 'done'
  if (kind === 'CommandFinished' && detail !== '' && detail !== '0') return 'err'
  return 'plain'
}

/**
 * A session's status history, newest first: every status change with what set it, the shell's commands, and the reports
 * the daemon refused (ADR 0003), each said to be ignored, never hidden and never shown as a status. A refusal in the
 * same second as a change comes after it. It explains the status the daemon set; nothing here decides one.
 */
export function statusHistory(timeline: TerminalDetails['timeline'], ignored: NonNullable<TerminalDetails['ignored']>): HistoryLine[] {
  const changes = timeline.map((event, order) => ({
    order,
    line: {
      at: event.at,
      label: event.kind === 'CommandFinished' && event.detail !== '' ? `${LABEL[event.kind]} (exit ${event.detail})` : LABEL[event.kind],
      detail: event.kind === 'CommandFinished' ? '' : event.detail,
      tone: toneOf(event.kind, event.detail),
    },
  }))
  const refused = ignored.map((report, order) => ({ order: timeline.length + order, line: { at: report.at, label: 'Ignored', detail: report.why, tone: 'ignored' as const } }))
  return [...changes, ...refused]
    .sort((a, b) => b.line.at - a.line.at || b.order - a.order)
    .map(({ line }) => line)
}
