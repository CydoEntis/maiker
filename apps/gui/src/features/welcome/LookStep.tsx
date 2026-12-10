import { useCallback, useEffect, useRef, type CSSProperties } from 'react'
import { Check, ChevronDown, ChevronLeft, ChevronRight } from 'lucide-react'
import { DropdownMenu, DropdownMenuContent, DropdownMenuItem, DropdownMenuTrigger } from '@/components/ui/dropdown-menu'
import { TERMINAL_FONT_SIZE_MAX, TERMINAL_FONT_SIZE_MIN, type SettingsPreferences } from '@/features/settings/preferences'
import { activeThemeName, findTheme, THEMES, type ThemeEntry } from '@/features/workspace/theme/themes'
import { BUNDLED_FONT_NAME, fontStackFor, SHIPPED_FAMILIES } from '@/lib/terminalFont'

/** The settings the first run lets a person see and change. */
export type Look = Pick<SettingsPreferences, 'themeMode' | 'darkTheme' | 'lightTheme' | 'terminalFontFamily' | 'terminalFontSize'>

/** How long after a scroll stops the card in the middle is taken as picked. */
const SETTLE_MS = 120
/** A scroll this soon after the strip moved itself is its own, not a swipe. */
const OWN_SCROLL_MS = 600
const PERCENT = 100

// eslint-disable-next-line @typescript-eslint/no-magic-numbers -- a half is a half
const HALF = 1 / 2
/** The middle of an element along the strip. */
const middleOf = (start: number, width: number): number => start + width * HALF

/** Every theme, the dark ones first. */
const ORDERED: readonly ThemeEntry[] = [...THEMES].sort((a, b) => Number(a.light) - Number(b.light))

const themeChoice = (theme: ThemeEntry): Partial<Look> => (theme.light ? { themeMode: 'light', lightTheme: theme.name } : { themeMode: 'dark', darkTheme: theme.name })

/** A small terminal drawn in a theme: the card is the preview. */
function Sample({ theme, font }: { theme: ThemeEntry; font: string }) {
  const { term, fg, muted, accent, ansiMag } = theme.tokens
  return (
    <span className="mx-onb-term" style={{ background: term, color: fg, fontFamily: font }} aria-hidden="true">
      <span><span style={{ color: muted }}>~/dev/maiker</span> <span style={{ color: ansiMag }}>›</span> claude</span>
      <span><span style={{ color: accent }}>●</span> What are we building today?</span>
      <span><span style={{ color: ansiMag }}>›</span> fix the <span style={{ color: accent }}>login</span> bug <i style={{ background: fg }} /></span>
      <span style={{ color: muted }}>✻ Thinking… 4s</span>
    </span>
  )
}

type Props = { look: Look; systemDark: boolean; portalContainer: HTMLElement | null; onLook: (patch: Partial<Look>) => void }

