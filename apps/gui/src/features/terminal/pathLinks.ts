export type PathLink = { start: number; end: number; path: string; line?: number }

// A run of path characters, optionally followed by :line (and :column, which is ignored).
const CANDIDATE = /(?:[A-Za-z]:[\\/])?[\w@+~.\\/-]+(?::(\d+))?(?::\d+)?/g
const EXTENSION = /\.[A-Za-z][A-Za-z0-9]{0,7}$/
// What a URL's path part follows: `https:` right before the `//`.
const AFTER_SCHEME = /[A-Za-z][A-Za-z0-9+.-]*:$/
const MIN_STEM = 2
/** The endings a bare name must have to be read as a site and not a file: the common ones, so `main.rs` or `notes.md` never is. */
const SITE_ENDINGS = 'com|org|net|io|dev|ai|app|co|gov|edu'
const BARE_DOMAIN = new RegExp(`^(?:[A-Za-z0-9-]+\\.)+(?:${SITE_ENDINGS})$`, 'i')
// An address with its scheme, or a bare site name with an optional path, not part of an email or a longer path.
const WEB = new RegExp(`https?://[^\\s<>"'\`]+|(?<![\\w@./-])(?:[A-Za-z0-9-]+\\.)+(?:${SITE_ENDINGS})(?:/[^\\s<>"'\`]*)?(?![\\w-])`, 'gi')

export type WebLink = { start: number; end: number; url: string }

/**
 * Web addresses in one line of terminal output: `https://example.com/a?b=1`, and a bare site name such as
 * `app.hubspot.com`, which is opened as `https://`. Punctuation that ends the sentence is left out.
 */
export function findWebLinks(text: string): WebLink[] {
  const links: WebLink[] = []
  for (const match of text.matchAll(WEB)) {
    const shown = match[0].replace(/[.,;:!?)\]]+$/, '')
    if (shown === '') continue
    links.push({ start: match.index, end: match.index + shown.length, url: /^https?:\/\//i.test(shown) ? shown : `https://${shown}` })
  }
  return links
}

type PathTarget = { path: string; line?: number }

const FILE_URL = /file:\/\/[^\s<>"'`]+/gi
// What closes a sentence or a bracket around an address, and is not part of it.
const TRAILING = /[.,;:!?)\]}]+$/
const LINE_SUFFIX = /(?::(\d+)(?::\d+)?|#L(\d+)(?:-L?\d+)?)$/
const MARKDOWN_END = /\.(?:md|markdown|mdx)$/i
/** How a path with spaces must begin where only its surroundings say it is one: rooted, under home, `./`, or `file:`. */
const ANCHORED = /^(?:file:\/\/|~[\\/]|\.{1,2}[\\/]|[\\/]|[A-Za-z]:[\\/])/i
/** A markdown link's target, which is a path whatever it begins with: `](My Notes/plan.md)`, `](<a b.md>)`. */
const LINK_TARGET = /\]\(<?([^()<>]+?)>?\)/g
const ENCLOSED = [/"([^"]+)"/g, /(?<!\w)'([^']+)'(?!\w)/g, /`([^`]+)`/g, /<([^<>]+)>/g, /\(([^()]+)\)/g]
/** A line that is nothing but one full path, after any list mark or tree line an agent draws before it. */
const WHOLE_LINE = /^([\s>*•●⎿│└├-]*)((?:~[\\/]|\/|[A-Za-z]:[\\/]).*?\.(?:md|markdown|mdx)(?::\d+)?)\s*$/i

function withLine(path: string, line: number | undefined): PathTarget {
  return line === undefined ? { path } : { path, line }
}

function splitLine(text: string): PathTarget {
  const suffix = LINE_SUFFIX.exec(text)
  if (suffix === null) return { path: text }
  return withLine(text.slice(0, suffix.index), Number(suffix[1] ?? suffix[2]))
}

/**
 * The file a `file:` address names on this computer, or null: another host's file is not here. `#L12` or `:12` at
 * its end is the line.
 */
