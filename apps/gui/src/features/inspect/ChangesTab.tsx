import { useState, type CSSProperties, type MouseEvent } from 'react'
import { SkeletonLines } from '@/components/ui/skeleton'
import { LOCAL_MACHINE } from '@/api/machines'
import { Collapse } from '@/features/workspace/components/Collapse'
import { Icon } from '@/features/workspace/components/glyphs'
import { PickBox } from '@/features/workspace/components/SessionPicker'
import { repoDiff, repoDiffRange, repoSnapshots, repoStatus, type RepoDiff } from './api'
import { groupByFolder, selectionOf, type FolderGroup } from './changeGroups'
import { changeKind } from './changeKind'
import { ChangesBar } from './ChangesBar'
import { CommitBar, type ChangeActions } from './CommitBar'
import { discardingOf, type FileActions, useFileMenu } from './fileMenu'
import type { FilesProject } from './FilesTab'
import { RepoError } from './RepoError'
import { RewindDialog } from './RewindDialog'
import { turnRange, type MissingSnapshot, type SnapshotRange, type TurnSpan } from './turnRange'
import { messageOf, useRepoQuery } from './useRepoQuery'

export const CHANGES_REFRESH_MS = 4000

type ChangedFile = RepoDiff['files'][number]
/** A path's last part, the name its row shows under its folder's heading. */
const nameOf = (path: string): string => path.slice(path.lastIndexOf('/') + 1)

/** A turn whose changes are asked for instead of the whole working tree; `turn` is null when its times are unknown. */
export type TurnScope = { turn: TurnSpan | null; onAllChanges: () => void }

/**
 * The diff to list: the working tree against HEAD, or, for a turn, the diff between the snapshots around it. A turn
 * whose snapshots cannot be picked falls back to the working tree and says why.
 */
function useScopedDiff(term: number, scope: TurnScope | undefined, machine: number) {
  const local = machine === LOCAL_MACHINE
  // The daemon's snapshots are read on this computer only, so a turn on another machine shows its working tree.
  const turn = local ? scope?.turn ?? null : null
  // Keyed by the turn: a list read before a later turn ended would not hold that turn's end snapshot.
  const snapshots = useRepoQuery(term, ['snapshots', 'turn', turn?.startedAtMs, turn?.endedAtMs], () => repoSnapshots(term), false, turn !== null)
  const picked = turn !== null && snapshots.data ? turnRange(snapshots.data, turn) : null
  const range = picked !== null && 'from' in picked ? picked : null
  const query = useRepoQuery(
    term,
    range ? ['range', range.from, range.to] : ['diff', ...(local ? [] : [machine])],
    () => (range ? repoDiffRange(term, range.from, range.to) : repoDiff(term, null, machine)),
    range ? false : CHANGES_REFRESH_MS,
  )
  const waiting = turn !== null && (snapshots.isPending || snapshots.isFetching)
  if (scope === undefined || waiting || range !== null) return { query, waiting, range, shown: range === null ? 'tree' as const : 'turn' as const, why: null }
  const why = local ? fallbackReason(turn, snapshots.isError ? snapshots.error : null, picked) : "a turn's changes are only read on this computer"
  return { query, waiting, range, shown: 'tree' as const, why }
}

/** Why a turn's changes row shows the whole working tree instead. */
function fallbackReason(turn: TurnSpan | null, error: unknown, picked: MissingSnapshot | SnapshotRange | null): string {
  if (turn === null) return 'this turn has no times to find its snapshots by'
  if (error !== null) return `couldn't read the snapshots: ${messageOf(error)}`
  return picked !== null && 'missing' in picked && picked.missing === 'after' ? 'no snapshot from after this turn is kept' : 'no snapshot from before this turn is kept'
}

function ScopeLine({ shown, why, onAllChanges }: { shown: 'tree' | 'turn'; why: string | null; onAllChanges: () => void }) {
  if (shown === 'tree') return <p className="mx-changes-scope">Whole working tree · {why}</p>
  return (
    <div className="mx-changes-scope">
      <h3>This turn's changes</h3>
      <button type="button" className="mx-inspect-action" onClick={onAllChanges}>All changes</button>
    </div>
  )
}

type Props = {
  term: number
  /** The machine the pane is on (0: this computer), whose daemon is asked. */
  machine?: number
  /** The branch the checkout is on, shown above the files. */
  branch?: string
  /** The session's project, whose colour fills the ticked boxes, the folder guides and Commit. */
  project?: FilesProject | undefined
  /** Opens a changed file's diff in the file pane, and the file's right-click menu. */
  files: FileActions
  /** The commit bar: Commit, the remote button and Create PR, run where the checkout is. */
  actions?: ChangeActions
  /** A turn's changes row opened the tab: show what that turn changed. */
  scope?: TurnScope
  onNotice: (text: string) => void
}

