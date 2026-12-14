import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { StatusIcon, markName, markOf, type StatusIconKind } from './status-icon'
import { StatusMarkStyleContext } from './statusMarkStyle'

describe('the status-to-mark model', () => {
  it('draws only four states: a stopped agent, one held by its plan limit and an unknown one are idle', () => {
    const statuses: readonly StatusIconKind[] = ['needs', 'working', 'done', 'idle', 'error', 'limited', 'unknown']
    expect(statuses.map(markOf)).toEqual(['needs', 'working', 'done', 'idle', 'idle', 'idle', 'idle'])
  })

  it('names every mark but idle, which has none', () => {
    expect(markName('needs')).not.toBeNull()
    expect(markName('working')).not.toBeNull()
    expect(markName('done')).not.toBeNull()
    expect(new Set([markName('needs'), markName('working'), markName('done')]).size).toBe(3)
    expect(markName('idle')).toBeNull()
    expect(markName('unknown')).toBeNull()
  })
})

describe('StatusIcon', () => {
  it.each(['needs', 'working', 'done'] as const)('draws %s as one image named for the state', (status) => {
    render(<StatusIcon status={status} named />)
    expect(screen.getByRole('img', { name: markName(status) ?? '' })).toBeInTheDocument()
  })

  it.each(['idle', 'unknown', 'error', 'limited'] as const)('draws nothing at all for %s', (status) => {
    const { container } = render(<StatusIcon status={status} named />)
    expect(container).toBeEmptyDOMElement()
  })

  it('draws idle as an empty ring in a row that asks for it (`resting`), and a dim dot in the dots style', () => {
    const { container, rerender } = render(<StatusIcon status="idle" resting named />)
    expect(screen.getByRole('img', { name: 'Idle' })).toBeInTheDocument()
    expect(container.querySelector('.mx-status-ring')).not.toBeNull()
    expect(container.querySelector('.mx-status-ring path')).toBeNull()
    rerender(<StatusMarkStyleContext.Provider value="dots"><StatusIcon status="limited" resting /></StatusMarkStyleContext.Provider>)
    expect(container.querySelector('.mx-status-ring')).toBeNull()
    expect(container.querySelector('.is-resting .mx-status-dot')).not.toBeNull()
  })

  it('draws a still half-lit ring for a session paused on background work, in either style, but never over working or needs you', () => {
    const { container, rerender } = render(<StatusIcon status="done" waiting named />)
    expect(screen.getByRole('img', { name: 'Waiting on a background task' })).toBeInTheDocument()
    expect(container.querySelector('.mx-status-ring path')).not.toBeNull()
    rerender(<StatusMarkStyleContext.Provider value="dots"><StatusIcon status="idle" waiting /></StatusMarkStyleContext.Provider>)
    expect(container.querySelector('.mx-status-ring path')).not.toBeNull()
    rerender(<StatusIcon status="working" waiting named />)
    expect(container.querySelector('.mx-status-ring path')).toBeNull()
    rerender(<StatusIcon status="needs" waiting named />)
    expect(container.querySelector('.mx-status-ring path')).toBeNull()
  })

  it('is decoration unless asked for a name, so it adds nothing to the name of a row that already says its status', () => {
    render(<button type="button" aria-label="Fix the cart total, needs you"><StatusIcon status="needs" /></button>)
    expect(screen.queryByRole('img')).not.toBeInTheDocument()
  })
})

describe('the status mark styles', () => {
  it('draws the icons unless the window picked dots, and both name the same state', () => {
    const { container, rerender } = render(<StatusIcon status="working" named />)
    expect(container.querySelector('.mx-status-light')).not.toBeNull()
    rerender(<StatusMarkStyleContext.Provider value="dots"><StatusIcon status="working" named /></StatusMarkStyleContext.Provider>)
    expect(container.querySelector('.mx-status-light')).toBeNull()
    expect(container.querySelector('.mx-status-dot')).not.toBeNull()
    expect(screen.getByRole('img', { name: 'Working' })).toHaveAttribute('data-style', 'dots')
  })
})
