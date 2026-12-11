import { LOCAL_MACHINE } from '@/api/machines'
import { useState, type CSSProperties, type MouseEvent } from 'react'
import { IconButton } from '@/components/ui/icon-button'
import { TypeTag } from '@/components/ui/tag'
import { Icon } from '@/features/workspace/components/glyphs'
import { repoDiff, repoFindFiles, repoTree } from './api'
import { changeKind, type ChangeKind } from './changeKind'
import { CHANGES_REFRESH_MS } from './ChangesTab'
import { type FileActions, useFileMenu } from './fileMenu'
import { fileTag, foldersHolding } from './fileTag'
import { joinPath } from './format'
import { RepoError } from './RepoError'
import { useRepoQuery } from './useRepoQuery'

function baseName(path: string): string {
  return path.slice(path.lastIndexOf('/') + 1)
}

function folderOf(path: string): string {
  return path.slice(0, Math.max(0, path.lastIndexOf('/')))
}

/** A name that starts with a dot: hidden until the eye shows it. */
const isHidden = (name: string): boolean => name.startsWith('.')

/** How many matches a filter lists. */
const FILTER_RESULTS = 60

function FileName({ name }: { name: string }) {
  const tag = fileTag(name)
  return <><span className="mx-files-tag" aria-hidden="true">{tag !== null && <TypeTag tag={tag} bare />}</span><span className="mx-files-name">{name}</span></>
}

/** A tree row's left padding: a base, then one step in for each folder level; a guide runs down each step's middle. */
const ROW_PAD_PX = 8
const LEVEL_PAD_PX = 14
const GUIDE_OFFSET_PX = 6

/** The 1px guides of a row at `depth`: one under each folder it is in. */
function Guides({ depth }: { depth: number }) {
  return <>{Array.from({ length: depth }, (_, level) => <span key={level} className="mx-files-guide" aria-hidden="true" style={{ left: `${String(ROW_PAD_PX + level * LEVEL_PAD_PX + GUIDE_OFFSET_PX)}px` }} />)}</>
}

/** How many bars stand in for the file list while it is read; the stylesheet gives them their widths. */
const TREE_BARS = 8

/**
 * The shape of what is being read, so the panel does not jump when it arrives. Still on purpose:
 * the wait is short, and an animation here repaints the panel every frame (docs/PERFORMANCE.md).
 * Not a status region: that role is the tab's own note, such as a folder that is not a repository.
 */
function Bars({ label, count, className }: { label: string; count: number; className: string }) {
  return (
    <div aria-busy="true" className={className}>
      <p className="sr-only">{label}</p>
      {Array.from({ length: count }, (_, index) => <span key={index} aria-hidden="true" />)}
    </div>
  )
}

/** The project the files are of: its name and colour, for the head of the tree. */
export type FilesProject = { name: string; colour: string }

type TreeState = { open: ReadonlySet<string>; hidden: boolean; file: string | null; changed: ReadonlyMap<string, ChangeKind>; marked: ReadonlySet<string>; onToggle: (folder: string) => void; onPick: (path: string) => void; onMenu: (event: MouseEvent, path: string) => void }

/**
 * The project's files as a tree from its top folder: its name and branch at the head, with the hidden-files eye and
 * fold-all; a filter under them (on this computer, where every file can be searched); then folders first, opened in
 * place and each read when first opened. A changed file carries its letter, and a folded folder holding one a dot. A
 * click opens the file as itself in the panel's sheet; its diff is Changes'.
 */
