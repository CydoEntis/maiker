import { describe, expect, it } from 'vitest'
import { zoneAt } from './dragSession'

const box = { left: 100, top: 0, width: 400, height: 200 }

describe('where on a pane a drag is', () => {
  it.each([
    [110, 100, 'left'], [490, 100, 'right'], [300, 10, 'top'], [300, 190, 'bottom'], [300, 100, 'middle'],
  ])('at %d, %d is the %s', (x, y, zone) => {
    expect(zoneAt(box, x, y)).toBe(zone)
  })
})
