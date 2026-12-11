import { describe, expect, it, vi } from 'vitest'
import { render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { agentUsages, shownUsage } from '@/features/usage/agentLimits'
import { UsageLimits } from './UsageLimits'

const NOW = 1_000_000
const limit = (name: string, used: number) => ({ name, used, resetsAt: NOW + 86_400 })
const usages = agentUsages([
  { process: 'claude', limits: [limit('5h', 30), limit('week', 75)] },
  { process: 'codex', limits: [limit('week', 95)] },
], { claude: 'pro' }, NOW)

function limits(shown = usages[0]) {
  if (shown === undefined) throw new Error('no usage')
  const props = { usages, shown, onOpenUsage: vi.fn() }
  render(<UsageLimits {...props} />)
  return props
}

describe('UsageLimits', () => {
  it('shows every limit of the one agent it is given, with its plan and when each starts over', () => {
    limits()
    const card = screen.getByRole('group', { name: 'Usage limits of Claude' })
    expect(within(card).getAllByRole('meter')).toHaveLength(2)
    expect(card).toHaveTextContent('Pro')
    expect(card).toHaveTextContent('1d')
    expect(screen.queryByRole('group', { name: /Codex/ })).not.toBeInTheDocument()
  })

  it('opens the usage popover of every agent from a meter', async () => {
    const props = limits(usages[1])
    await userEvent.click(within(screen.getByRole('group', { name: 'Usage limits of Codex' })).getByRole('button'))
    const popover = await screen.findByRole('dialog', { name: 'Usage limits' })
    expect(popover).toHaveTextContent('5-hour limit')
    await userEvent.click(screen.getByRole('button', { name: 'Usage & cost' }))
    expect(props.onOpenUsage).toHaveBeenCalled()
  })

})

describe('the agent the usage card shows', () => {
  it('follows the session in focus, keeps its agent while a shell is in focus, and starts at the first', () => {
    expect(shownUsage(usages, 'codex', 'claude')?.agent).toBe('codex')
    expect(shownUsage(usages, 'shell', 'codex')?.agent).toBe('codex')
    expect(shownUsage(usages, null, null)?.agent).toBe('claude')
    expect(shownUsage([], 'claude', null)).toBeNull()
  })
})
