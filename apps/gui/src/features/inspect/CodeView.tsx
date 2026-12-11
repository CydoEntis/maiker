import { isTauri } from '@tauri-apps/api/core'
import { useEffect, useMemo, useRef, useState } from 'react'
import { HighlightedLine } from '@/components/HighlightedLine'
import { type HighlightedLines, highlightFile } from './api'

type Colored = { path: string; text: string; lines: HighlightedLines }

/** Past this many lines, a file is drawn in blocks, and only the blocks in or near view get numbers and colour. */
const WHOLE_MAX_LINES = 1000
const BLOCK_LINES = 200
/** `.mx-src`'s line height, for the room an undrawn block holds. */
const LINE_EM = 1.75
/** How far outside the view a block is already drawn in full, so scrolling does not outrun it. */
const NEAR_MARGIN = '1200px 0px'

/**
 * The file's lines as the shared highlighter colours them (the same grammars as the terminal app), or null until it
 * answers and where it has no grammar: the built-in per-line colouring stands in then, so a file is never drawn late.
 */
function useHighlighted(path: string, text: string, wanted: boolean): HighlightedLines {
  const [colored, setColored] = useState<Colored | null>(null)
  useEffect(() => {
    if (!wanted || !isTauri()) return undefined
    let current = true
    // Best effort: a failed answer leaves the built-in colouring in place, which is a complete drawing of the file.
    highlightFile(path, text).then((lines) => { if (current) setColored({ path, text, lines }) }, () => undefined)
    return () => { current = false }
  }, [path, text, wanted])
  return colored !== null && colored.path === path && colored.text === text ? colored.lines : null
}

function Spans({ spans }: { spans: NonNullable<HighlightedLines>[number] }) {
  return <>{spans.map((span, index) => (span.kind === 'plain' ? span.text : <span key={index} className={`tok-${span.kind}`}>{span.text}</span>))}</>
}

type LinesProps = { path: string; lines: readonly string[]; /** The number of the first one. */ first: number; colored: HighlightedLines; target?: number | undefined }

function Lines({ path, lines, first, colored, target }: LinesProps) {
  return lines.map((line, offset) => {
    const number = first + offset
    const spans = colored?.[number - 1]
    return (
      <span key={number} className={`mx-src-line${target === number ? ' is-target' : ''}`} data-file-line={number}>
        {/* Drawn by the stylesheet, so copying the file copies only its text. */}
        <i className="mx-src-no" data-no={number} aria-hidden="true" />
        <span className="mx-src-text">{spans ? <Spans spans={spans} /> : <HighlightedLine line={line} path={path} />}</span>
        {'\n'}
      </span>
    )
  })
}

/**
 * A stretch of a long file. Out of view it is its text and nothing else, one node instead of thousands, so it still
 * scrolls, copies and is found; near the view it becomes numbered, coloured lines.
 */
function Block(props: LinesProps) {
  const node = useRef<HTMLSpanElement>(null)
  const [near, setNear] = useState(() => typeof IntersectionObserver === 'undefined')
  const { lines, first, target } = props
  const holdsTarget = target !== undefined && target >= first && target < first + lines.length
  useEffect(() => {
    const block = node.current
    if (block === null || typeof IntersectionObserver === 'undefined') return undefined
    const watch = new IntersectionObserver(([entry]) => { if (entry !== undefined) setNear(entry.isIntersecting) }, { root: block.parentElement, rootMargin: NEAR_MARGIN })
    watch.observe(block)
    return () => { watch.disconnect() }
  }, [])
  return (
    <span ref={node} className="mx-src-block" style={{ containIntrinsicBlockSize: `auto ${String(lines.length * LINE_EM)}em` }}>
      {near || holdsTarget ? <Lines {...props} /> : <span className="mx-src-plain">{`${lines.join('\n')}\n`}</span>}
    </span>
  )
}

/** A text file, read-only: every line numbered and coloured by the theme's syntax roles. `target` is a line a link asked for. */
export function CodeView({ path, text, target }: { path: string; text: string; target?: number | undefined }) {
  const lines = useMemo(() => text.split('\n'), [text])
  const long = lines.length > WHOLE_MAX_LINES
  // A long file keeps the built-in colouring, which colours only what is drawn.
  const colored = useHighlighted(path, text, !long)
  const blocks = useMemo(() => Array.from({ length: Math.ceil(lines.length / BLOCK_LINES) }, (_, i) => lines.slice(i * BLOCK_LINES, (i + 1) * BLOCK_LINES)), [lines])
  useEffect(() => {
    if (target === undefined) return
    document.querySelector(`[data-file-line="${String(target)}"]`)?.scrollIntoView({ block: 'center' })
  }, [target, text])
  return (
    <pre className="mx-src" tabIndex={0} aria-label={`Text of ${path}`}>
      {long
        ? blocks.map((block, i) => <Block key={i} path={path} lines={block} first={i * BLOCK_LINES + 1} colored={colored} target={target} />)
        : <Lines path={path} lines={lines} first={1} colored={colored} target={target} />}
    </pre>
  )
}