export function FilesTab({ term, machine = LOCAL_MACHINE, files, project, branch, onReferences }: { term: number; /** The machine the session is on, whose daemon lists the folders. */ machine?: number; files: FileActions; project?: FilesProject | undefined; branch?: string | undefined; /** Opens the project's references. */ onReferences?: () => void }) {
  const machineKey = machine === LOCAL_MACHINE ? [] : [machine]
  const [open, setOpen] = useState<ReadonlySet<string>>(new Set())
  const [hidden, setHidden] = useState(false)
  const [filter, setFilter] = useState('')
  const menu = useFileMenu('files', files)
  const searchable = machine === LOCAL_MACHINE
  const query = filter.trim()

  // The same query the Changes surface keeps, so the two never disagree and it is read once.
  const diff = useRepoQuery(term, ['diff', ...machineKey], () => repoDiff(term, null, machine), CHANGES_REFRESH_MS)
  const found = useRepoQuery(term, ['find', query], () => repoFindFiles(term, query, FILTER_RESULTS), false, searchable && query !== '')
  const changed = new Map<string, ChangeKind>((diff.data?.files ?? []).map((entry) => [entry.path, changeKind(entry.patch)]))
  const marked = foldersHolding([...changed.keys()])
  const pick = (path: string) => { files.onOpen(path, 'files') }
  const menuOf = (event: MouseEvent, path: string) => { menu.open(event, { path, changed: changed.has(path), deleted: changed.get(path)?.letter === 'D', added: changed.get(path)?.letter === 'A' }) }
  const toggle = (folder: string) => {
    setOpen((current) => {
      const next = new Set(current)
      if (!next.delete(folder)) next.add(folder)
      return next
    })
  }
  const tree: TreeState = { open, hidden, file: files.openPath, changed, marked, onToggle: toggle, onPick: pick, onMenu: menuOf }

  return (
    <div className="mx-files" style={project === undefined ? undefined : { '--project': project.colour } as CSSProperties}>
      <div className="mx-files-head">
        {project !== undefined && <span className="mx-files-project"><Icon name="folderFill" size={14} /><span>{project.name}</span></span>}
        {branch !== undefined && branch !== '' && <span className="mx-files-branch" title={branch}><Icon name="branch" size={11} stroke="currentColor" />{branch}</span>}
        <span className="mx-spacer" />
        {onReferences !== undefined && <IconButton label="References" tip="References agents look at before UI work" onClick={onReferences}><Icon name="references" size={14} /></IconButton>}
        <IconButton label={hidden ? 'Hide hidden files' : 'Show hidden files'} tip={hidden ? 'Hide hidden files' : 'Show hidden files'} aria-pressed={hidden} onClick={() => { setHidden(!hidden) }}><Icon name={hidden ? 'eye' : 'eyeOff'} /></IconButton>
        <IconButton label="Fold every folder" tip="Fold every folder" disabled={open.size === 0} onClick={() => { setOpen(new Set()) }}><Icon name="collapseAll" /></IconButton>
      </div>
      {searchable && (
        <label className="mx-files-filter">
          <Icon name="search" size={13} />
          <input type="search" value={filter} placeholder="Filter files" aria-label="Filter files" spellCheck={false} onChange={(event) => { setFilter(event.target.value) }} onKeyDown={(event) => { if (event.key === 'Escape' && filter !== '') { event.stopPropagation(); setFilter('') } }} />
        </label>
      )}
      <nav className="mx-files-tree" aria-label="Files">
        {query !== '' && searchable
          ? <Found query={query} found={found} changed={changed} file={files.openPath} hidden={hidden} onPick={pick} onMenu={menuOf} />
          : <Folder term={term} machine={machine} folder="" depth={0} tree={tree} />}
      </nav>
      {menu.popup}
    </div>
  )
}

