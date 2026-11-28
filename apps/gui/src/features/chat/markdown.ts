/**
 * A small markdown reader for the agent's messages. Agent text is untrusted (docs/SECURITY.md), so
 * this parses into a plain data tree and the view builds React elements from it: there is no HTML
 * output anywhere, a raw `<script>` or `<img onerror>` in a message is just text, and a link is kept
 * only when it is an http(s) address. Images are never loaded; they show as their alt text.
 *
 * Supported: paragraphs, `#` headings, fenced code, bullet and numbered lists, `>` quotes, rules,
 * tables, and inline code, bold, italic, struck and links. Anything else reads as the plain text it is.
 */

export type Inline =
  | { readonly kind: 'text'; readonly text: string }
  | { readonly kind: 'code'; readonly text: string }
  | { readonly kind: 'strong'; readonly children: readonly Inline[] }
  | { readonly kind: 'em'; readonly children: readonly Inline[] }
  | { readonly kind: 'struck'; readonly children: readonly Inline[] }
  /** `href` is a safe http(s) address, shown to the reader beside the label. */
  | { readonly kind: 'link'; readonly href: string; readonly children: readonly Inline[] }

export type Block =
  | { readonly kind: 'paragraph'; readonly inlines: readonly Inline[] }
  | { readonly kind: 'heading'; readonly level: number; readonly inlines: readonly Inline[] }
  | { readonly kind: 'code'; readonly language: string; readonly text: string }
  | { readonly kind: 'list'; readonly ordered: boolean; readonly start?: number; readonly items: readonly (readonly Inline[])[]; readonly marks?: readonly ListMark[] }
  | { readonly kind: 'quote'; readonly inlines: readonly Inline[] }
  | { readonly kind: 'rule' }
  /** Every row has one cell per header cell; `align` is each column's, `null` when the column has none. */
  | { readonly kind: 'table'; readonly align: readonly TableAlign[]; readonly header: readonly (readonly Inline[])[]; readonly rows: readonly (readonly (readonly Inline[])[])[] }

/** What sits beside one list entry: how deep it is nested, for a `- [ ]` / `- [x]` task whether it is ticked, and, where it is not as the list's own entries are, whether it is numbered. */
export type ListMark = { readonly level: number; readonly checked: boolean | null; readonly ordered?: boolean }

export type TableAlign = 'left' | 'center' | 'right' | null

/** Inline parsing rescans for closers, so a paragraph longer than this is shown as plain text, never as a quadratic scan. */
export const INLINE_PARSE_LIMIT = 6000
const MAX_INLINE_DEPTH = 4
const ESCAPE_LENGTH = 2
const LINK_TARGET_OFFSET = 2
const STRIKE = '~~'
const SCHEME_PROBE_LENGTH = 8
const LANGUAGE_LIMIT = 24
const SAFE_PROTOCOLS: readonly string[] = ['http:', 'https:']

