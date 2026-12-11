import { Button } from '@/components/ui/button'
import { Progress } from '@/components/ui/progress'
import { StatusIcon } from '@/components/ui/status-icon'
import { AppIcon } from '@/features/workspace/components/glyphs'
import { agentGroups, installableAgent, type AgentRow } from './setup'
import type { Installs, InstallState } from './useAgentInstalls'

/** What a row says after the agent's name: where its install is, why it failed, or what the agent is. */
function detailOf(row: AgentRow, state: InstallState | undefined): string {
  if (state?.phase === 'asking') return state.command === null ? 'Looking up the command…' : 'Installing runs this command:'
  if (state?.phase === 'waiting') return 'Waiting for the other install.'
  if (state?.phase === 'running') return 'Installing in the background. You can carry on.'
  if (state?.phase === 'failed') return state.reason
  return row.agent.detail
}

/** The agent's own mark, in a tile. */
function AgentIcon({ program, dimmed = false }: { program: string; dimmed?: boolean }) {
  return (
    <span aria-hidden="true" className="mx-onb-tile">
      <AppIcon process={program} size={22} dimmed={dimmed} />
    </span>
  )
}

const ROW_BUTTON = 'min-w-[74px]'

/** What is at the right of an agent that is not here: Install, then Run and Cancel under the command, then how far it is. */
function MissingActions({ row, state, installs }: { row: AgentRow; state: InstallState | undefined; installs: Installs }) {
  const { program, label } = row.agent
  const installable = installableAgent(program)
  if (installable === null) return <span className="flex-none text-xs text-(--dim)">Not installable here</span>
  if (state === undefined) return <Button size="sm" variant="ghost" className={ROW_BUTTON} aria-label={`Install ${label}`} onClick={() => { installs.ask(installable) }}>Install</Button>
  if (state.phase === 'failed') return <Button size="sm" variant="ghost" className={ROW_BUTTON} aria-label={`Try installing ${label} again`} onClick={() => { installs.ask(installable) }}>Try again</Button>
  if (state.phase === 'waiting') return <span className="flex-none text-xs text-(--dim)">Queued</span>
  if (state.phase === 'running') return <span className="flex-none font-(family-name:--mono) text-xs text-(--fg2)">{state.percent === null ? 'Installing' : `${String(Math.round(state.percent))}%`}</span>
  return (
    <span className="flex flex-none gap-1.5">
      <Button size="sm" variant="ghost" aria-label={`Cancel installing ${label}`} onClick={() => { installs.dismiss(program) }}>Cancel</Button>
      <Button size="sm" variant="ghost" disabled={state.command === null} aria-label={`Run the install of ${label}`} onClick={() => { installs.run(installable) }}>Run it</Button>
    </span>
  )
}

/** An agent that is not here: Install shows the command, Run it installs in place; one the app has no install for says so. */
function MissingRow({ row, state, installs }: { row: AgentRow; state: InstallState | undefined; installs: Installs }) {
  const command = state === undefined || state.phase === 'failed' ? null : state.command
  return (
    <li className="mx-onb-agent">
      <AgentIcon program={row.agent.program} dimmed />
      <span className="mx-onb-agent-text">
        <span className="flex-none text-[13.5px] font-semibold text-(--fg2)">{row.agent.label}</span>
        <span className="min-w-0 truncate text-xs text-(--dim)" {...(state?.phase === 'failed' ? { role: 'alert' } : {})}>{detailOf(row, state)}</span>
      </span>
      <MissingActions row={row} state={state} installs={installs} />
      {command !== null && <code className="mx-onb-agent-command">{command}</code>}
      {state?.phase === 'running' && <Progress className="mx-onb-agent-bar" label={`Installing ${row.agent.label}`} {...(state.percent === null ? {} : { value: state.percent })} />}
    </li>
  )
}

type Props = {
  /** Programs found on this computer; null while that is being read. */
  found: readonly string[] | null
  installs: Installs
}

/** The agents on this computer as tiles, and under them the ones that can be added. */
export function AgentsStep({ found, installs }: Props) {
  const groups = agentGroups(found, installs.done)
  if (groups === null) return <p role="status" className="mx-onb-line">Looking for agents…</p>
  return (
    <>
      {groups.installed.length > 0 && (
        <>
          <h3 id="mx-onb-installed" className="mx-onb-label">Ready to use</h3>
          <ul aria-labelledby="mx-onb-installed" className="mx-onb-tiles">
            {groups.installed.map((row) => (
              <li key={row.agent.program} className="mx-onb-card">
                <AgentIcon program={row.agent.program} />
                <span className="mx-onb-card-text">
                  <span className="truncate">{row.agent.label}</span>
                  <span className="mx-onb-vendor">{row.agent.vendor}</span>
                </span>
                <StatusIcon status="done" />
              </li>
            ))}
          </ul>
        </>
      )}
      {groups.missing.length > 0 && (
        <>
          <h3 id="mx-onb-missing" className="mx-onb-label">{groups.installed.length > 0 ? 'Add more' : 'No agent found yet. Install one:'}</h3>
          <ul aria-labelledby="mx-onb-missing" className="mx-onb-agents">
            {groups.missing.map((row) => <MissingRow key={row.agent.program} row={row} state={installs.states[row.agent.program]} installs={installs} />)}
          </ul>
        </>
      )}
    </>
  )
}
