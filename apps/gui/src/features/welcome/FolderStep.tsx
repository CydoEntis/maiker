import { Check } from 'lucide-react'
import { Icon } from '@/features/workspace/components/glyphs'
import { projectCount } from './setup'
import type { ProjectsFolder } from './useProjectsFolder'

/** The folder under the home folder, written short. */
const shortPath = (path: string, home: string): string => (home !== '' && (path === home || path.startsWith(`${home}/`)) ? `~${path.slice(home.length)}` : path)

/** Where new terminals start: every folder found with code in it is one press, and any other is behind the last row. */
export function FolderStep({ folder, home }: { folder: ProjectsFolder; home: string }) {
  const current = folder.path === '' ? [] : [{ path: folder.path, projects: folder.projects }]
  // In path order, so a pick never moves the rows.
  const rows = [...current, ...folder.others].sort((a, b) => a.path.localeCompare(b.path))
  return (
    <>
      <div className="mx-onb-folders" role="group" aria-label="Start folder">
        {rows.length === 0 && <p role="status" className="mx-onb-line">Looking for your projects…</p>}
        {rows.map((row) => (
          <button key={row.path} type="button" className="mx-onb-card mx-onb-folder" aria-pressed={row.path === folder.path} title={row.path} onClick={() => { folder.choose(row.path) }}>
            <Icon name="folder" size={16} />
            <span className="min-w-0 flex-1 truncate font-(family-name:--mono)">{shortPath(row.path, home)}</span>
            {row.projects !== null && <span className="mx-onb-line">{projectCount(row.projects.length)}</span>}
            <span className="mx-onb-check">{row.path === folder.path && <Check size={15} aria-hidden="true" />}</span>
          </button>
        ))}
        <button type="button" className="mx-onb-card mx-onb-folder" onClick={folder.browse}>
          <Icon name="plus" size={16} />
          <span className="flex-1">Choose another folder…</span>
        </button>
      </div>
      {folder.note !== '' && <p role="alert" className="mx-onb-note">{folder.note}</p>}
    </>
  )
}
