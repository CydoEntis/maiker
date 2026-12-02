import { act, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ReducedMotionContext } from '@/features/workspace/components/motion'
import { QueuedMessages } from './QueuedMessages'

const NOTHING = () => undefined
const TWO = [{ id: 1, text: 'first' }, { id: 2, text: 'second' }]

function queue(items: typeof TWO, props: { open?: boolean; onSendNow?: (id: number) => void } = {}) {
  return <QueuedMessages agent="claude" queue={items} open={props.open ?? false} onOpenChange={NOTHING} onRead={NOTHING} helpersOpen={false} onRemove={NOTHING} onEdit={NOTHING} onSendNow={props.onSendNow ?? NOTHING} onMoveUp={NOTHING} onClear={NOTHING} />
}

afterEach(() => { vi.useRealTimers() })

describe('QueuedMessages', () => {
  it('puts Send now at the right of each message, without opening it, naming the message it sends', async () => {
    const onSendNow = vi.fn()
    render(queue(TWO, { open: true, onSendNow }))
    const rows = within(screen.getByRole('list', { name: /Queue/ })).getAllByRole('listitem')
    for (const [index, row] of rows.entries()) {
      const buttons = within(row).getAllByRole('button')
      expect(buttons.at(-1)).toHaveAccessibleName('Send now')
      expect(buttons.at(-1)).toHaveAccessibleDescription(TWO[index]?.text ?? '')
    }
    await userEvent.click(within(rows[1] as HTMLElement).getByRole('button', { name: 'Send now' }))
    expect(onSendNow).toHaveBeenCalledWith(2)
  })

  it('offers Send now on the first message of the folded stack', () => {
    render(queue(TWO))
    expect(screen.getByRole('button', { name: 'Send now' })).toHaveAccessibleDescription('first')
  })

  it('lets a message that left slide out, out of reach, then takes it away', () => {
    vi.useFakeTimers()
    const three = [...TWO, { id: 3, text: 'third' }]
    const { rerender } = render(queue(three, { open: true }))
    rerender(queue(three.slice(1), { open: true }))
    const gone = screen.getByText('first').closest('li')
    expect(gone).toHaveClass('is-leaving')
    expect(gone).toHaveAttribute('inert')
    act(() => { vi.advanceTimersByTime(1000) })
    expect(screen.queryByText('first')).not.toBeInTheDocument()

    rerender(queue(three.slice(2), { open: true }))
    rerender(queue([], { open: true }))
    expect(screen.getByText('third').closest('.mx-dock-queue')).toHaveClass('is-leaving')
    act(() => { vi.advanceTimersByTime(1000) })
    expect(screen.queryByText('third')).not.toBeInTheDocument()
  })

  it('takes a message away at once when motion is reduced', () => {
    const shown = (items: typeof TWO) => <ReducedMotionContext.Provider value>{queue(items, { open: true })}</ReducedMotionContext.Provider>
    const { rerender } = render(shown(TWO))
    rerender(shown(TWO.slice(1)))
    expect(screen.queryByText('first')).not.toBeInTheDocument()
  })
})
