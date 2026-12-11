import { WorktreesTab } from '@/features/worktrees/WorktreesTab'
import { workingFolders, type SessionView } from '../model/session'
import { useWorkspace } from '../workspaceContext'

/** The side panel's Worktrees surface for `session`: the tab, told where the window's sessions are working. */
export function WorktreesSurface({ session, term }: { session: SessionView; term: number }) {
  const { sessions, setWorktreeFrom } = useWorkspace()
  return <WorktreesTab term={term} machine={session.machine} machineName={session.machineName} busyFolders={workingFolders(sessions, session.machine)} onNew={() => { setWorktreeFrom(session) }} />
}