/** The address if it is an absolute http(s) URL; `null` for `javascript:`, `data:`, relative links and the rest. */
export function safeHref(raw: string): string | null {
  const text = raw.trim()
  if (text === '' || /[\s<>"]/.test(text)) return null
  try {
    const url = new URL(text)
    return SAFE_PROTOCOLS.includes(url.protocol) ? url.href : null
  } catch {
    return null
  }
}

const PUNCTUATION = '\\`*_{}[]()#+-.!|~<>'
const isWordChar = (char: string | undefined) => char !== undefined && /[\p{L}\p{N}]/u.test(char)

function plain(text: string): readonly Inline[] {
  return text === '' ? [] : [{ kind: 'text', text }]
}

/** The inline tree of one run of text. */
export function parseInline(source: string, depth = 0): readonly Inline[] {
  if (source.length > INLINE_PARSE_LIMIT || depth > MAX_INLINE_DEPTH) return plain(source)
  const out: Inline[] = []
  let buffer = ''
  const flush = () => {
    if (buffer !== '') out.push({ kind: 'text', text: buffer })
    buffer = ''
  }
  let i = 0
  while (i < source.length) {
    const char = source.charAt(i)
    if (char === '\\' && i + 1 < source.length && PUNCTUATION.includes(source.charAt(i + 1))) {
      buffer += source.charAt(i + 1)
      i += ESCAPE_LENGTH
      continue
    }
    if (char === '`') {
      let ticks = 1
      while (source.charAt(i + ticks) === '`') ticks += 1
      const fence = '`'.repeat(ticks)
      const end = source.indexOf(fence, i + ticks)
      if (end !== -1) {
        flush()
        out.push({ kind: 'code', text: source.slice(i + ticks, end).replace(/^ (.*) $/, '$1') })
        i = end + ticks
        continue
      }
      buffer += fence
      i += ticks
      continue
    }
    if (char === '!' && source.charAt(i + 1) === '[') {
      // An image is never loaded: only its alt text is kept.
      const label = readLink(source, i + 1)
      if (label !== null) {
        buffer += label.label
        i = label.end
        continue
      }
    }
    if (char === '[') {
      const found = readLink(source, i)
      if (found !== null) {
        const href = safeHref(found.target)
        flush()
        if (href === null) out.push(...parseInline(found.label, depth + 1))
        else out.push({ kind: 'link', href, children: parseInline(found.label, depth + 1) })
        i = found.end
        continue
      }
    }
    if (char === '_' && isWordChar(source[i - 1])) {
      // Inside a word an underscore is never a mark, and neither is the rest of its run (`mcp__maiker__list`).
      const run = underscoresAt(source, i)
      buffer += run
      i += run.length
      continue
    }
    if (char === '~' && source.charAt(i + 1) === '~') {
      const start = i + STRIKE.length
      const end = source.indexOf(STRIKE, start)
      const inner = end === -1 ? '' : source.slice(start, end)
      if (inner !== '' && !/^[\s~]|\s$/.test(inner)) {
        flush()
        out.push({ kind: 'struck', children: parseInline(inner, depth + 1) })
        i = end + STRIKE.length
        continue
      }
    }
    if (char === '*' || char === '_') {
      const double = source.charAt(i + 1) === char
      const mark = double ? char + char : char
      const start = i + mark.length
      const end = source.indexOf(mark, start)
      const inner = end === -1 ? '' : source.slice(start, end)
      const closes = end !== -1 && inner !== '' && !/^\s|\s$/.test(inner) && !(char === '_' && isWordChar(source[end + mark.length]))
      if (closes) {
        flush()
        out.push({ kind: double ? 'strong' : 'em', children: parseInline(inner, depth + 1) })
        i = end + mark.length
        continue
      }
    }
    if ((char === 'h' || char === 'H') && /^https?:\/\//i.test(source.slice(i, i + SCHEME_PROBE_LENGTH)) && !isWordChar(source[i - 1])) {
      const match = /^\S+/.exec(source.slice(i))
      const raw = (match?.[0] ?? '').replace(/[.,;:!?)\]}'"]+$/, '')
      const href = safeHref(raw)
      if (href !== null) {
        flush()
        out.push({ kind: 'link', href, children: plain(raw) })
        i += raw.length
        continue
      }
    }
    buffer += char
    i += 1
  }
  flush()
  return out
}

/** The run of underscores at `start`. */
function underscoresAt(source: string, start: number): string {
  let end = start
  while (source.charAt(end) === '_') end += 1
  return source.slice(start, end)
}

/** `[label](target)` at `start`, with the index after it; `null` when it is not a link. */
function readLink(source: string, start: number): { label: string; target: string; end: number } | null {
  const close = source.indexOf(']', start + 1)
  if (close === -1 || source.charAt(close + 1) !== '(') return null
  // The target may hold balanced parentheses (`javascript:alert(1)`), which must not end it early.
  let end = -1
  let depth = 1
  for (let at = close + LINK_TARGET_OFFSET; at < source.length; at += 1) {
    const char = source.charAt(at)
    if (char === '(') depth += 1
    if (char === ')') depth -= 1
    if (depth === 0) {
      end = at
      break
    }
  }
  if (end === -1) return null
  const label = source.slice(start + 1, close)
  if (label.includes('[')) return null
  return { label, target: source.slice(close + LINK_TARGET_OFFSET, end), end: end + 1 }
}

const FENCE = /^\s{0,3}(```+|~~~+)\s*([^\s`]*)/
const HEADING = /^\s{0,3}(#{1,6})\s+(.*?)\s*#*\s*$/
const BULLET = /^\s{0,3}[-*+]\s+(.*)$/
const NUMBERED = /^\s{0,3}\d{1,9}[.)]\s+(.*)$/
const FIRST_NUMBER = /\d+/
// An entry indented two or more columns under another is nested in it, whichever marker it uses.
const NESTED_ITEM = /^( {2,12})(?:[-*+]|\d{1,9}[.)])\s+(.*)$/
// GitHub's task marker: needs a space after it and some text; `[ ]` anywhere else stays plain.
const TASK = /^\[([ xX])\]\s+(?=\S)/
export const MAX_LIST_DEPTH = 3
const QUOTE = /^\s{0,3}>\s?(.*)$/
const RULE = /^\s{0,3}(?:-{3,}|\*{3,}|_{3,})\s*$/
const DELIMITER_CELL = /^:?-+:?$/
/** A table's header line and the delimiter row under it. */
const TABLE_HEAD_LINES = 2

