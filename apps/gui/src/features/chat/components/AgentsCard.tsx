import { useContext } from 'react'
import type { SubagentEvent } from '../chatEvents'
import { dockHelpers, HelpersLiveContext } from '../helpersDock'
import { agentsSummary } from '../stepInfo'
import { HelperCounts, HelperRows, HelpersMarker } from './HelpersDock'

type AgentsCardProps = {
  agents: readonly SubagentEvent[]
  /** The chat row this is, so it can tell it is the one the dock above the message box follows. */
  rowKey?: string
  /** The message of the person's they were started for. */
  request?: string | null
}

/**
 * The sub agents a turn started. While any of them works, the dock above the message box follows them and this row is
 * one quiet line, "Started N sub agents · running below". Once they have all finished it becomes the record: the count,
 * how each ended, and a row each, always open, that unfolds to what it was asked and what it answered. A working one
 * shows the working icon, a finished one its done icon, a failed one its error mark.
 */
export function AgentsCard({ agents, rowKey, request = null }: AgentsCardProps) {
  const live = useContext(HelpersLiveContext)
  const helpers = dockHelpers(agents, [])
  if (rowKey !== undefined && live?.key === rowKey) return <HelpersMarker count={agents.length} onOpen={live.open} />
  return (
    <section className="mx-agents-record" role="group" aria-label={agentsSummary(agents)}>
      <div className="mx-agents-head">
        <span className="mx-agents-title">{helpers.length} {helpers.length === 1 ? 'sub agent' : 'sub agents'}</span>
        <HelperCounts helpers={helpers} />
        {request !== null && <span className="mx-agents-request" title={request}>{request}</span>}
      </div>
      <HelperRows helpers={helpers} />
    </section>
  )
}
