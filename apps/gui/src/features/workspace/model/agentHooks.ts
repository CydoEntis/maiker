import { useEffect } from 'react'
import { agentsInstalled, connectAgent } from '@/api/daemon'

type Agent = Parameters<typeof connectAgent>[0]

const connecting = new Map<Agent, Promise<void>>()

/**
 * An agent's status hooks are connected once per run of the window (`maiker integrate` is idempotent, but it is a
 * process to start). A chat that starts waits for this, so it is asked ahead of time where the window can; a failure
 * is forgotten so the next start tries again.
 */
export function connectAgentOnce(agent: Agent): Promise<void> {
  const known = connecting.get(agent)
  if (known) return known
  const started = connectAgent(agent).catch((error: unknown) => {
    connecting.delete(agent)
    throw error
  })
  connecting.set(agent, started)
  return started
}

const CONNECTABLE: readonly Agent[] = ['claude', 'codex', 'gemini']

/**
 * Connects every installed agent as the window opens: one typed into a terminal reports its status only if its hooks
 * were there when it started.
 */
export function useConnectInstalledAgents(): void {
  useEffect(() => {
    void (async () => {
      try {
        const installed = await agentsInstalled()
        await Promise.all(CONNECTABLE.filter((agent) => installed.includes(agent)).map(connectAgentOnce))
      } catch (error) {
        console.warn('Could not connect the installed agents’ status hooks', error)
      }
    })()
  }, [])
}

/** For tests. */
export function forgetConnectedAgents(): void {
  connecting.clear()
}