/** A strip of every theme with the picked one in the middle, then the terminal's font and size. */
export function LookStep({ look, systemDark, portalContainer, onLook }: Props) {
  const picked = Math.max(0, ORDERED.findIndex((theme) => theme.name === findTheme(activeThemeName(look, systemDark)).name))
  const family = look.terminalFontFamily === '' ? BUNDLED_FONT_NAME : look.terminalFontFamily
  const font = fontStackFor(family)
  // A font chosen in Settings stays on the list.
  const families: readonly string[] = SHIPPED_FAMILIES.some((name) => name === family) ? SHIPPED_FAMILIES : [...SHIPPED_FAMILIES, family]
  const strip = useRef<HTMLDivElement>(null)
  const movedAt = useRef(0)
  const settle = useRef<number | undefined>(undefined)
  const shown = useRef(false)

  const centre = useCallback((index: number, behavior: ScrollBehavior) => {
    const box = strip.current
    const card = box?.children[index]
    if (!box || !(card instanceof HTMLElement)) return
    movedAt.current = Date.now()
    box.scrollTo({ left: middleOf(card.offsetLeft, card.clientWidth) - middleOf(0, box.clientWidth), behavior })
  }, [])

  const pick = useCallback((index: number) => {
    const theme = ORDERED[(index + ORDERED.length) % ORDERED.length]
    if (theme === undefined) return
    onLook(themeChoice(theme))
    centre(ORDERED.indexOf(theme), 'smooth')
  }, [onLook, centre])

  // The step opens on the theme in use, without gliding to it.
  useEffect(() => {
    if (shown.current) return
    shown.current = true
    centre(picked, 'auto')
  }, [picked, centre])
  useEffect(() => () => { window.clearTimeout(settle.current) }, [])

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key !== 'ArrowLeft' && event.key !== 'ArrowRight') return
      // On the slider and in the font menu the arrows are theirs.
      if (event.target instanceof Element && event.target.closest('input, [role="menu"]') !== null) return
      event.preventDefault()
      pick(picked + (event.key === 'ArrowRight' ? 1 : -1))
    }
    document.addEventListener('keydown', onKey)
    return () => { document.removeEventListener('keydown', onKey) }
  }, [pick, picked])

  // A swipe picks whichever card comes to rest in the middle.
  const onScroll = () => {
    window.clearTimeout(settle.current)
    settle.current = window.setTimeout(() => {
      const box = strip.current
      if (!box || Date.now() - movedAt.current < OWN_SCROLL_MS) return
      const middle = middleOf(box.scrollLeft, box.clientWidth)
      const distance = (card: Element) => (card instanceof HTMLElement ? Math.abs(middleOf(card.offsetLeft, card.clientWidth) - middle) : Infinity)
      const cards = Array.from(box.children)
      const nearest = cards.reduce((best, card, index) => (distance(card) < distance(cards[best] ?? card) ? index : best), 0)
      const theme = ORDERED[nearest]
      if (theme !== undefined) onLook(themeChoice(theme))
    }, SETTLE_MS)
  }

  const size = look.terminalFontSize
  const filled = ((size - TERMINAL_FONT_SIZE_MIN) / (TERMINAL_FONT_SIZE_MAX - TERMINAL_FONT_SIZE_MIN)) * PERCENT
  return (
    <>
      <div className="mx-onb-carousel" style={{ '--fs': `${String(size)}px` } as CSSProperties}>
        <div ref={strip} className="mx-onb-strip" role="group" aria-label="Themes" onScroll={onScroll}>
          {ORDERED.map((theme, index) => (
            <button key={theme.name} type="button" className="mx-onb-slide" aria-pressed={index === picked} aria-label={theme.name} onClick={() => { pick(index) }}>
              <Sample theme={theme} font={font} />
              <span className="mx-onb-caption"><b>{theme.name}</b>{theme.light ? 'Light' : 'Dark'}</span>
            </button>
          ))}
        </div>
        <button type="button" className="mx-onb-nav is-prev" aria-label="Previous theme" onClick={() => { pick(picked - 1) }}><ChevronLeft size={15} aria-hidden="true" /></button>
        <button type="button" className="mx-onb-nav is-next" aria-label="Next theme" onClick={() => { pick(picked + 1) }}><ChevronRight size={15} aria-hidden="true" /></button>
        <div className="mx-onb-counter">{`${String(picked + 1)} / ${String(ORDERED.length)} · ← → to browse`}</div>
      </div>
      <div className="mx-onb-type">
        <DropdownMenu>
          <DropdownMenuTrigger asChild>
            <button type="button" className="mx-onb-field mx-onb-font" aria-label={`Terminal font: ${family}`} style={{ fontFamily: font }}>
              <span aria-hidden="true">Aa</span>
              <span className="min-w-0 flex-1 truncate text-left">{family}</span>
              <ChevronDown size={13} aria-hidden="true" />
            </button>
          </DropdownMenuTrigger>
          <DropdownMenuContent side="top" align="start" className="w-[220px]" container={portalContainer} aria-label="Fonts">
            {families.map((name) => (
              <DropdownMenuItem key={name} style={{ fontFamily: fontStackFor(name) }} onSelect={() => { onLook({ terminalFontFamily: name === BUNDLED_FONT_NAME ? '' : name }) }}>
                <span className="flex-1">{name}</span>
                {name === family && <Check size={13} aria-label="Chosen" />}
              </DropdownMenuItem>
            ))}
          </DropdownMenuContent>
        </DropdownMenu>
        <label className="mx-onb-field mx-onb-size">
          Size
          <input type="range" data-bare className="mx-onb-range" min={TERMINAL_FONT_SIZE_MIN} max={TERMINAL_FONT_SIZE_MAX} step={1} value={size} aria-valuetext={`${String(size)} pixels`} style={{ '--filled': `${String(filled)}%` } as CSSProperties} onChange={(event) => { onLook({ terminalFontSize: Number(event.target.value) }) }} />
          <span aria-hidden="true">{`${String(size)}px`}</span>
        </label>
      </div>
    </>
  )
}