/** How a row's ticking works: absent beside one turn's changes, where nothing is committed. */
type Ticking = { isTicked: (path: string) => boolean; set: (paths: readonly string[], on: boolean) => void }

type RowActions = {
  current: (path: string) => boolean
  onPick: (file: ChangedFile) => void
  onMenu: (event: MouseEvent, file: ChangedFile) => void
  /** Discards the file's changes, after asking; absent where nothing can be discarded. */
  onDiscard?: ((file: ChangedFile) => void) | undefined
}

function FileRow({ file, ticking, actions }: { file: ChangedFile; ticking: Ticking | null; actions: RowActions }) {
  const kind = changeKind(file.patch)
  const name = nameOf(file.path)
  const current = actions.current(file.path)
  const discard = actions.onDiscard
  return (
    <div className="mx-changes-line" data-deleted={kind.letter === 'D'}>
      {ticking !== null && <PickBox checked={ticking.isTicked(file.path)} label={`Commit ${file.path}`} onChange={() => { ticking.set([file.path], !ticking.isTicked(file.path)) }} />}
      <button type="button" className={`mx-changes-row${current ? ' is-current' : ''}`} aria-current={current ? 'true' : undefined} title={file.path} onClick={() => { actions.onPick(file) }} onContextMenu={(event) => { actions.onMenu(event, file) }}>
        <span className={`mx-changes-letter is-${kind.tone}`} title={kind.word}>{kind.letter}</span>
        <span className="mx-changes-name">{name}</span>
        <span className="mx-changes-count">
          {file.additions > 0 && <span className="is-add">+{file.additions}</span>}
          {file.deletions > 0 && <span className="is-remove">−{file.deletions}</span>}
        </span>
      </button>
      {discard !== undefined && (
        <button type="button" className="mx-changes-discard" aria-label={`Discard changes to ${file.path}`} title="Discard changes…" onClick={() => { discard(file) }}>
          <Icon name="restart" size={13} />
        </button>
      )}
    </div>
  )
}

/** One folder of changed files: its box ticks all of them, the rest of its heading folds them under a guide in the project's colour. */
function FolderRows({ group, open, onFold, ticking, actions }: { group: FolderGroup<ChangedFile>; open: boolean; onFold: () => void; ticking: Ticking | null; actions: RowActions }) {
  const paths = group.files.map((file) => file.path)
  const ticked = ticking === null ? 0 : paths.filter(ticking.isTicked).length
  const whole = ticked === paths.length
  const label = group.folder === '' ? 'the project’s top folder' : group.folder
  return (
    <li className="mx-changes-group" role="group" aria-label={label}>
      <div className="mx-changes-folder">
        {ticking !== null && <PickBox checked={whole} partial={ticked > 0 && !whole} label={`Commit every file in ${label}`} onChange={() => { ticking.set(paths, !whole) }} />}
        <button type="button" className="mx-changes-folder-fold" aria-expanded={open} onClick={onFold}>
          <span className="mx-changes-folder-icon" aria-hidden="true"><Icon name="folderFill" size={13} /></span>
          <span className="mx-changes-folder-name" title={group.folder === '' ? undefined : group.folder}>{group.folder === '' ? '/' : group.folder}</span>
          <span className="mx-changes-folder-count">{paths.length}</span>
          <span className={`mx-pick-caret${open ? '' : ' is-shut'}`} aria-hidden="true"><Icon name="chevronDown" /></span>
        </button>
      </div>
      <Collapse open={open}>
        <ul className="mx-changes-guide">
          {group.files.map((file) => <li key={file.path}><FileRow file={file} ticking={ticking} actions={actions} /></li>)}
        </ul>
      </Collapse>
    </li>
  )
}

