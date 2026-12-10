
const ELLIPSIS = '…'
const FALLBACK_WHO = 'message'

/** Whose words a quote holds, and the words, as the strip and the stub show them. */
export type Quote = { readonly who: string; readonly text: string }

export type MessageSegment =
  | ({ readonly kind: 'quote' } & Quote)
  | { readonly kind: 'words'; readonly text: string }

const HEADER = /^> Quote from ([^\n:]{1,40}):$/
const ESCAPED_LOOKALIKE = /^\\(\\*> Quote from [^\n:]{1,40}:)$/

const normalised = (text: string) => text.replace(/\r\n/g, '\n')

/** The line that starts a quote: the header, at the start of the message or after a blank line, with a quoted line under it. */
function startsQuote(lines: readonly string[], at: number): boolean {
  const line = lines[at]
  return line !== undefined && HEADER.test(line) && (at === 0 || lines[at - 1]?.trim() === '') && (lines[at + 1]?.startsWith('>') ?? false)
}

const QUOTE_MARK = '> '
const unquoted = (line: string) => (line.startsWith(QUOTE_MARK) ? line.slice(QUOTE_MARK.length) : line.slice(1))

/**
 * A sent message as its quotes and words in order, or null when it holds no quote of the exact shape (the message is
 * then shown as it is).
 */
export function parseQuoteMessage(raw: string): MessageSegment[] | null {
  const lines = normalised(raw).split('\n')
  const segments: MessageSegment[] = []
  let words: string[] = []
  let found = false
  const flush = () => {
    const text = words.join('\n').replace(/^(?:[ \t]*\n)+/, '').trimEnd()
    if (text !== '') segments.push({ kind: 'words', text })
    words = []
  }
  let at = 0
  while (at < lines.length) {
    if (startsQuote(lines, at)) {
      flush()
      found = true
      let end = at + 1
      while (end < lines.length && lines[end]?.startsWith('>') === true) end += 1
      const who = HEADER.exec(lines[at] ?? '')?.[1] ?? FALLBACK_WHO
      segments.push({ kind: 'quote', who, text: lines.slice(at + 1, end).map(unquoted).join('\n') })
      at = end
      continue
    }
    const line = lines[at] ?? ''
    words.push(ESCAPED_LOOKALIKE.exec(line)?.[1] ?? line)
    at += 1
  }
  flush()
  return found ? segments : null
}

/** One line of a quote for a stub or a strip row: its words with the line breaks and runs of spaces made single, cut at `max`. */
export function excerptOf(text: string, max: number): string {
  const line = text.replace(/\s+/g, ' ').trim()
  return line.length > max ? `${line.slice(0, max - 1).trimEnd()}${ELLIPSIS}` : line
}
