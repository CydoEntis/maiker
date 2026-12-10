import { chooseColour, colourChoice, PICKABLE_COLOURS, type ColourChoice } from '@/data/colourChoices'
import type { MenuItem } from './MenuPopup'

const swatch = (colour: string | null) => <span className={`mx-colour-dot${colour === null ? ' is-none' : ''}`} style={colour === null ? undefined : { background: colour }} />

/** The Colour row of a project's or a machine's menu: automatic, none, or one picked. `key` is from `data/colourChoices`. */
export function colourMenuEntry(key: string): MenuItem {
  const now = colourChoice(key)
  const item = (label: string, choice: ColourChoice | null, colour: string | null): MenuItem => ({
    label,
    icon: swatch(colour),
    ...((choice ?? undefined) === now ? { hint: '✓' } : {}),
    run: () => { chooseColour(key, choice) },
  })
  return {
    label: 'Colour',
    items: [item('Automatic', null, null), item('None', 'none', null), ...PICKABLE_COLOURS.map(([id, label]) => item(label, id, `var(--proj-${id})`))],
  }
}