/** The session's uncommitted changes: the changed files by folder, with the commit under them. A file's diff opens in the file pane. */
export function ChangesTab({ term, machine = LOCAL_MACHINE, branch, project, files: fileActions, actions: treeActions, scope, onNotice }: Props) {
  // Each machine numbers its own panes, so another machine's answers are kept under its number too.
  const elsewhere = machine === LOCAL_MACHINE ? [] : [machine]
  const { query, waiting, range, shown, why } = useScopedDiff(term, scope, machine)
  const menu = useFileMenu('changes', fileActions)
  // A commit takes the working tree, so it is not offered beside one turn's changes.
  const actions = shown === 'turn' ? undefined : treeActions
  // How far the branch is from its upstream, for the remote button; without it (an error, no upstream) the branch reads as level.
  const status = useRepoQuery(term, ['status', ...elsewhere], () => repoStatus(term, machine), CHANGES_REFRESH_MS)
  // Files unticked, so left out of the commit; every changed file starts ticked.
  const [skipped, setSkipped] = useState<ReadonlySet<string>>(() => new Set())
  const [folded, setFolded] = useState<ReadonlySet<string>>(() => new Set())
  const [rewindOpen, setRewindOpen] = useState(false)
  if (waiting || query.isPending) return <SkeletonLines label="Reading changes" lines={5} className="mx-inspect-note" />
  if (query.isError) return <RepoError error={query.error} tab="changes" onRetry={() => { void query.refetch() }} retrying={query.isFetching} />
  const { files } = query.data
  const chosen = files.filter((file) => !skipped.has(file.path))
  const everything = chosen.length === files.length
  const selection = selectionOf(files, skipped, query.data)
  const ticking: Ticking | null = actions
    ? {
        isTicked: (path) => !skipped.has(path),
        set: (paths, on) => {
          setSkipped((current) => {
            const next = new Set(current)
            for (const path of paths) {
              if (on) next.delete(path)
              else next.add(path)
            }
            return next
          })
        },
      }
    : null
  const fold = (folder: string) => {
    setFolded((current) => {
      const next = new Set(current)
      if (!next.delete(folder)) next.add(folder)
      return next
    })
  }
  // A file of one turn's changes opens as that turn's diff, so the pane shows what the row counted.
  const how = range === null ? {} : { range }
  const menuFile = (file: ChangedFile) => ({ path: file.path, changed: true, deleted: changeKind(file.patch).letter === 'D', added: changeKind(file.patch).letter === 'A', range: range ?? undefined })
  const discard = actions !== undefined ? fileActions.onDiscard : undefined
  const rowActions: RowActions = {
    current: (path) => path === fileActions.openPath,
    onPick: (file) => { fileActions.onOpen(file.path, 'changes', how) },
    onMenu: (event, file) => { menu.open(event, menuFile(file)) },
    onDiscard: discard === undefined ? undefined : (file) => { discard(discardingOf(menuFile(file))) },
  }
  const reread = () => { void query.refetch(); void status.refetch() }
  const ahead = status.data?.ahead ?? 0
  return (
    <div className="mx-changes" style={project === undefined ? undefined : { '--project': project.colour } as CSSProperties}>
      <ChangesBar term={term} machine={machine} branch={status.data?.branch ?? branch} ahead={ahead} behind={status.data?.behind ?? 0} actions={treeActions} onChanged={reread} onNotice={onNotice} />
      {scope && <ScopeLine shown={shown} why={why} onAllChanges={scope.onAllChanges} />}
      <div className="mx-changes-rewind">
        <button type="button" className="mx-inspect-action" onClick={() => { setRewindOpen(true) }}>Rewind to before a turn…</button>
      </div>
      {rewindOpen && <RewindDialog term={term} machine={machine} onNotice={onNotice} onClose={() => { setRewindOpen(false) }} />}
      {files.length > 0 ? (
        <>
          <div className="mx-changes-all">
            {ticking !== null && <PickBox checked={everything} partial={chosen.length > 0 && !everything} label="Commit every changed file" onChange={() => { ticking.set(files.map((file) => file.path), !everything) }} />}
            <span className="mx-changes-all-count">{ticking === null ? `${String(files.length)} changed` : selection.label}</span>
            <span className="mx-changes-count">
              {selection.additions > 0 && <span className="is-add">+{selection.additions}</span>}
              {selection.deletions > 0 && <span className="is-remove">−{selection.deletions}</span>}
            </span>
          </div>
          <ul className="mx-changes-list" aria-label="Changed files">
            {groupByFolder(files).map((group) => (
              <FolderRows key={group.folder} group={group} open={!folded.has(group.folder)} onFold={() => { fold(group.folder) }} ticking={ticking} actions={rowActions} />
            ))}
            {query.data.truncated && <li className="mx-inspect-note">Showing {files.length} of {query.data.total_files} files.</li>}
          </ul>
        </>
      ) : (
        <div className="mx-changes-none">
          <strong>{shown === 'turn' ? 'This turn left the files as they were' : 'Nothing to commit'}</strong>
          <span>Files the agent edits show up here. Pick one to read its diff beside the terminal.</span>
        </div>
      )}
      {menu.popup}
      {actions && <CommitBar {...actions} files={files.length} chosen={chosen} everything={everything} onChanged={reread} onNotice={onNotice} />}
    </div>
  )
}
