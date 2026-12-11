/**
 * GitHub lets people write HTML in with their Markdown (bots write mostly that). The reader draws Markdown only, so the
 * tags it meets are turned into their Markdown or dropped, and a `<details>` fold is kept as a fold. Nothing here is
 * ever drawn as HTML, and code is left exactly as written.
 */
export type GitHubPart = { kind: 'text'; text: string } | { kind: 'fold'; summary: string; open: boolean; parts: readonly GitHubPart[] }

const CODE = /```[\s\S]*?(?:```|$)|~~~[\s\S]*?(?:~~~|$)|`[^`\n]*`/g
const COMMENT = /<!--[\s\S]*?-->/g
const FOLD_EDGE = /(<details\b[^<>]*>|<\/details\s*>)/gi
const SUMMARY = /^\s*<summary\b[^<>]*>([\s\S]*?)<\/summary\s*>/i
/** Only tags GitHub is known to take are touched, so `Vec<String>` in a sentence stays. */
const OTHER_TAGS = /<\/?(?:p|div|span|sub|sup|br|hr|img|a|b|i|em|strong|code|pre|ul|ol|li|h[1-6]|table|thead|tbody|tr|td|th|blockquote|picture|source|kbd|center|font|video|summary|details|u|s|del|ins|small|dl|dt|dd)(?=[\s/>])[^<>]*>/gi
const ENTITIES: Readonly<Record<string, string>> = { '&lt;': '<', '&gt;': '>', '&quot;': '"', '&#39;': '\'', '&nbsp;': ' ', '&amp;': '&' }

function toMarkdown(html: string): string {
  return html
    .replace(/<a\b[^<>]*?\bhref\s*=\s*["']([^"'<>\s]+)["'][^<>]*>([\s\S]*?)<\/a\s*>/gi, (_, href: string, words: string) => `[${words.replace(OTHER_TAGS, '').trim() || href}](${href})`)
    .replace(/<img\b[^<>]*?\balt\s*=\s*["']([^"'<>]*)["'][^<>]*>/gi, '$1')
    .replace(/<h([1-6])\b[^<>]*>/gi, (_, level: string) => `\n${'#'.repeat(Number(level))} `)
    .replace(/<li\b[^<>]*>\s*/gi, '\n- ')
    .replace(/<\/?(?:b|strong)\s*>/gi, '**')
    .replace(/<\/?(?:code|kbd)\s*>/gi, '`')
    .replace(/<(?:br|hr)\s*\/?>|<\/(?:p|div|h[1-6]|tr|ul|ol|table|blockquote)\s*>/gi, '\n')
    .replace(/<\/t[dh]\s*>/gi, ' ')
    .replace(OTHER_TAGS, '')
    .replace(/&(?:lt|gt|quot|#39|nbsp|amp);/g, (entity) => ENTITIES[entity] ?? entity)
}

export function githubParts(source: string): readonly GitHubPart[] {
  // Code is set aside while the tags are read, and put back into whichever part it was in.
  const code: string[] = []
  const held = source.replace(CODE, (found) => `\u0000${String(code.push(found) - 1)}\u0000`).replace(COMMENT, '')
  // eslint-disable-next-line no-control-regex
  const restore = (text: string) => text.replace(/\u0000(\d+)\u0000/g, (_, at: string) => code[Number(at)] ?? '')

  type Fold = { open: boolean; parts: GitHubPart[]; summary: string }
  const root: Fold = { open: true, parts: [], summary: '' }
  const folds: Fold[] = [root]
  let fresh = false
  for (const piece of held.split(FOLD_EDGE)) {
    const inside = folds[folds.length - 1] ?? root
    if (/^<details\b/i.test(piece)) {
      const fold: Fold = { open: /\sopen\b/i.test(piece), parts: [], summary: 'Details' }
      folds.push(fold)
      fresh = true
      continue
    }
    if (/^<\/details/i.test(piece)) {
      if (folds.length > 1) {
        const done = folds.pop() ?? root
        folds[folds.length - 1]?.parts.push({ kind: 'fold', summary: done.summary, open: done.open, parts: done.parts })
      }
      fresh = false
      continue
    }
    let body = piece
    const summary = fresh ? SUMMARY.exec(body) : null
    if (summary !== null) {
      inside.summary = restore(toMarkdown(summary[1] ?? '')).replace(/\[([^\]]*)\]\([^)]*\)|\*\*|`/g, '$1').trim() || 'Details'
      body = body.slice(summary[0].length)
    }
    fresh = false
    const text = restore(toMarkdown(body)).replace(/\n{3,}/g, '\n\n').trim()
    if (text !== '') inside.parts.push({ kind: 'text', text })
  }
  // A fold nobody closed still shows what it holds.
  while (folds.length > 1) {
    const done = folds.pop() ?? root
    folds[folds.length - 1]?.parts.push({ kind: 'fold', summary: done.summary, open: done.open, parts: done.parts })
  }
  return root.parts
}
