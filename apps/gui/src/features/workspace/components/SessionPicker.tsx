import { useEffect, useRef, useState, type CSSProperties } from 'react'
import type { MachineHead } from '../model/machines'
import { Collapse } from './Collapse'
import { Icon } from './glyphs'
import { MachineDot, ReconnectButton } from './MachineStatus'
import './picker.css'

/** One row of a picker: a session to tick. */
export type PickRow = {
  readonly key: string
  readonly name: string
  /** The agent, as a person writes it (`Claude`), or `Terminal`. */
  readonly agent: string
  /** The agent's program (`claude`), whose mark colour its chip carries; null for a terminal. */
  readonly agentKey: string | null
  readonly branch: string | null
  /** How long ago it was last used (`3d`); empty when not known. */
  readonly age: string
  /** The last thing typed into it, as one line; empty when not known. */
  readonly lastPrompt: string
  /** A warning in the needs colour, when picking it needs a word of care. */
  readonly note?: string | undefined
}

/** One project of a picker: its name, colour, where it is, and its rows. */
export type PickGroup = { readonly key: string; readonly name: string; readonly colour: string; readonly path: string; readonly rows: readonly PickRow[] }

/** One machine of a picker, with its projects. `head` gives its dot and, while it is down, Reconnect. */
export type PickMachine = { readonly key: string; readonly name: string; readonly head: MachineHead; readonly groups: readonly PickGroup[] }

/**
 * The checkbox of a picker, filled with its project's colour (`--project` on an ancestor) when on, a tint of it with a dash
 * when part of its rows are, and a plain well when off: the checkbox itself, drawn, so the keyboard, its focus edge and a
 * screen reader's "mixed" are the browser's own.
 */
export function PickBox({ checked, partial = false, label, onChange }: { checked: boolean; partial?: boolean; label?: string; onChange: () => void }) {
  const box = useRef<HTMLInputElement>(null)
  // The dash has no attribute: only the element's own property draws it and says "mixed".
  useEffect(() => { if (box.current) box.current.indeterminate = partial && !checked })
  return <input ref={box} type="checkbox" data-bare className="mx-pick-box" checked={checked} aria-label={label} onChange={onChange} />
}

const sessionsWord = (count: number): string => `${String(count)} session${count === 1 ? '' : 's'}`

/** The agents with a mark colour of their own (`--agent-*`, workspace.css); any other is drawn in the muted ink. */
const MARKED_AGENTS: ReadonlySet<string> = new Set(['claude', 'codex', 'gemini', 'opencode'])

const agentColour = (key: string | null): string => (key !== null && MARKED_AGENTS.has(key) ? `var(--agent-${key})` : 'var(--muted)')

/** An age as the row says it: `2h ago`; empty stays empty. */
const agoWords = (age: string): string => (age === '' ? '' : `${age} ago`)

/**
 * The sessions of a picking window (Resume sessions, Bring in sessions) in three levels that read apart: a machine is a
 * header that stays at the top while its projects scroll and folds them; a project is a row with its box, folder, name,
 * path and count, which folds its sessions; a session hangs off a guide in its project's colour, with its box, name,
 * agent, branch, age and last prompt. Which rows are ticked is the window's to keep (`ticked`, `set`).
 */
