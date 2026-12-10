import { useEffect, useId, useRef } from 'react'
import { MaikerMark } from '@/components/ui/maiker-mark'


const LOGO_WIDTH = 56
const LOGO_HEIGHT = 40

type Props = {
  /** Sessions are running, only none is on screen. */
  running: boolean
  canStart: boolean
  newTerminalKeys: string
  onNewTerminal: () => void
  onAddMachine: () => void
}

/** What the main area shows with nothing in it. */
export function EmptyStart({ running, canStart, newTerminalKeys, onNewTerminal, onAddMachine }: Props) {
  const headingId = useId()
  const section = useRef<HTMLElement>(null)

  // Focus that is nowhere (the session on screen just ended) comes here, so Tab reaches the buttons first.
  useEffect(() => {
    if (document.activeElement === null || document.activeElement === document.body) section.current?.focus()
  }, [])

  return (
    <section ref={section} className="mx-es" aria-labelledby={headingId} tabIndex={-1}>
      <div className="mx-es-column">
        <span className="mx-es-logo"><MaikerMark width={LOGO_WIDTH} height={LOGO_HEIGHT} decorative /></span>
        <h1 id={headingId}>{running ? 'No session open' : 'Nothing running'}</h1>
        <div className="mx-es-links">
          <button type="button" disabled={!canStart} onClick={onNewTerminal}>New terminal{newTerminalKeys !== '' && <kbd className="mx-es-key" aria-hidden="true">{newTerminalKeys}</kbd>}</button>
          <button type="button" onClick={onAddMachine}>Add a remote machine</button>
        </div>
        <p className="mx-es-fine">Sessions keep running when you close this window.</p>
      </div>
    </section>
  )
}
