import { useContext, type CSSProperties } from 'react'
import { projectColor } from '../model/sidebar'
import { badgeLetters } from '../model/sidebarTree'
import { Icon } from './glyphs'
import { ProjectIconContext, type ProjectIconLook } from './projectIconContext'

/** The folder drawn in the No project group's plain mark, inside the 18px badge. */
const LOOSE_MARK_PX = 11
const FOLDER_PX = 14
const GRAY = 'var(--fg2)'

/**
 * A project's icon, drawn as Settings chose: two letters of its name on a tint (`badgeLetters`), a swatch, or a folder,
 * in the project's colour (`projectColor`) or in gray. The No project group (`loose`) is no project, so it has a plain
 * folder in the muted grey. Decoration: the name beside it says which it is. `look` overrides the setting, for its own preview.
 */
export function ProjectBadge({ name, loose = false, look }: { name: string; loose?: boolean; look?: ProjectIconLook }) {
  const chosen = useContext(ProjectIconContext)
  const { style, tint } = look ?? chosen
  if (loose) return <span className="mx-sb-badge is-loose" aria-hidden="true"><Icon name="folder" size={LOOSE_MARK_PX} /></span>
  const colour = { '--badge': tint === 'gray' ? GRAY : projectColor(name) } as CSSProperties
  if (style === 'letters') return <span className="mx-sb-badge" style={colour} aria-hidden="true">{badgeLetters(name)}</span>
  return (
    <span className={`mx-sb-badge is-${style}`} style={colour} aria-hidden="true">
      {style !== 'swatch' && <Icon name="folder" size={FOLDER_PX} />}
    </span>
  )
}
