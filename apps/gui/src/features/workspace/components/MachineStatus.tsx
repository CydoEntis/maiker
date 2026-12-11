import { useEffect, useState, type ReactNode } from 'react'
import { IconButton } from '@/components/ui/icon-button'
import { downSentence, machineDotState, machineTitle, type MachineHead } from '../model/machines'
import { Icon } from './glyphs'
import './machine-status.css'

/** How long a Reconnect keeps turning while the machine stays down, before it rests and can be pressed again. */
const RECONNECT_SPIN_MS = 20_000

/** A machine's icon with its state as a dot on the bottom right corner. The words are the caller's; the dot is decoration. */
export function MachineDot({ head, reconnecting = false, children }: { head: MachineHead; reconnecting?: boolean; children: ReactNode }) {
  return (
    <span className="mx-mdot-host">
      {children}
      <span className={`mx-mdot is-${machineDotState(head, reconnecting)}`} aria-hidden="true" />
    </span>
  )
}

/**
 * Asks the host to dial a machine that is not connected again. It turns while the machine is still down, up to
 * `RECONNECT_SPIN_MS`, and goes away with the machine's dot turning green once it is back.
 */
export function ReconnectButton({ head, onReconnect, onSpin }: { head: MachineHead; onReconnect: () => void; /** Told when it starts or stops turning, so the dot can turn amber with it. */ onSpin?: (name: string, spinning: boolean) => void }) {
  const [asked, setAsked] = useState(false)
  useEffect(() => {
    if (!asked) return undefined
    const rest = window.setTimeout(() => { setAsked(false) }, RECONNECT_SPIN_MS)
    return () => { window.clearTimeout(rest) }
  }, [asked])
  // It stops turning as soon as the machine is back, or when it has turned long enough.
  const spinning = asked && head.down
  const name = head.name
  useEffect(() => {
    if (name === null || onSpin === undefined) return undefined
    onSpin(name, spinning)
    // Gone with the machine back, it stops turning for the dot too.
    return () => { onSpin(name, false) }
  }, [name, spinning, onSpin])
  const label = `Reconnect ${machineTitle(head)}`
  return (
    <IconButton
      className={`mx-reconnect${spinning ? ' is-turning' : ''}`}
      label={label}
      tip={spinning ? `Reconnecting ${machineTitle(head)}…` : `${downSentence(head)} · ${label}`}
      disabled={spinning}
      onClick={(event) => {
        // Inside a row that folds or a menu that closes, the press is this button's alone.
        event.stopPropagation()
        setAsked(true)
        onReconnect()
      }}
    >
      <Icon name="refresh" />
    </IconButton>
  )
}
