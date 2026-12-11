import { useCallback, useEffect, useMemo, useState } from 'react'
import { readOpenedProjects, writeOpenedProjects } from '@/data/openedProjects'
import { closeProject, groupByProject, openProject, sessionsPlacedIn, sameProject, type CloseResult, type MachineProjects, type OpenedProject } from './model/openedProjects'
import type { SessionView } from './model/session'

/** The window's opened projects: the saved list, each machine's projects with their sessions, and the one to show. */
export type OpenedProjects = {
  /** Every opened project in the order it was opened, the ones a session needed included. This is what is saved. */
  readonly opened: readonly OpenedProject[]
  /** Each machine's projects with their sessions (`groupByProject`), this computer first: what the sidebar draws. */
  readonly machines: readonly MachineProjects[]
  /**
   * The project the sidebar is asked to show and select: the last one opened, or picked with `select`. Null for none.
   * Compare it with `sameProject`, not by identity.
   */
  readonly selected: OpenedProject | null
  /** Counts every `open`, so one of the project already selected is told from none. */
  readonly asked: number
  /**
   * Adds `project` and saves the list, unless its folder is open already (in any spelling); either way the entry that
   * stands for it is selected and given back.
   */
  readonly open: (project: OpenedProject) => OpenedProject
  readonly select: (project: OpenedProject | null) => void
  /**
   * Takes `project` off the list and saves it, unselecting it if it was selected. Refused, changing nothing, while a
   * listed session is in it (`closeProject`): the result says which, for the caller to tell the person.
   */
  readonly close: (project: OpenedProject) => CloseResult
  /**
   * Takes `project` off the list as soon as no listed session is in it: for a close whose sessions are still stopping.
   * Ended sessions count too, since one still listed would open the project again.
   */
  readonly closeOnceEmpty: (project: OpenedProject) => void
}

/**
 * The window's one opened-projects state: `useWorkspaceState` owns it, everything else reads it with `useOpenedProjects`.
 * A session whose project is not open opens it, and that is saved too, so a project a session started in is kept after
 * the session ends; one in this computer's start folder (`looseFolder`), or in another machine's home folder
 * (`homes`, by the machine's name in lower case), opens none and is listed under No project, and one that changes folder moves with it.
 * While the start folder is not known yet (null: the home folder has not been read), or the home folder of a machine
 * with a session (`homesKnown` false), nothing a session needs is saved, so a session there is never kept as a project
 * for the moment before it is.
 */
export function useOpenedProjectsState(sessions: readonly SessionView[], looseFolder: string | null, homes: ReadonlyMap<string, string> = NO_HOMES, homesKnown = true): OpenedProjects {
  const [stored] = useState<readonly OpenedProject[]>(readOpenedProjects)
  const [saved, setSaved] = useState(stored)
  const [selected, setSelected] = useState<OpenedProject | null>(null)
  const [asked, setAsked] = useState(0)
  const grouping = useMemo(() => groupByProject(sessions, saved, { local: looseFolder ?? '', homes }), [sessions, saved, looseFolder, homes])
  const known = looseFolder !== null && homesKnown
  // Only a git repository is kept once its sessions leave it: any other folder a terminal passes through is listed
  // while one is in it. `kept` holds all of `saved`, so this settles after one adjustment.
  const kept = grouping.opened.filter((project) => saved.includes(project) || sessionsPlacedIn(project, sessions, grouping.opened).some((session) => session.repoRoot !== null))
  if (known && kept.length !== saved.length) setSaved(kept)
  // Not the list as it was read: a record this version could not read stays untouched until something is opened.
  useEffect(() => { if (saved !== stored) writeOpenedProjects(saved) }, [saved, stored])
  const { opened, machines } = grouping
  const open = useCallback((project: OpenedProject) => {
    const entry = openProject(opened, project).project
    // From the newest list, not this render's: an open that waited on a machine must not drop what was added meanwhile.
    setSaved((current) => openProject(current, entry).opened)
    setSelected(entry)
    setAsked((count) => count + 1)
    return entry
  }, [opened])
  const close = useCallback((project: OpenedProject) => {
    const result = closeProject(opened, project, sessions)
    if (!result.ok) return result
    // From the newest list, as `open` does; the check above is this render's, which is what the person was shown.
    setSaved((current) => current.filter((candidate) => !sameProject(candidate, project)))
    setSelected((current) => (current !== null && sameProject(current, project) ? null : current))
    return result
  }, [opened, sessions])
  const [emptying, setEmptying] = useState<readonly OpenedProject[]>([])
  const closeOnceEmpty = useCallback((project: OpenedProject) => { setEmptying((current) => [...current, project]) }, [])
  // Adjusted while rendering, as the grouping is above: a project whose last session has gone leaves in the same render.
  const emptied = emptying.filter((project) => !machines.some((machine) => machine.projects.some((entry) => entry.sessions.length > 0 && sameProject(entry.project, project))))
  if (emptied.length > 0) {
    const done = (candidate: OpenedProject) => emptied.some((project) => sameProject(candidate, project))
    setSaved((current) => current.filter((candidate) => !done(candidate)))
    setSelected((current) => (current !== null && done(current) ? null : current))
    setEmptying((current) => current.filter((candidate) => !done(candidate)))
  }
  return { opened, machines, selected, asked, open, select: setSelected, close, closeOnceEmpty }
}

const NO_HOMES: ReadonlyMap<string, string> = new Map()
