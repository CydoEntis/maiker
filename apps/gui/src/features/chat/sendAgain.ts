import { OMITTED_MARKER } from './redaction'

/**
 * What the history shows in place of something it does not keep: a masked secret or key ("[redacted]", "[redacted private
 * key]"), an omitted file, and a message's image or other attachment as Codex names it. Sent again, the agent would be
 * given these words instead of what was meant.
 */
const STAND_INS = ['[redacted', OMITTED_MARKER, '[image]', '[attachment]']

/** Whether a message as the history has it can go to the agent again: it has words, and nothing in it stands in for something else. */
export function canSendAgain(text: string): boolean {
  return text.trim() !== '' && !STAND_INS.some((standIn) => text.includes(standIn))
}