export function PickMachines({ machines, ticked, set, onReconnect }: { machines: readonly PickMachine[]; ticked: (key: string) => boolean; set: (keys: readonly string[], on: boolean) => void; /** Dials a machine that is down again. */ onReconnect?: ((name: string) => void) | undefined }) {
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set())
  const fold = (key: string) => {
    setFolded((current) => {
      const next = new Set(current)
      if (!next.delete(key)) next.add(key)
      return next
    })
  }
  return (
    <div className="mx-pick-body">
      {machines.map((machine) => {
        const open = !folded.has(machine.key)
        const count = machine.groups.reduce((sum, group) => sum + group.rows.length, 0)
        const name = machine.head.name
        return (
          <section key={machine.key} className="mx-pick-machine" aria-label={machine.name}>
            <button type="button" className="mx-pick-machine-head" aria-expanded={open} onClick={() => { fold(machine.key) }}>
              <span className="mx-pick-machine-icon"><MachineDot head={machine.head}><Icon name={name === null ? 'monitor' : 'server'} size={13} /></MachineDot></span>
              <span className="mx-pick-machine-name">{machine.name}</span>
              <span className="mx-pick-count">{sessionsWord(count)}</span>
              <span className={`mx-pick-caret${open ? '' : ' is-shut'}`} aria-hidden="true"><Icon name="chevronDown" /></span>
            </button>
            {machine.head.down && name !== null && onReconnect !== undefined && (
              <div className="mx-pick-offline">
                <span>{`Offline. ${sessionsWord(count)} ${count === 1 ? 'is' : 'are'} waiting here.`}</span>
                <ReconnectButton head={machine.head} onReconnect={() => { onReconnect(name) }} />
              </div>
            )}
            <Collapse open={open}>
              {machine.groups.map((group) => <Project key={group.key} group={group} open={!folded.has(group.key)} onFold={() => { fold(group.key) }} ticked={ticked} set={set} />)}
            </Collapse>
          </section>
        )
      })}
    </div>
  )
}

function Project({ group, open, onFold, ticked, set }: { group: PickGroup; open: boolean; onFold: () => void; ticked: (key: string) => boolean; set: (keys: readonly string[], on: boolean) => void }) {
  const keys = group.rows.map((row) => row.key)
  const count = keys.filter(ticked).length
  const whole = count === keys.length
  return (
    <div className="mx-pick-group" style={{ '--project': group.colour } as CSSProperties} role="group" aria-label={group.name}>
      {/* The box picks; anywhere else on the row folds the project. */}
      <div className="mx-pick-project">
        <PickBox checked={whole} partial={count > 0 && !whole} label={`All in ${group.name}`} onChange={() => { set(keys, !whole) }} />
        <button type="button" className="mx-pick-project-fold" aria-expanded={open} onClick={onFold}>
          <span className="mx-pick-folder" aria-hidden="true"><Icon name="folderFill" size={14} /></span>
          <span className="mx-pick-project-name">{group.name}</span>
          <span className="mx-pick-path" title={group.path}>{group.path}</span>
          <span className="mx-pick-count">{sessionsWord(keys.length)}</span>
          <span className={`mx-pick-caret${open ? '' : ' is-shut'}`} aria-hidden="true"><Icon name="chevronDown" /></span>
        </button>
      </div>
      <Collapse open={open}>
        <ul className="mx-pick-guide">
          {group.rows.map((row) => (
            <li key={row.key}>
              <label className="mx-pick-row" data-off={!ticked(row.key)}>
                <PickBox checked={ticked(row.key)} onChange={() => { set([row.key], !ticked(row.key)) }} />
                <span className="mx-pick-row-main">
                  <span className="mx-pick-row-line">
                    <span className="mx-pick-name" title={row.name}>{row.name}</span>
                    <span className="mx-pick-agent" style={{ '--agent': agentColour(row.agentKey) } as CSSProperties}>{row.agent}</span>
                    {row.branch !== null && <span className="mx-pick-branch" title={row.branch}><Icon name="branch" size={11} stroke="currentColor" />{row.branch}</span>}
                    <span className="mx-pick-age">{agoWords(row.age)}</span>
                  </span>
                  {row.note !== undefined && <span className="mx-pick-note">{row.note}</span>}
                  {row.lastPrompt !== '' && <span className="mx-pick-last" title={row.lastPrompt}>{`› ${row.lastPrompt}`}</span>}
                </span>
              </label>
            </li>
          ))}
        </ul>
      </Collapse>
    </div>
  )
}