/** A filter's matches: each file's name, then the folder it is in. */
function Found({ query, found, changed, file, hidden, onPick, onMenu }: { query: string; found: ReturnType<typeof useRepoQuery<{ paths: string[]; truncated: boolean }>>; changed: ReadonlyMap<string, ChangeKind>; file: string | null; hidden: boolean; onPick: (path: string) => void; onMenu: (event: MouseEvent, path: string) => void }) {
  if (found.isPending) return <Bars label="Looking for files" count={3} className="mx-files-wait" />
  if (found.isError) return <RepoError error={found.error} tab="files" onRetry={() => { void found.refetch() }} retrying={found.isFetching} />
  const paths = found.data.paths.filter((path) => hidden || !path.split('/').some(isHidden))
  if (paths.length === 0) return <p className="mx-inspect-note" role="status">{`No file matches “${query}”.`}</p>
  return (
    <ul className="mx-files-list" aria-label="Matching files">
      {paths.map((path) => (
        <li key={path}>
          <button type="button" className={`mx-files-row${path === file ? ' is-current' : ''}`} aria-current={path === file ? 'true' : undefined} style={{ paddingLeft: `${String(ROW_PAD_PX)}px` }} title={path} onClick={() => { onPick(path) }} onContextMenu={(event) => { onMenu(event, path) }}>
            <FileName name={baseName(path)} />
            <span className="mx-files-where">{folderOf(path)}</span>
            {changed.has(path) && <span className={`mx-files-mark is-${changed.get(path)?.tone ?? 'edit'}`} title={changed.get(path)?.word}>{changed.get(path)?.letter}</span>}
          </button>
        </li>
      ))}
    </ul>
  )
}

/** One folder's entries, hidden ones left out unless asked for; a folder inside it that is open reads and shows its own. */
function Folder({ term, machine, folder, depth, tree }: { term: number; machine: number; folder: string; depth: number; tree: TreeState }) {
  const listing = useRepoQuery(term, ['tree', folder, ...(machine === LOCAL_MACHINE ? [] : [machine])], () => repoTree(term, folder || null, machine))
  if (listing.isPending) return depth === 0 ? <Bars label="Reading the files" count={TREE_BARS} className="mx-files-wait" /> : null
  if (listing.isError) return <RepoError error={listing.error} tab="files" onRetry={() => { void listing.refetch() }} retrying={listing.isFetching} />
  const { open, hidden, file, changed, marked, onToggle, onPick, onMenu } = tree
  const indent = { paddingLeft: `${String(ROW_PAD_PX + depth * LEVEL_PAD_PX)}px` }
  return (
    <ul className="mx-files-list">
      {listing.data.filter((entry) => hidden || !isHidden(entry.name)).map((entry) => {
        const path = joinPath(folder, entry.name)
        const dim = isHidden(entry.name) ? ' is-hidden-file' : ''
        if (!entry.is_directory) {
          const kind = changed.get(path)
          return (
            <li key={entry.name}>
              <button type="button" className={`mx-files-row${dim}${path === file ? ' is-current' : ''}`} aria-current={path === file ? 'true' : undefined} style={indent} onClick={() => { onPick(path) }} onContextMenu={(event) => { onMenu(event, path) }}>
                <Guides depth={depth} />
                <span className="mx-files-twist" aria-hidden="true" />
                <FileName name={entry.name} />
                {kind !== undefined && <span className={`mx-files-mark is-${kind.tone}`} title={kind.word}>{kind.letter}</span>}
              </button>
            </li>
          )
        }
        const isOpen = open.has(path)
        return (
          <li key={entry.name}>
            <button type="button" className={`mx-files-row is-folder${dim}`} style={indent} aria-expanded={isOpen} onClick={() => { onToggle(path) }}>
              <Guides depth={depth} />
              <span className={`mx-files-twist${isOpen ? ' is-open' : ''}`} aria-hidden="true"><Icon name="chevronDown" size={11} /></span>
              <span className="mx-files-folder" aria-hidden="true"><Icon name="folderFill" size={13} /></span>
              <span className="mx-files-name">{entry.name}</span>
              {marked.has(path) && !isOpen && <span className="mx-files-dot" role="img" aria-label="Holds changed files" />}
            </button>
            {isOpen && <Folder term={term} machine={machine} folder={path} depth={depth + 1} tree={tree} />}
          </li>
        )
      })}
    </ul>
  )
}
