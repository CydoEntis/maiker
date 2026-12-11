import { useState } from 'react'
import type { AgentUsage } from '@/features/usage/agentLimits'
import { UsageMeter } from '@/features/usage/UsageMeter'
import { UsagePopover } from '@/features/usage/UsagePopover'
import { AppIcon } from './glyphs'
import './usage-limits.css'

type Props = {
  /** One entry per agent that has reported a limit: the popover lists them all. */
  usages: readonly AgentUsage[]
  /** The agent the card shows. */
  shown: AgentUsage
  onOpenUsage: () => void
}

/** A plan as an account names it, capitalised (`max` is Max). */
const planWords = (plan: string): string => (plan === '' ? '' : `${plan.charAt(0).toUpperCase()}${plan.slice(1)}`)

/**
 * The usage card above the sidebar's foot: one agent's limits (5-hour, weekly and any other it reports), each a bar with
 * its figure and when it starts over. A meter opens every agent's limits.
 */
export function UsageLimits({ usages, shown, onOpenUsage }: Props) {
  const [open, setOpen] = useState(false)
  return (
    <UsagePopover usages={usages} open={open} onOpenChange={setOpen} onOpenAll={() => { setOpen(false); onOpenUsage() }}>
      <div className="mx-limits" role="group" aria-label={`Usage limits of ${shown.name}`}>
        <span className="mx-limits-name">
          <AppIcon process={shown.agent} size={14} />
          {shown.name}
          {shown.plan !== '' && <span className="mx-limits-plan">{planWords(shown.plan)}</span>}
        </span>
        {shown.items.map((item) => <UsageMeter key={item.window ?? item.label} item={item} graded showReset openLabel="Show usage limits" onOpen={() => { setOpen(true) }} />)}
      </div>
    </UsagePopover>
  )
}
