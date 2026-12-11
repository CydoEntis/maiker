import { useQuery } from '@tanstack/react-query'
import { Button } from '@/components/ui/button'
import { BoneRows } from '@/components/ui/bones'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { messageOf } from '@/features/inspect/useRepoQuery'
import { keptWorktrees } from './api'
import { byRepository } from './keptGroups'
import { WorktreeList } from './WorktreeList'
import './worktrees.css'

/** A machine the view asks, as the window knows it: whether its line is up, and why not. */
export type KeptMachine = { machine: number; label: string; ready: boolean; why: string | null }

type Props = {
  machines: readonly KeptMachine[]
  /** The folders a machine's sessions work in: a worktree with one is in use and is never removed. */
  busyFolders: (machine: number) => readonly string[]
  onClose: () => void
}

/** One machine's part of the view: each repository that keeps worktrees there, under its name and main folder. */
function MachineWorktrees({ machine, busyFolders }: { machine: KeptMachine; busyFolders: readonly string[] }) {
  const kept = useQuery({ queryKey: ['kept-worktrees', machine.machine], queryFn: () => keptWorktrees(machine.machine), retry: false, enabled: machine.ready })
  const body = () => {
    if (!machine.ready) return <p className="mx-inspect-note">{machine.why ?? 'Not connected.'}</p>
    if (kept.isError) {
      return (
        <p className="mx-inspect-note" role="status">
          {messageOf(kept.error)}{' '}
          <Button type="button" variant="ghost" size="sm" disabled={kept.isFetching} onClick={() => { void kept.refetch() }}>Retry</Button>
        </p>
      )
    }
    if (!kept.data) return <BoneRows label={`Reading the worktrees on ${machine.label}`} />
    const repositories = byRepository(kept.data).filter((repository) => repository.worktrees.some((entry) => !entry.main))
    if (repositories.length === 0) return <p className="mx-inspect-note">No worktrees kept here.</p>
    return repositories.map((repository) => (
      <section key={repository.key} className="mx-kept-repo" aria-label={`${repository.name} on ${machine.label}`}>
        <header className="mx-kept-repo-head">
          <strong>{repository.name}</strong>
          {repository.main !== null && <small title={repository.main}>{repository.main}</small>}
        </header>
        <WorktreeList
          worktrees={repository.worktrees}
          machine={machine.machine}
          busyFolders={busyFolders}
          onRead={() => { void kept.refetch() }}
          empty="No other worktrees left."
        />
      </section>
    ))
  }
  return (
    <section className="mx-kept-machine" aria-label={machine.label}>
      <h3>{machine.label}</h3>
      {body()}
    </section>
  )
}

/**
 * The command palette's Worktrees view: every worktree each machine keeps in its worktrees folder, whether or not a
 * session is open in it, so ones made for projects not open here are seen and cleaned up. Each repository shows the
 * Worktrees tab's own rows and Clean up.
 */
export function KeptWorktreesDialog({ machines, busyFolders, onClose }: Props) {
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild container={document.querySelector<HTMLElement>('.mx-app')} aria-describedby={undefined}>
        <div className="mx-rename mx-modal mx-kept" aria-label="Worktrees">
          <ModalHead title="Worktrees" onClose={onClose} />
          <ModalBody>
            <p className="mx-kept-lead">Every worktree kept in the worktrees folder of each machine, with why it is still there.</p>
            {machines.map((machine) => <MachineWorktrees key={machine.machine} machine={machine} busyFolders={busyFolders(machine.machine)} />)}
          </ModalBody>
          <ModalFoot>
            <Button type="button" variant="ghost" size="lg" onClick={onClose}>Close</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
