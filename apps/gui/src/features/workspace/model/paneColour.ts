import { colourChoice, machineColourKey, projectColourKey } from '@/data/colourChoices'
import type { SessionView } from './session'
import { machineColor, projectColor, projectOf } from './sidebar'

/** What a pane's colour tells apart: nothing, its project, or the machine it runs on. */
export const PANE_COLOUR_CHOICES = ['off', 'project', 'machine'] as const
export type PaneColourBy = (typeof PANE_COLOUR_CHOICES)[number]

/**
 * The colour a session's panes are edged and tinted in, the same one its project badge or machine tag has in the
 * sidebar; null for a plain pane. By machine, this computer stays plain, so only what runs elsewhere stands out.
 */
export function paneColour(session: SessionView, by: PaneColourBy): string | null {
  if (by === 'project') {
    const project = projectOf(session)
    return colourChoice(projectColourKey(project)) === 'none' ? null : projectColor(project)
  }
  if (by === 'machine' && session.machineName !== null) {
    return colourChoice(machineColourKey(session.machineName)) === 'none' ? null : machineColor(session.machineName)
  }
  return null
}

/** The class and style a pane takes for its colour. */
export function paneColourProps(colour: string | null, tinted: boolean): { className: string; style: Record<string, string> | undefined } {
  if (colour === null) return { className: '', style: undefined }
  return { className: ` is-coloured${tinted ? ' is-tinted' : ''}`, style: { '--pane-colour': colour } }
}

/** How strong a project's colour is on the edge of the pane with the keys. */
const FOCUS_EDGE_PERCENT = 60

/**
 * The style a pane takes for its colour, with the edge it wears while it has the keys: its project's colour at 60%, so
 * the focused pane says which project you are typing into. A project set to no colour keeps the neutral edge.
 */
export function paneStyle(session: SessionView, colour: string | null, tinted: boolean): { className: string; style: Record<string, string> | undefined } {
  const coloured = paneColourProps(colour, tinted)
  const project = paneColour(session, 'project')
  if (project === null) return coloured
  return { className: coloured.className, style: { ...coloured.style, '--pane-focus-edge': `color-mix(in srgb, ${project} ${String(FOCUS_EDGE_PERCENT)}%, transparent)` } }
}