export function pathOfFileUrl(url: string): PathTarget | null {
  const parts = /^file:\/\/([^/?#]*)(\/[^?#]*)(?:\?[^#]*)?(#.*)?$/i.exec(url)
  const host = parts?.[1]?.toLowerCase()
  if (parts === null || (host !== '' && host !== 'localhost')) return null
  const target = splitLine(`${parts[2] ?? ''}${parts[3] ?? ''}`)
  try {
    // A fragment that is not a line number names a heading, not part of the file's name.
    const path = decodeURIComponent(target.path.split('#')[0] ?? '').replace(/^\/(?=[A-Za-z]:)/, '')
    return withLine(path, target.line)
  } catch {
    return null
  }
}

/** What an OSC 8 hyperlink's address leads to: a web page, a file of this computer, or nothing that is opened. */
export function hyperlinkTarget(uri: string): { url: string } | PathTarget | null {
  if (/^https?:\/\//i.test(uri)) return { url: uri }
  if (/^file:/i.test(uri)) return pathOfFileUrl(uri)
  const target = splitLine(uri)
  // Two letters before a colon are a scheme; one is a Windows drive.
  if (/^[a-z][a-z0-9+.-]+:/i.test(target.path)) return null
  return MARKDOWN_END.test(target.path) ? target : null
}

/** `inner`, found at `start`, as a link to a Markdown file whose name may hold spaces. */
function spacedLink(inner: string, start: number): PathLink | null {
  const target = /^file:/i.test(inner) ? pathOfFileUrl(inner) : splitLine(inner)
  if (target === null || !MARKDOWN_END.test(target.path)) return null
  return { start, end: start + inner.length, ...target }
}

/**
 * Links the word-by-word search cannot see: `file:` addresses, and Markdown files with spaces in their path, told
 * apart from prose by what encloses them (a link's brackets, quotes, parentheses) or by being the whole line.
 */
function findEnclosedLinks(text: string): PathLink[] {
  const found: PathLink[] = []
  const add = (link: PathLink | null) => {
    if (link !== null && !found.some((other) => link.start < other.end && other.start < link.end)) found.push(link)
  }
  for (const match of text.matchAll(LINK_TARGET)) {
    const inner = match[1] ?? ''
    if (inner.includes(' ') && !/^(?!file:)[a-z][a-z0-9+.-]+:/i.test(inner)) add(spacedLink(inner, match.index + match[0].indexOf(inner)))
  }
  for (const pattern of ENCLOSED) {
    for (const match of text.matchAll(pattern)) {
      const inner = match[1] ?? ''
      // A second root inside means a command such as `cat /tmp/a.md`, not one name.
      if (inner.includes(' ') && ANCHORED.test(inner) && !/ [~/]/.test(inner)) add(spacedLink(inner, match.index + 1))
    }
  }
  const line = WHOLE_LINE.exec(text)
  const alone = line?.[2] ?? ''
  if (alone.includes(' ') && !/ [~/-]/.test(alone)) add(spacedLink(alone, line?.[1]?.length ?? 0))
  for (const match of text.matchAll(FILE_URL)) {
    const shown = match[0].replace(TRAILING, '')
    const target = pathOfFileUrl(shown)
    if (target !== null) add({ start: match.index, end: match.index + shown.length, ...target })
  }
  return found
}

/**
 * Files named in one line of terminal output: `src/main.rs:42`, `./a/b.ts`, `C:\dev\x.md`, `file:///tmp/a.md`, and
 * `"~/My Notes/plan.md"`. A bare word needs an extension that starts with a letter, so versions, numbers and bare
 * words are left alone.
 */
export function findPathLinks(text: string): PathLink[] {
  const enclosed = findEnclosedLinks(text)
  const words = findWordLinks(text).filter((word) => !enclosed.some((link) => word.start < link.end && link.start < word.end))
  return [...enclosed, ...words].sort((a, b) => a.start - b.start)
}

function findWordLinks(text: string): PathLink[] {
  const links: PathLink[] = []
  for (const match of text.matchAll(CANDIDATE)) {
    const whole = match[0]
    const start = match.index
    if (whole.startsWith('//') && AFTER_SCHEME.test(text.slice(0, start))) continue
    const withoutLine = whole.replace(/(?::\d+){1,2}$/, '')
    const path = withoutLine.replace(/[.,;]+$/, '')
    if (!EXTENSION.test(path)) continue
    // `app.hubspot.com` ends like a file, but it is a site: `findWebLinks` offers it.
    if (BARE_DOMAIN.test(path)) continue
    const stem = path.split(/[\\/]/).at(-1) ?? ''
    if (stem.startsWith('.') && stem.indexOf('.', 1) < 0) continue
    // A bare "e.g" or "i.e" is prose; the same short name inside a folder is a file.
    if (stem === path && stem.slice(0, stem.lastIndexOf('.')).length < MIN_STEM) continue
    const line = match[1] === undefined ? undefined : Number(match[1])
    links.push({ start, end: start + path.length + (line === undefined ? 0 : whole.length - withoutLine.length), path, ...(line === undefined ? {} : { line }) })
  }
  return links
}
