import { useState } from 'react'
import { ChevronUp } from 'lucide-react'
import { Popover } from 'radix-ui'
import { IconButton } from '@/components/ui/icon-button'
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
  /** Down and can be dialled again (another machine that is not waiting on an update of Maiker). */
  reconnectable?: boolean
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
  /** Dials a machine that is down again. */
  onReconnect?: (id: string) => void
}

function noteOf(machine: MachineEntry): string {
  if (machine.status === 'connecting') return 'connecting…'
  if (machine.status === 'idle') return 'idle'
  return `${String(machine.sessions)} ${machine.sessions === 1 ? 'session' : 'sessions'}`
}

/** The sidebar foot's Machines button: a menu upward with every machine, then the way to add one. */
export function MachinesSelect({ machines, currentId, onSelect, onAddMachine, onReconnect }: Props) {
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
          {/* Says the button opens a menu upward; it turns over while the menu is open. */}
          <ChevronUp size={13} className="mx-msel-chevron" aria-hidden="true" />
        </button>
      </Popover.Trigger>
      <PopupContent side="top" align="start" sideOffset={6} aria-label="Machines" className="mx-msel-menu">
        <div className="mx-msel-body">
          {machines.length > FILTER_PAST && <input className="mx-msel-filter" aria-label="Filter machines" placeholder="Filter" value={filter} autoFocus onChange={(event) => { setFilter(event.target.value) }} />}
          <div className="mx-msel-list" role="group" aria-label="Machine list">
            {shown.map((machine) => (
              // A row holds the pick and, for a machine that is down, Reconnect beside it: a button cannot hold a button.
              <div key={machine.id} className="mx-msel-row" aria-current={machine.id === currentId ? 'true' : undefined}>
                <button type="button" className="mx-msel-pick" aria-current={machine.id === currentId ? 'true' : undefined} title={machine.host} onClick={() => { change(false); onSelect(machine.id) }}>
                  <span className="mx-msel-icon" aria-hidden="true">
                    <Icon name={machine.local ? 'monitor' : 'server'} size={13} />
                    <span className={`mx-msel-dot is-${machine.status}`} />
                  </span>
                  <span className="mx-msel-name">{machine.name}</span>
                  {machine.status === 'offline' ? <span className="sr-only">, offline</span> : <span className="mx-msel-note">{noteOf(machine)}</span>}
                </button>
                {machine.status === 'offline' && machine.reconnectable === true && onReconnect !== undefined && (
                  <IconButton className="mx-reconnect is-filled" label={`Reconnect ${machine.name}`} onClick={() => { onReconnect(machine.id) }}><Icon name="refresh" /></IconButton>
                )}
              </div>
            ))}
            {shown.length === 0 && <div className="mx-msel-empty">No match</div>}
          </div>
          <div className="mx-msel-sep" />
          <button type="button" className="mx-msel-pick is-add" onClick={() => { change(false); onAddMachine() }}><Icon name="plus" size={13} />Add machine</button>
        </div>
      </PopupContent>
    </Popover.Root>
  )
}
