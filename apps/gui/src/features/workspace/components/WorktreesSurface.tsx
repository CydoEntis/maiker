import { WorktreesTab } from '@/features/worktrees/WorktreesTab'
import type { SessionView } from '../model/session'
import { useWorkspace } from '../workspaceContext'

/** The side panel's Worktrees surface for `session`: the tab, told where the window's sessions are working. */
export function WorktreesSurface({ session, term }: { session: SessionView; term: number }) {
  const { sessions, setWorktreeFrom } = useWorkspace()
  const busy = sessions.filter((each) => each.machine === session.machine && !each.ended).map((each) => each.checkout ?? each.cwd)
  return <WorktreesTab term={term} machine={session.machine} machineName={session.machineName} busyFolders={busy} onNew={() => { setWorktreeFrom(session) }} />
}
