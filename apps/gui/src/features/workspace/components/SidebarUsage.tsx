import { useMemo, useState } from 'react'
import { useQuery } from '@tanstack/react-query'
import { loadAgentAuth } from '@/api/daemon'
import { useMinute } from '@/lib/clock'
import { agentUsages, shownUsage } from '@/features/usage/agentLimits'
import { useWorkspace } from '../workspaceContext'
import { UsageLimits } from './UsageLimits'

/** How long an agent's plan name is trusted before it is asked for again: a plan changes rarely, and asking runs the agent's own command. */
const MINUTE_MS = 60_000
const SECOND_MS = 1000
const PLAN_FRESH_MINUTES = 10
const PLAN_FRESH_MS = PLAN_FRESH_MINUTES * MINUTE_MS

/** The usage card: the limits of the focused session's agent, as the agents last reported them. Off in Settings › Appearance. */
export function SidebarUsage() {
  const { sessions, setSettingsSection, preferences, focusedSession } = useWorkspace()
  const [last, setLast] = useState<string | null>(null)
  const claudeReports = sessions.some((session) => session.process === 'claude' && session.limits.length > 0)
  // The plan decides which windows bind (Max has no 5-hour one); a failed read leaves the limits as the agent sent them.
  const claudeAuth = useQuery({ queryKey: ['agent-auth', 'claude'], queryFn: () => loadAgentAuth('claude'), enabled: claudeReports, staleTime: PLAN_FRESH_MS, retry: false })
  const claudePlan = claudeAuth.data?.plan ?? ''
  const minute = useMinute()
  const usages = useMemo(() => agentUsages(sessions, { claude: claudePlan }, minute / SECOND_MS), [sessions, claudePlan, minute])
  const shown = shownUsage(usages, focusedSession?.process ?? null, last)
  const shownAgent = shown?.agent ?? null
  // Remembered, so the card stays on its agent while a shell is in focus (set while rendering, as React allows for a component's own state).
  if (shownAgent !== null && shownAgent !== last) setLast(shownAgent)
  if (!preferences.statusBar || shown === null) return null
  return <UsageLimits usages={usages} shown={shown} onOpenUsage={() => { setSettingsSection('usage') }} />
}
