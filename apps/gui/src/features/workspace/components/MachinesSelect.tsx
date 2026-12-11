import { useState } from 'react'
import { ChevronUp, WifiOff } from 'lucide-react'
import { Popover } from 'radix-ui'
import { PopupContent } from '@/components/ui/popup'
import { Icon } from './glyphs'
import './machines-select.css'

export type MachineStatus = 'online' | 'idle' | 'offline' | 'connecting'

export type MachineEntry = {
  id: string
  name: string
  /** This computer. */
  local: boolean
  /** `user@host`, shown as the row's tooltip only. */
  host: string
  status: MachineStatus
  sessions: number
}

/** The filter shows only past this many machines. */
const FILTER_PAST = 8

type Props = {
  /** This computer first. */
  machines: readonly MachineEntry[]
  currentId: string
  onSelect: (id: string) => void
  /** Opens the New machine window. */
  onAddMachine: () => void
}

function noteOf(machine: MachineEntry): string {
  if (machine.status === 'connecting') return 'connecting…'
  if (machine.status === 'idle') return 'idle'
  return `${String(machine.sessions)} ${machine.sessions === 1 ? 'session' : 'sessions'}`
}

/** The sidebar foot's Machines button: a menu upward with every machine, then the way to add one. */
export function MachinesSelect({ machines, currentId, onSelect, onAddMachine }: Props) {
  const [open, setOpen] = useState(false)
  const [filter, setFilter] = useState('')
  const change = (next: boolean) => { setOpen(next); if (!next) setFilter('') }

  const wanted = filter.trim().toLowerCase()
  const shown = wanted === '' ? machines : machines.filter((machine) => `${machine.name} ${machine.host}`.toLowerCase().includes(wanted))
  const anyOffline = machines.some((machine) => machine.status === 'offline')

  return (
    <Popover.Root open={open} onOpenChange={change}>
      <Popover.Trigger asChild>
        <button type="button" className="mx-msel-button">
          <span className="mx-msel-icon">
            <Icon name="server" size={13} />
            {anyOffline && <span className="mx-msel-alert" role="img" aria-label="A machine is offline" />}
          </span>
          <span>Machines</span>
          <span className="mx-msel-count">{machines.length}</span>
          {/* Says the button opens a menu, and that it opens upward. */}
          <ChevronUp size={13} className="mx-msel-chevron" aria-hidden="true" />
        </button>
      </Popover.Trigger>
      <PopupContent side="top" align="start" sideOffset={6} aria-label="Machines" className="mx-msel-menu">
        <div className="mx-msel-body">
          {machines.length > FILTER_PAST && <input className="mx-msel-filter" aria-label="Filter machines" placeholder="Filter" value={filter} autoFocus onChange={(event) => { setFilter(event.target.value) }} />}
          <div className="mx-msel-list" role="group" aria-label="Machine list">
            {shown.map((machine) => (
              <button key={machine.id} type="button" aria-current={machine.id === currentId ? 'true' : undefined} className="mx-msel-row" title={machine.host} onClick={() => { change(false); onSelect(machine.id) }}>
                <span className="mx-msel-icon" aria-hidden="true">
                  <Icon name={machine.local ? 'monitor' : 'server'} size={13} />
                  <span className={`mx-msel-dot is-${machine.status}`} />
                </span>
                <span className="mx-msel-name">{machine.name}</span>
                {machine.status === 'offline'
                  ? <span className="mx-msel-note is-offline" role="img" aria-label="Offline"><WifiOff size={13} aria-hidden="true" /></span>
                  : <span className="mx-msel-note">{noteOf(machine)}</span>}
              </button>
            ))}
            {shown.length === 0 && <div className="mx-msel-empty">No match</div>}
          </div>
          <div className="mx-msel-sep" />
          <button type="button" className="mx-msel-row is-add" onClick={() => { change(false); onAddMachine() }}><Icon name="plus" size={13} />Add machine</button>
        </div>
      </PopupContent>
    </Popover.Root>
  )
}
