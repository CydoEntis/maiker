import { describe, expect, it } from 'vitest'
import { type FileFacts, modeAskedBy, modesOffered, shownMode } from './documentEdit'

const file = (facts: Partial<FileFacts> = {}): FileFacts => ({ markdown: false, changed: false, readable: true, editable: false, ...facts })

describe('the modes a file offers', () => {
  it('offers only the modes that apply to the file', () => {
    expect(modesOffered(file())).toEqual(['file'])
    expect(modesOffered(file({ changed: true }))).toEqual(['changes', 'file'])
    expect(modesOffered(file({ markdown: true }))).toEqual(['preview', 'file'])
    expect(modesOffered(file({ markdown: true, changed: true }))).toEqual(['preview', 'changes', 'file'])
  })

  it('offers Edit last to a document that can be saved, and never opens in it unasked', () => {
    const editable = modesOffered(file({ markdown: true, editable: true }))
    expect(editable).toEqual(['preview', 'file', 'edit'])
    expect(shownMode(null, editable)).toBe('preview')
  })

  it('offers only the diff of a file whose text cannot be read from here: a deleted one, or another machine’s code', () => {
    expect(modesOffered(file({ changed: true, readable: false }))).toEqual(['changes'])
    expect(modesOffered(file({ readable: false }))).toEqual([])
  })
})

describe('the mode a file opens in', () => {
  const changedCode = modesOffered(file({ changed: true }))
  const changedDocument = modesOffered(file({ markdown: true, changed: true }))

  it('opens a file picked in Changes as its diff, and one picked in Files as itself, changed or not', () => {
    expect(shownMode(modeAskedBy('changes'), changedCode)).toBe('changes')
    expect(shownMode(modeAskedBy('files'), changedCode)).toBe('file')
    expect(shownMode(modeAskedBy('files', true), changedDocument)).toBe('preview')
  })

  it('opens the way last chosen for the file when it still offers it, else the first way to read it', () => {
    expect(shownMode('file', changedDocument)).toBe('file')
    expect(shownMode('preview', changedCode)).toBe('file')
    expect(shownMode('changes', modesOffered(file()))).toBe('file')
  })

  it('shows the diff when that is all there is', () => {
    expect(shownMode(null, modesOffered(file()))).toBe('file')
    expect(shownMode(null, modesOffered(file({ changed: true, readable: false })))).toBe('changes')
    expect(shownMode('file', [])).toBeNull()
  })
})
