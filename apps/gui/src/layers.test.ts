/// <reference types="node" />
import { readFileSync } from 'node:fs'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const read = (path: string) => readFileSync(fileURLToPath(new URL(path, import.meta.url)), 'utf8')

const SHEETS = Object.keys(import.meta.glob('./**/*.css'))
/** Layers a question may be asked from: dialogs, scrims, palettes, menus, the onboarding and the window veil. */
const ASKS_FROM = /^\.(?:mx-resume|mx-resume-scrim|mx-dialog-scrim|mx-op-scrim|mx-settings-scrim|mx-onb|mx-onb-veil|mx-veil\.is-window|mx-ctx|mx-palette-scrim)\s*(?:,|\{)/
const Z_INDEX = /z-index:\s*(\d+)/

describe('layers', () => {
  // Bringing in a session running in herdr asked its question under the Bring in sessions dialog: Radix made that dialog
  // inert and nothing could be clicked.
  it('puts a question over every dialog, palette and menu it can be asked from', () => {
    const question = SHEETS.flatMap((path) => read(path).split('\n').filter((line) => line.startsWith('.mx-question-scrim')))
    const asked = Number(Z_INDEX.exec(question.join('\n'))?.[1])
    const under = SHEETS.flatMap((path) => read(path).split('\n').filter((line) => ASKS_FROM.test(line.trim())).flatMap((line) => {
      const z = Z_INDEX.exec(line)
      return z === null ? [] : [{ line: line.slice(0, 40), z: Number(z[1]) }]
    }))
    expect(under.length).toBeGreaterThan(3)
    expect(under.filter(({ z }) => z >= asked)).toEqual([])
  })
})
