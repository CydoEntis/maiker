import { useEffect, useState } from 'react'
import { listenSharedSettings, requestSharedSettings, setWorktreeSetting, type WorktreeSettingKey } from '@/api/sharedSettings'
import { Switch } from '@/components/ui/switch'
import { errorMessage } from '@/lib/error-message'
import { Card, Row } from './DesktopSettings'

type Said = Record<WorktreeSettingKey, boolean>

/**
 * Whether an agent started in a git project gets its own worktree, and where that worktree branches from. Both are this
 * computer's daemon's (`[worktree] per_agent` and `base_on_default`), shared with the terminal app: the page shows what
 * the daemon says, asks it for a change, and shows the change only once the daemon says it.
 */
export function WorktreesSection() {
  const [said, setSaid] = useState<Said | null>(null)
  const [failure, setFailure] = useState<string | null>(null)

  useEffect(() => {
    let stop: (() => void) | undefined
    let stopped = false
    void listenSharedSettings((shared) => {
      setSaid({ worktree_per_agent: shared.worktree_per_agent, worktree_from_default: shared.worktree_from_default })
      setFailure(null)
    })
      .then((unlisten) => {
        if (stopped) unlisten()
        else stop = unlisten
        return requestSharedSettings()
      })
      .catch((error: unknown) => { setFailure(errorMessage(error, 'Could not read the worktree settings')) })
    return () => {
      stopped = true
      stop?.()
    }
  }, [])

  const change = (key: WorktreeSettingKey, value: boolean) => {
    setFailure(null)
    setWorktreeSetting(key, value).catch((error: unknown) => { setFailure(errorMessage(error, 'Could not save that')) })
  }

  return (
    <Card title="Worktrees" foot="These are this computer's settings. Sessions on another machine follow that machine's own. A folder that is not a git project is never given a worktree.">
      <Row label="Own worktree for new sessions" detail="An agent you start in a git project's own folder runs in a new worktree, so two sessions never edit the same files.">
        <Switch aria-label="Own worktree for new sessions" disabled={said === null} checked={said?.worktree_per_agent ?? false} onCheckedChange={(value) => { change('worktree_per_agent', value) }} />
      </Row>
      <Row label="Branch from the default branch" detail="A new worktree starts from the project's default branch, not from wherever its folder is now.">
        <Switch aria-label="Branch from the default branch" disabled={said === null} checked={said?.worktree_from_default ?? false} onCheckedChange={(value) => { change('worktree_from_default', value) }} />
      </Row>
      {said === null && failure === null && <p className="mx-scard-note">Waiting for the Maiker service to say them.</p>}
      {failure !== null && <p className="mx-commit-error" role="alert">{failure}</p>}
    </Card>
  )
}
