import { describe, expect, it, vi } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { agentUsages } from '@/features/usage/agentLimits'
import { UsageLimits } from './UsageLimits'

const NOW = 1_000_000
const limit = (name: string, used: number) => ({ name, used, resetsAt: NOW + 86_400 })
const usages = agentUsages([
  { process: 'claude', limits: [limit('5h', 30), limit('week', 75)] },
  { process: 'codex', limits: [limit('week', 95)] },
], { claude: 'pro' }, NOW)

function limits() {
  const props = { usages, onOpenUsage: vi.fn() }
  render(<UsageLimits {...props} />)
  return props
}

describe('UsageLimits', () => {
  it('shows every limit of every agent', () => {
    limits()
    expect(within(screen.getByRole('group', { name: 'Claude' })).getAllByRole('meter')).toHaveLength(2)
    expect(within(screen.getByRole('group', { name: 'Codex' })).getAllByRole('meter')).toHaveLength(1)
  })

  it('opens the usage popover from a meter, with when each starts over', async () => {
    const props = limits()
    await userEvent.click(within(screen.getByRole('group', { name: 'Codex' })).getByRole('button'))
    const popover = await screen.findByRole('dialog', { name: 'Usage limits' })
    expect(popover).toHaveTextContent('5-hour limit')
    await userEvent.click(screen.getByRole('button', { name: 'Usage & cost' }))
    expect(props.onOpenUsage).toHaveBeenCalled()
  })

  it('draws nothing while no agent has reported a limit', () => {
    const { container } = render(<UsageLimits usages={[]} onOpenUsage={vi.fn()} />)
    expect(container).toBeEmptyDOMElement()
  })
})
