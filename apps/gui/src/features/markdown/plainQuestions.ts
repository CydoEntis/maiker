
/**
 * The questions an agent asks in its ordinary message text, for quick replies. This is a reader of finished
 * Markdown, never of a message still being written, of the structured question card, or of the person's own words.
 * It is conservative on purpose: a missed question costs a click on the message box, a false one puts a Reply
 * button on a sentence that asked nothing. Headings, code, tables, quotes and diffs are never read.
 */

/** One question the agent asked, and where it stands in the message's blocks. */
export type Askable = {
  /** Stable for the same message text: the block, and the item in it (or the numbered part of a paragraph). */
  readonly key: string
  readonly block: number
  /** The index of the list item, or null for a paragraph (and for a numbered part of one). */
  readonly item: number | null
  /** The number or label the agent gave it ("1.", "Q3:", "a)"), or empty when it gave none. */
  readonly label: string
  /** The question without its label, as plain text. */
  readonly text: string
  /** It reads as a yes-or-no question, so Yes and No are offered. */
  readonly yesNo: boolean
}
