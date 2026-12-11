import { machineTitle, type MachineHead } from '../model/machines'
import { ADD_MACHINE } from '../useOpenProject'
import { useWorkspace } from '../workspaceContext'
import { MachinesSelect, type MachineEntry, type MachineStatus } from './MachinesSelect'

function statusOf(head: MachineHead, sessions: number): MachineStatus {
  if (head.down) return 'offline'
  if (head.chip?.word === 'connecting') return 'connecting'
  return sessions === 0 ? 'idle' : 'online'
}

/** The Machines button wired to the window. `afterPick` closes the narrow window's drawer. */
export function SidebarMachines({ afterPick }: { afterPick: () => void }) {
  const { sidebarMachineHeads: heads, sidebarSessions, focusedMachineNumber, showSessionById, newTerminal, setSettingsSection, setOpenProject, retryNamed } = useWorkspace()
  const entries: MachineEntry[] = heads.map((head) => {
    const sessions = sidebarSessions.filter((session) => session.machine === head.machine).length
    return { id: head.key, name: machineTitle(head), local: head.name === null, host: head.target ?? machineTitle(head), status: statusOf(head, sessions), sessions, reconnectable: head.name !== null && head.updateAction === null }
  })

  // Picking a machine goes to the newest session on it, else starts a terminal there; one that is down shows why.
  const select = (id: string) => {
    const head = heads.find((candidate) => candidate.key === id)
    if (head === undefined) return
    afterPick()
    const latest = sidebarSessions.filter((session) => session.machine === head.machine).at(-1)
    if (head.down) setSettingsSection('machines')
    else if (latest !== undefined) showSessionById(latest.id)
    else newTerminal(head.machine)
  }

  const current = heads.find((head) => head.machine === focusedMachineNumber)?.key ?? ''
  return <MachinesSelect machines={entries} currentId={current} onSelect={select} onAddMachine={() => { afterPick(); setOpenProject(ADD_MACHINE) }} onReconnect={(id) => { const name = heads.find((head) => head.key === id)?.name; if (name !== null && name !== undefined) retryNamed(name) }} />
}