/** The cells of one table row: the outer pipes dropped, `\|` kept as a pipe. */
function tableCells(line: string): string[] {
  const body = line.trim().replace(/^\|/, '').replace(/(?<!\\)\|$/, '')
  const cells: string[] = []
  let current = ''
  for (let i = 0; i < body.length; i += 1) {
    const char = body.charAt(i)
    if (char === '\\' && body.charAt(i + 1) === '|') {
      current += '|'
      i += 1
    } else if (char === '|') {
      cells.push(current.trim())
      current = ''
    } else {
      current += char
    }
  }
  cells.push(current.trim())
  return cells
}

/** A header line with the delimiter row under it (`| --- | :-: |`), as wide as the header, makes a table. */
export function startsTable(header: string, delimiter: string | undefined): boolean {
  if (delimiter === undefined || !header.includes('|') || !delimiter.includes('|')) return false
  const marks = tableCells(delimiter)
  return marks.length === tableCells(header).length && marks.every((mark) => DELIMITER_CELL.test(mark))
}

function alignOf(mark: string): TableAlign {
  const left = mark.startsWith(':')
  const right = mark.endsWith(':')
  if (left && right) return 'center'
  return right ? 'right' : left ? 'left' : null
}

/** The blocks of a message. Never throws; any text is a valid document. */
export function parseMarkdown(source: string): readonly Block[] {
  const lines = source.replace(/\r\n?/g, '\n').split('\n')
  const blocks: Block[] = []
  let paragraph: string[] = []
  const endParagraph = () => {
    if (paragraph.length > 0) blocks.push({ kind: 'paragraph', inlines: parseInline(paragraph.join('\n')) })
    paragraph = []
  }

  for (let i = 0; i < lines.length; i += 1) {
    const line = lines[i] ?? ''
    const fence = FENCE.exec(line)
    if (fence) {
      endParagraph()
      const marker = fence[1] ?? '```'
      const body: string[] = []
      i += 1
      // A fence left open runs to the end of the message.
      while (i < lines.length && !new RegExp(`^\\s{0,3}${marker.charAt(0)}{${String(marker.length)},}\\s*$`).test(lines[i] ?? '')) {
        body.push(lines[i] ?? '')
        i += 1
      }
      blocks.push({ kind: 'code', language: (fence[2] ?? '').slice(0, LANGUAGE_LIMIT), text: body.join('\n') })
      continue
    }
    if (line.trim() === '') {
      endParagraph()
      continue
    }
    if (startsTable(line, lines[i + 1])) {
      endParagraph()
      const header = tableCells(line)
      const align = tableCells(lines[i + 1] ?? '').map(alignOf)
      const rows: (readonly Inline[])[][] = []
      i += TABLE_HEAD_LINES
      while (i < lines.length && (lines[i] ?? '').trim() !== '' && (lines[i] ?? '').includes('|')) {
        const cells = tableCells(lines[i] ?? '')
        rows.push(header.map((_, column) => [...parseInline(cells[column] ?? '')]))
        i += 1
      }
      i -= 1
      blocks.push({ kind: 'table', align, header: header.map((cell) => parseInline(cell)), rows })
      continue
    }
    const heading = HEADING.exec(line)
    if (heading) {
      endParagraph()
      blocks.push({ kind: 'heading', level: heading[1]?.length ?? 1, inlines: parseInline(heading[2] ?? '') })
      continue
    }
    if (RULE.test(line)) {
      endParagraph()
      blocks.push({ kind: 'rule' })
      continue
    }
    const bullet = BULLET.exec(line)
    const numbered = bullet ? null : NUMBERED.exec(line)
    const item = bullet ?? numbered
    if (item) {
      endParagraph()
      const items: Inline[][] = []
      const marks: ListMark[] = []
      const indents: number[] = []
      let entry: string | null = item[1] ?? ''
      let indent = 0
      let ordered = bullet === null
      while (entry !== null) {
        let text = entry
        // An indented line after a list entry continues it, unless it is itself a nested entry.
        while (i + 1 < lines.length && /^\s{2,}\S/.test(lines[i + 1] ?? '') && !NESTED_ITEM.test(lines[i + 1] ?? '') && !BULLET.test(lines[i + 1] ?? '') && !NUMBERED.test(lines[i + 1] ?? '')) {
          i += 1
          text += `\n${(lines[i] ?? '').trim()}`
        }
        while (indents.length > 0 && (indents[indents.length - 1] ?? 0) >= indent) indents.pop()
        const task = TASK.exec(text)
        indents.push(indent)
        marks.push({ level: Math.min(indents.length - 1, MAX_LIST_DEPTH), checked: task === null ? null : task[1] !== ' ', ...(ordered === (bullet === null) ? {} : { ordered }) })
        items.push([...parseInline(task === null ? text : text.slice(task[0].length))])
        // Blank lines between entries leave it one list: split, each numbered entry would count from 1 again.
        let after = i + 1
        while (after < lines.length && (lines[after] ?? '').trim() === '') after += 1
        const next = lines[after] ?? ''
        const nested = NESTED_ITEM.exec(next)
        const following: RegExpExecArray | null = nested ?? (bullet ? BULLET.exec(next) : NUMBERED.exec(next))
        if (following) {
          i = after
          // A bare entry at column 0-1 is a sibling of the first, whatever indent stack came before.
          indent = nested === null ? 0 : (nested[1]?.length ?? 0)
          entry = nested === null ? (following[1] ?? '') : (nested[2] ?? '')
          ordered = nested === null ? bullet === null : NUMBERED.test(next.trimStart())
        } else entry = null
      }
      const plain = marks.every((mark) => mark.level === 0 && mark.checked === null)
      const shape = plain ? {} : { marks }
      if (numbered === null) blocks.push({ kind: 'list', ordered: false, items, ...shape })
      // It counts from the number it was written with, so a list a code block cut in two carries on.
      else blocks.push({ kind: 'list', ordered: true, start: Number(FIRST_NUMBER.exec(line)?.[0] ?? 1), items, ...shape })
      continue
    }
    const quote = QUOTE.exec(line)
    if (quote) {
      endParagraph()
      const quoted = [quote[1] ?? '']
      while (i + 1 < lines.length && QUOTE.test(lines[i + 1] ?? '')) {
        i += 1
        quoted.push(QUOTE.exec(lines[i] ?? '')?.[1] ?? '')
      }
      blocks.push({ kind: 'quote', inlines: parseInline(quoted.join('\n')) })
      continue
    }
    paragraph.push(line)
  }
  endParagraph()
  return blocks
}

