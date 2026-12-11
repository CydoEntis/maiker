import { useState } from 'react'
import type { AgentUsage } from '@/features/usage/agentLimits'
import { UsageMeter } from '@/features/usage/UsageMeter'
import { UsagePopover } from '@/features/usage/UsagePopover'
import { AppIcon } from './glyphs'
import './usage-limits.css'

type Props = {
  /** One entry per agent that has reported a limit. */
  usages: readonly AgentUsage[]
  onOpenUsage: () => void
}

/**
 * Every limit of every agent (5-hour, weekly, and any other it reports), in a box of their own under each agent's name. A meter opens them all
 * with when each starts over. Nothing while no agent has reported one.
 */
export function UsageLimits({ usages, onOpenUsage }: Props) {
  const [open, setOpen] = useState(false)
  if (usages.length === 0) return null
  return (
    <UsagePopover usages={usages} open={open} onOpenChange={setOpen} onOpenAll={() => { setOpen(false); onOpenUsage() }}>
      <div className="mx-limits" role="group" aria-label="Usage limits">
        {usages.map((usage) => (
          <div key={usage.agent} className="mx-limits-agent" role="group" aria-label={usage.name}>
            <span className="mx-limits-name"><AppIcon process={usage.agent} size={14} />{usage.name}</span>
            {usage.items.map((item) => <UsageMeter key={item.window ?? item.label} item={item} graded openLabel="Show usage limits" onOpen={() => { setOpen(true) }} />)}
          </div>
        ))}
      </div>
    </UsagePopover>
  )
}
