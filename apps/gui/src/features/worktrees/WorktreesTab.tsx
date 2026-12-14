import { LOCAL_MACHINE } from '@/api/machines'
import { Button } from '@/components/ui/button'
import { BoneRows } from '@/components/ui/bones'
import { repoWorktrees } from '@/features/inspect/api'
import { RepoError } from '@/features/inspect/RepoError'
import { useRepoQuery } from '@/features/inspect/useRepoQuery'
import { localOnlyMessage } from '@/lib/localOnly'
import { WorktreeList } from './WorktreeList'

type Props = {
  /** The daemon's pane number the repository is read through. */
  term: number
  machine: number
  machineName: string | null
  /** The folders this machine's sessions work in: a worktree with one is in use. */
  busyFolders: readonly string[]
  onNew: () => void
}

function LocalWorktrees({ term, machine, busyFolders, onNew }: Omit<Props, 'machineName'>) {
  const worktrees = useRepoQuery(term, ['worktrees'], () => repoWorktrees(term))
  if (worktrees.isError) return <RepoError error={worktrees.error} tab="worktrees" onRetry={() => { void worktrees.refetch() }} retrying={worktrees.isFetching} />
  if (!worktrees.data) return <BoneRows label="Reading worktrees" />
  return (
    <WorktreeList
      worktrees={worktrees.data}
      machine={machine}
      busyFolders={busyFolders}
      onRead={() => { void worktrees.refetch() }}
      lead={<Button type="button" variant="ghost" size="sm" onClick={onNew}>New worktree…</Button>}
      empty="No other worktrees. A worktree is a branch in a folder of its own, so two agents never edit the same files."
    />
  )
}

/** The side panel's Worktrees tab: every other worktree of the session's project, why each is still there, and clean-up. */
export function WorktreesTab({ machineName, ...props }: Props) {
  // As in the New worktree dialog, worktrees are managed on this computer only: the host refuses them for another machine.
  if (props.machine !== LOCAL_MACHINE) return <p className="mx-inspect-note" role="status">{localOnlyMessage('worktrees', machineName)}</p>
  return <LocalWorktrees {...props} />
}