const MARKER_ONLY = /^\s{0,3}(?:[-*+]|\d{1,9}[.)]|#{1,6}|>)\s*$/
const PARTIAL_DELIMITER = /^\s*\|?[\s|:-]*$/
/** Between marks that would otherwise touch (`*` then `**` is `***`, which the reader pairs wrongly). */
const ZERO_WIDTH_SPACE = '\u200b'
const LINK_TARGET_OPEN = /\]\([^)\s]*$/

function fenceIsOpen(lines: readonly string[]): boolean {
  let marker: string | null = null
  for (const line of lines) {
    if (marker === null) marker = FENCE.exec(line)?.[1] ?? null
    else if (new RegExp(`^\\s{0,3}${marker.charAt(0)}{${String(marker.length)},}\\s*$`).test(line)) marker = null
  }
  return marker !== null
}

/** The lines, less a last line (or a header and its half-typed delimiter row) that a table or list is still arriving in. */
function withoutPartialBlock(lines: readonly string[]): readonly string[] {
  const last = lines.at(-1) ?? ''
  if (MARKER_ONLY.test(last)) return lines.slice(0, -1)
  let start = lines.length - 1
  while (start > 0 && (lines[start - 1] ?? '').trim() !== '') start -= 1
  const block = lines.slice(start)
  const inTable = block.some((line, at) => startsTable(line, block[at + 1]))
  if (inTable) return lines
  const above = block.at(-TABLE_HEAD_LINES)
  if (PARTIAL_DELIMITER.test(last) && /[|-]/.test(last) && above?.includes('|') === true) return lines.slice(0, -TABLE_HEAD_LINES)
  if (last.trimStart().startsWith('|')) return lines.slice(0, -1)
  return lines
}

