import { useEffect, useRef } from 'react'
import { projectColor } from '../model/sidebar'
import './resume.css'

/** One row of a picker: a session to tick. */
export type PickRow = {
  readonly key: string
  readonly name: string
  /** The agent, as a person writes it (`Claude`), or `Terminal`. */
  readonly agent: string
  /** A short mono word at the right: a worktree's name, or how long ago it was used. */
  readonly detail: string
  /** A warning in the needs colour after the name, when picking it needs a word of care. */
  readonly note?: string | undefined
}

/** One project of a picker: its name, where it is, and its rows. */
export type PickGroup = { readonly key: string; readonly name: string; readonly path: string; readonly rows: readonly PickRow[] }

/** A checkbox that can also show a part of its rows picked. */
export function PickBox({ checked, partial = false, label, onChange }: { checked: boolean; partial?: boolean; label?: string; onChange: () => void }) {
  const box = useRef<HTMLInputElement>(null)
  // The dash has no attribute: only the element's own property draws it and says "mixed".
  useEffect(() => { if (box.current) box.current.indeterminate = partial })
  return <input ref={box} type="checkbox" data-bare className="mx-resume-box" checked={checked} aria-label={label} onChange={onChange} />
}

/**
 * The sessions of a picking window (Resume sessions, Bring in sessions) by project: each project a band with a box for
 * all its rows, its colour, name, path and how many are ticked; each row a box, the name, the agent and a mono detail.
 * Which rows are ticked is the window's to keep (`ticked`, `set`), since each window starts its picks its own way.
 */
export function PickGroups({ groups, ticked, set }: { groups: readonly PickGroup[]; ticked: (key: string) => boolean; set: (keys: readonly string[], on: boolean) => void }) {
  return (
    <div className="mx-resume-body">
      {groups.map((group) => {
        const keys = group.rows.map((row) => row.key)
        const count = keys.filter(ticked).length
        const whole = count === keys.length
        return (
          <section key={group.key} aria-label={group.name}>
            <div className="mx-resume-band">
              <PickBox checked={whole} partial={count > 0 && !whole} label={`All in ${group.name}`} onChange={() => { set(keys, !whole) }} />
              <span className="mx-resume-swatch" style={{ background: projectColor(group.name) }} aria-hidden="true" />
              <span className="mx-resume-project">{group.name}</span>
              <span className="mx-resume-path" title={group.path}>{group.path}</span>
              <span className="mx-resume-count">{`${String(count)} of ${String(keys.length)}`}</span>
            </div>
            <ul>
              {group.rows.map((row) => (
                <li key={row.key}>
                  <label className="mx-resume-row" data-off={!ticked(row.key)} title={row.name}>
                    <PickBox checked={ticked(row.key)} onChange={() => { set([row.key], !ticked(row.key)) }} />
                    <span className="mx-resume-name">{row.name}</span>
                    {row.note !== undefined && <span className="mx-resume-note">{row.note}</span>}
                    <span className="mx-resume-agent">{row.agent}</span>
                    <span className="mx-resume-tree">{row.detail}</span>
                  </label>
                </li>
              ))}
            </ul>
          </section>
        )
      })}
    </div>
  )
}
