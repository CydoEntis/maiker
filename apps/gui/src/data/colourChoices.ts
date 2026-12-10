import { useSyncExternalStore } from 'react'

const STORAGE_KEY = 'maiker.gui.colours.v1'

/** The colours given out on their own: `--proj-1` to this. Never red or orange, which read as something wrong. */
export const AUTOMATIC_COLOURS = 10

/** What can be picked for a project or a machine, by the name of its CSS variable (`--proj-…`) and what the menu calls it. */
export const PICKABLE_COLOURS = [
  ['red', 'Red'], ['orange', 'Orange'], ['8', 'Lime'], ['5', 'Green'], ['1', 'Teal'], ['6', 'Cyan'], ['2', 'Blue'], ['4', 'Purple'], ['7', 'Magenta'], ['3', 'Pink'], ['9', 'Tan'], ['10', 'Slate'],
] as const

/** A colour somebody picked, or `none` for one kept plain. Absent means automatic. */
export type ColourChoice = (typeof PICKABLE_COLOURS)[number][0] | 'none'

export type ColourChoices = Readonly<Record<string, ColourChoice>>

export const projectColourKey = (project: string): string => `project:${project}`
export const machineColourKey = (machine: string): string => `machine:${machine.toLowerCase()}`

const isChoice = (value: unknown): value is ColourChoice => value === 'none' || PICKABLE_COLOURS.some(([id]) => id === value)

function read(): ColourChoices {
  try {
    const value: unknown = JSON.parse(localStorage.getItem(STORAGE_KEY) ?? '{}')
    if (typeof value !== 'object' || value === null || Array.isArray(value)) return {}
    return Object.fromEntries(Object.entries(value).filter((entry): entry is [string, ColourChoice] => isChoice(entry[1])))
  } catch (error) {
    console.warn('Ignoring invalid Maiker colours', error)
    return {}
  }
}

let choices = read()
const listeners = new Set<() => void>()

export const colourChoice = (key: string): ColourChoice | undefined => choices[key]

/** Gives `key` a colour, or with `null` goes back to the automatic one. */
export function chooseColour(key: string, choice: ColourChoice | null): void {
  const rest = Object.fromEntries(Object.entries(choices).filter(([other]) => other !== key))
  choices = choice === null ? rest : { ...rest, [key]: choice }
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(choices))
  } catch (error) {
    console.warn('Could not keep the colours', error)
  }
  for (const listener of listeners) listener()
}

function subscribe(listener: () => void): () => void {
  listeners.add(listener)
  return () => { listeners.delete(listener) }
}

/** Draws the caller again when a colour is picked. */
export function useColourChoices(): ColourChoices {
  return useSyncExternalStore(subscribe, () => choices)
}