/** The marks left open at the end of a paragraph, outermost first. */
function openMarks(paragraph: string): string[] {
  const open: string[] = []
  // A list marker at the start of a line is not emphasis.
  const text = paragraph.replace(/^(\s{0,3})[-*+](?=\s)/gm, '$1 ')
  let i = 0
  while (i < text.length) {
    const char = text.charAt(i)
    if (char === '\\') {
      i += ESCAPE_LENGTH
    } else if (char === '`') {
      let ticks = 1
      while (text.charAt(i + ticks) === '`') ticks += 1
      const fence = '`'.repeat(ticks)
      const end = text.indexOf(fence, i + ticks)
      if (end === -1) {
        open.push(fence)
        break
      }
      i = end + ticks
    } else if (char === '_' && isWordChar(text[i - 1])) {
      i += underscoresAt(text, i).length
    } else if (char === '~' && text.charAt(i + 1) === '~') {
      if (open.at(-1) === STRIKE) open.pop()
      else if (!/^\s/.test(text.slice(i + STRIKE.length))) open.push(STRIKE)
      i += STRIKE.length
    } else if (char === '*' || char === '_') {
      const mark = text.charAt(i + 1) === char ? char + char : char
      const next = text.charAt(i + mark.length)
      // A mark followed by a space cannot open emphasis (`2 * 3`); one with nothing after it yet is waiting for its text.
      if (open.at(-1) === mark) open.pop()
      else if (next === '' || !/\s/.test(next)) open.push(mark)
      i += mark.length
    } else {
      i += 1
    }
  }
  return open
}

/**
 * The text of a reply that is still arriving, made ready to read as markdown: the reader takes every
 * state of it as a finished document, so an opened `**` would show as two asterisks until its
 * closer came and then jump to bold. Here an opened bold, italic or code span, or a link whose
 * address is still arriving, reads as if it closed at the end; a mark with nothing after it yet is
 * left out; a table is held back until its delimiter row is complete for every header column; and a
 * last line that is only a list, quote or heading marker is held back. Inside an open code fence
 * nothing changes. A finished reply is never passed through this.
 */
export function streamingText(text: string): string {
  const lines = text.split('\n')
  if (fenceIsOpen(lines)) return text
  const held = withoutPartialBlock(lines).join('\n')
  const paragraphAt = held.lastIndexOf('\n\n') + 1
  const head = held.slice(0, paragraphAt)
  let tail = held.slice(paragraphAt)
  const open = openMarks(tail)
  for (let top = open.at(-1); top !== undefined && tail.trimEnd().endsWith(top); top = open.at(-1)) {
    tail = tail.trimEnd().slice(0, -top.length)
    open.pop()
  }
  if (LINK_TARGET_OPEN.test(tail)) tail += ')'
  if (open.length === 0) return head + tail
  const body = tail.trimEnd()
  const apart = /[*_`~]$/.test(body) ? ZERO_WIDTH_SPACE : ''
  return head + body + apart + open.reverse().join(ZERO_WIDTH_SPACE)
}


/** The marker shown before each entry of a list: a bullet, or a number counted within its own nesting level. */
export function listBullets(block: Extract<Block, { kind: 'list' }>): readonly string[] {
  const counts: number[] = []
  return block.items.map((_, index) => {
    const level = block.marks?.[index]?.level ?? 0
    counts.length = level + 1
    counts[level] = (counts[level] ?? (level === 0 ? (block.start ?? 1) : 1) - 1) + 1
    return (block.marks?.[index]?.ordered ?? block.ordered) ? `${String(counts[level])}.` : '\u2022'
  })
}
