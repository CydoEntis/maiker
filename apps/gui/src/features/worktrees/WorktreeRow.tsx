import { useQueryClient } from '@tanstack/react-query'
import { useState } from 'react'
import { LOCAL_MACHINE } from '@/api/machines'
import { Button } from '@/components/ui/button'
import { Bone } from '@/components/ui/bones'
import { Tag } from '@/components/ui/tag'
import type { RepoWorktree } from '@/features/inspect/api'
import { messageOf } from '@/features/inspect/useRepoQuery'
import { mergeWorktree, recreateWorktree, removeWorktrees } from './api'
import { ageWords, inUseWords, lossOfRemoving, mergeBlock, standingTag, standingTone, standingWords } from './worktreeAdvice'
import { REMOVE_UNANSWERED, settleUnanswered, standingKey, useStanding } from './worktreeQueries'

type Props = {
  entry: RepoWorktree
  /** The main checkout's folder, where a missing worktree is made again from. */
  main: string | null
  machine: number
  onChanged: () => void
  /** The row says in full why the worktree is still there, not only how long it has been quiet. */
  detailed?: boolean
  /** How many of the window's sessions work in it; with any, it cannot be removed. */
  sessions?: number
}

/** What Merge and Recreate say on another machine's worktree: they run this computer's git. */
const HERE_ONLY = 'This runs git on this computer, so it is not offered for another machine'

/** One worktree of the project: its branch, where it stands, and Merge / Remove, or Recreate when its folder is gone. */
export function WorktreeRow({ entry, main, machine, onChanged, detailed = false, sessions = 0 }: Props) {
  const standing = useStanding(machine, main, entry.path)
  const here = machine === LOCAL_MACHINE
  const client = useQueryClient()
  const [busy, setBusy] = useState(false)
  const [sure, setSure] = useState(false)
  const [note, setNote] = useState<string | null>(null)
  const refresh = () => {
    void client.invalidateQueries({ queryKey: standingKey(machine, entry.path) })
    onChanged()
  }
  const run = (work: () => Promise<string | null>) => {
    setBusy(true)
    setNote(null)
    work()
      .then((said) => { setNote(said) })
      .catch((error: unknown) => { setNote(messageOf(error)) })
      .finally(() => { setBusy(false); setSure(false); refresh() })
  }
  if (standing.isError) return <li className="mx-wt-row"><strong>{entry.branch}</strong><span className="mx-wt-age">{messageOf(standing.error)}</span></li>
  // The name shows at once, over bars the shape of what is still being read, so nothing moves when it arrives.
  if (!standing.data) {
    return (
      <li className="mx-wt-row">
        <strong title={entry.path}>{entry.branch}</strong>
        <span className="mx-wt-tag" aria-hidden="true"><Bone width="52px" tall /></span>
        <span className="mx-wt-age" role="status" aria-label="Reading"><Bone width="72%" /></span>
      </li>
    )
  }
  const data = standing.data
  if (data.missing) {
    return (
      <li className="mx-wt-row">
        <strong title={entry.path}>{entry.branch}</strong>
        <span className="mx-wt-tag"><Tag tone="err">{standingTag(data)}</Tag></span>
        {detailed && <span className="mx-wt-age">Its folder was deleted, but git still lists it.</span>}
        <span className="mx-wt-actions">
          <Button type="button" variant="ghost" size="sm" disabled={busy || !here || main === null || entry.branch.startsWith('(')} title={!here ? HERE_ONLY : entry.branch.startsWith('(') ? 'It was on no branch, so there is nothing to make it from.' : `Makes ${entry.branch} again at ${entry.path}`} onClick={() => { if (main !== null) run(() => recreateWorktree(main, entry.path, entry.branch, machine)) }}>Recreate</Button>
        </span>
        {note !== null && <small role="status" className="mx-wt-more">{note}</small>}
      </li>
    )
  }
  const loss = lossOfRemoving(data)
  const blocked = mergeBlock(data)
  const used = inUseWords(sessions)
  const remove = () => {
    run(async () => {
      const answer = await removeWorktrees([{ path: entry.path, force: data.dirty > 0 }], machine)
      if (!answer) {
        await settleUnanswered()
        return REMOVE_UNANSWERED
      }
      const [kept] = answer.kept
      return kept === undefined ? null : `Not removed: ${kept.why}`
    })
  }
  return (
    <li className={sure ? 'mx-wt-row is-asking' : 'mx-wt-row'}>
      <strong title={entry.path}>{entry.branch}</strong>
      <span className="mx-wt-tag"><Tag tone={standingTone(data)}>{standingTag(data)}</Tag></span>
      {detailed
        ? <span className="mx-wt-age">{used === '' ? standingWords(data) : `${used} · ${standingWords(data)}`}</span>
        : <span className="mx-wt-age" title={standingWords(data)}>{ageWords(data)}</span>}
      <span className="mx-wt-actions">
        <Button type="button" variant="ghost" size="sm" disabled={busy || !here || blocked !== null} title={!here ? HERE_ONLY : blocked ?? `Merge ${entry.branch} into the main checkout's branch (no fast-forward)`} onClick={() => { run(() => mergeWorktree(entry.path, machine)) }}>Merge</Button>
        {!sure && <Button type="button" variant="ghost" size="sm" disabled={busy || sessions > 0} title={sessions > 0 ? 'Close what runs in it first' : 'Removes the folder; the branch stays unless it is merged. Close what runs in it first'} onClick={() => { if (loss === null) remove(); else setSure(true) }}>Remove</Button>}
      </span>
      {sure && (
        <span className="mx-wt-more">
          <Button type="button" variant="ghost" size="sm" disabled={busy} onClick={() => { setSure(false) }}>Keep</Button>
          <Button type="button" variant="danger" size="sm" className="mx-wt-lose" disabled={busy} onClick={remove}>{`Lose ${loss ?? 'nothing'}? Remove`}</Button>
        </span>
      )}
      {note !== null && <small role="status" className="mx-wt-more">{note}</small>}
    </li>
  )
}
