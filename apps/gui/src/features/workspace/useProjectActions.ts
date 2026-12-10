import { useCallback, useState, type ComponentProps } from 'react'
import type { OpenWorktreeDialog } from './components/OpenWorktreeDialog'
import type { ProjectActions } from './components/projectMenu'
import { sameProject, type OpenedProject } from './model/openedProjects'
import { worktreeSourceOf } from './model/projectActions'
import type { SessionView } from './model/session'
import { rowTitle } from './model/sidebar'
import { confirmAsk } from '@/features/confirm/confirm'
import { useWorkspace } from './workspaceContext'

/**
 * The session a project heading's New worktree is made from, null while that dialog is closed. Kept apart from the window's
 * `worktreeFrom`: opened from a project, the dialog names the branch from no session's task and offers to move no chat,
 * since the session only lends its repository.
 */
export function useProjectWorktreeState() {
  return useState<SessionView | null>(null)
}

/** The project whose Open worktree dialog is open, with its machine and the name its heading gives it; null while closed. */
export type OpenWorktreeFor = { machine: number; project: OpenedProject; name: string }

export function useOpenWorktreeState() {
  return useState<OpenWorktreeFor | null>(null)
}

/**
 * What a project heading's menus do in this window, for `Sidebar`'s `projectActions`. `afterPick` runs first, so the
 * overlay sidebar of a narrow window gets out of the way.
 */
export function useProjectActions(): (afterPick: () => void) => ProjectActions {
  const { setProjectWorktreeFrom, setOpenWorktreeFor, setWorktreeIn, openedProjects, newTerminal, confirm, copyText, showFilesOf, endSessions } = useWorkspace()
  const { close, closeOnceEmpty, machines } = openedProjects
  // What a close stops: the project's listed sessions.
  const sessionsOf = useCallback((project: OpenedProject) => machines.flatMap((entry) => entry.projects).find((entry) => sameProject(entry.project, project))?.sessions ?? [], [machines])
  return useCallback((afterPick: () => void): ProjectActions => {
    // One question for the whole project, Close project's: its running sessions are named in it and stop with it.
    const askToClose = (name: string, listed: readonly SessionView[], run: () => void) => {
      confirm(confirmAsk('close-project', { name, running: listed.filter((session) => !session.ended).map(rowTitle) }), run)
    }
    // Ended sessions close too, since a listed session would open the project again; an empty project leaves at once.
    const endAndClose = (project: OpenedProject, listed: readonly SessionView[]) => {
      if (listed.length === 0) {
        close(project)
        return
      }
      endSessions(listed.map((session) => session.id))
      closeOnceEmpty(project)
    }
    return {
      onNewWorktree: (machine, project, from) => {
        afterPick()
        if (from === null) setWorktreeIn({ machine, folder: project.folder, name: project.folder.split(/[\\/]/).filter(Boolean).at(-1) ?? project.folder })
        else setProjectWorktreeFrom(from)
      },
      onNewTerminal: (machine, project) => { afterPick(); newTerminal(machine, project.folder) },
      onOpenWorktree: (machine, project, name) => { afterPick(); setOpenWorktreeFor({ machine, project, name }) },
      onCopyPath: (project) => { copyText(project.folder, 'Path') },
      onShowFiles: (sessionId) => { afterPick(); showFilesOf(sessionId) },
      onClose: (project, name) => {
        const listed = sessionsOf(project)
        askToClose(name, listed, () => {
          endAndClose(project, listed)
        })
      },
    }
  }, [setWorktreeIn, setProjectWorktreeFrom, setOpenWorktreeFor, close, closeOnceEmpty, sessionsOf, endSessions, confirm, newTerminal, copyText, showFilesOf])
}

/**
 * The open Open worktree dialog's props, null while it is closed. A pick closes it: a worktree starts the draft there, one
 * in use shows its session, and New worktree hands over to that dialog, made from the project's session as its heading's is.
 */
export function useOpenWorktreeDialog(): ComponentProps<typeof OpenWorktreeDialog> | null {
  const { openWorktreeFor, setOpenWorktreeFor, setProjectWorktreeFrom, setWorktreeIn, newTerminal, sessions, showSessionById, openedProjects } = useWorkspace()
  if (openWorktreeFor === null) return null
  const { machine, project, name } = openWorktreeFor
  const placed = openedProjects.machines.flatMap((entry) => entry.projects).find((entry) => sameProject(entry.project, project))
  const from = worktreeSourceOf(placed?.sessions ?? [])
  const done = () => { setOpenWorktreeFor(null) }
  return {
    machine,
    project,
    name,
    sessions,
    onNewWorktree: () => {
      done()
      if (from === null) setWorktreeIn({ machine, folder: project.folder, name })
      else setProjectWorktreeFrom(from)
    },
    onStart: (folder) => { done(); newTerminal(machine, folder) },
    onShow: (sessionId) => { done(); showSessionById(sessionId) },
    onCancel: done,
  }
}
