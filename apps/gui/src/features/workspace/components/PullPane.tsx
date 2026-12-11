import { machineLabel } from '@/data/machineNicknames'
import { PullRequestSheet } from '@/features/pull-requests/PullRequestSheet'
import type { OpenPull } from '../model/pullSheet'
import { useWorkspace } from '../workspaceContext'

/** The open pull request's sheet, drawn where a file's is: inside the floating side panel, or over the terminals. */
export function PullPane({ pull, takeKeys = false }: { pull: OpenPull; takeKeys?: boolean }) {
  const { closePull, togglePullMax, focusedSession, signInGitHub, gitHubSignInsEnded } = useWorkspace()
  const named = focusedSession?.machineName == null ? null : machineLabel(focusedSession.machineName)
  return (
    <PullRequestSheet
      key={`${String(pull.machine)} ${pull.folder} ${String(pull.number)}`}
      folder={pull.folder}
      machine={pull.machine}
      number={pull.number}
      url={pull.url}
      where={named ?? 'this computer'}
      onSignInThere={() => { signInGitHub(pull.machine, named ?? '') }}
      signInsEnded={gitHubSignInsEnded}
      onClose={closePull}
      expand={{ on: pull.max, toggle: togglePullMax }}
      takeKeys={takeKeys}
    />
  )
}
