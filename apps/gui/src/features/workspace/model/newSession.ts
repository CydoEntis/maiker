
/** How many of a first message's words name the session it starts. */
const NAME_WORDS = 3

/** A name for a session from its first message: its first few words, without a closing mark. */
export function nameFromMessage(message: string): string {
  return message.trim().split(/\s+/).slice(0, NAME_WORDS).join(' ').replace(/[.,;:!?]+$/, '')
}
