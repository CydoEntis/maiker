import { fireEvent, render, screen, within } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { PatchView } from './PatchView'

const PATCH = ['@@ -4,2 +4,2 @@', ' kept', '-old', '+new'].join('\n')

describe('a diff with the old beside the new', () => {
  it('numbers each side by its own file, and a comment names the line it was made on', async () => {
    const onSend = vi.fn(() => Promise.resolve())
    render(<PatchView split patch={PATCH} path="notes.txt" comments={{ path: 'notes.txt', agent: 'Claude', onSend, sent: [], onSent: () => undefined }} />)
    const diff = screen.getByLabelText('Diff, old beside new')

    expect(Array.from(diff.querySelectorAll('.mx-src-no')).map((no) => no.getAttribute('data-no'))).toEqual(['4', '4', '5', '5'])
    fireEvent.click(within(diff).getByText('old'))
    fireEvent.change(screen.getByLabelText('Comment on line 5'), { target: { value: 'why?' } })
    fireEvent.click(screen.getByRole('button', { name: 'Send to Claude' }))
    await vi.waitFor(() => { expect(onSend).toHaveBeenCalledWith('About notes.txt, line 5 (removed):\n> old\n\nwhy?') })
  })

  it('opens one comment box on an unchanged line, which stands on both sides', () => {
    render(<PatchView split patch={PATCH} path="notes.txt" comments={{ path: 'notes.txt', agent: 'Claude', onSend: () => Promise.resolve(), sent: [], onSent: () => undefined }} />)
    const [first] = screen.getAllByText('kept')
    if (first !== undefined) fireEvent.click(first)

    expect(screen.getAllByRole('textbox')).toHaveLength(1)
  })
})
