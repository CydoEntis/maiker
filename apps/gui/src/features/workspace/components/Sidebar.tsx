import { Fragment, useCallback, useState, type CSSProperties, type KeyboardEvent, type MouseEvent, type ReactNode } from 'react'
import { ArrowDownWideNarrow, FolderTree, Plus } from 'lucide-react'
import { IconButton } from '@/components/ui/icon-button'
import { Segmented, SegmentedItem } from '@/components/ui/radio-group'
import { useShortcutText, useTipWithKeys } from '@/features/shortcuts/platform'
import { StatusIcon } from '@/components/ui/status-icon'
import { helperDiff, helperLinks, helpersWord, helperSummary, summarySpoken } from '../model/helpers'
import { machineTitle, type MachineHead, type UpdateAction } from '../model/machines'
import { sameProject, type MachineProjects, type OpenedProject } from '../model/openedProjects'
import type { SessionView } from '../model/session'
import { projectColor, rowTitle } from '../model/sidebar'
import { helpersFoldKey, machineFoldKey, machineSections, NO_FILTER, priorityRows, sidebarOrder, type MachineSection, type ProjectGroup, type SessionNode, type SidebarGrouping, type SidebarSort } from '../model/sidebarTree'
import { useStillOrder } from './useStillOrder'
import { Collapse } from './Collapse'
import { Icon } from './glyphs'
import { machineMenuEntries, type MachineActions } from './machineMenu'
import { MachineDot, ReconnectButton } from './MachineStatus'
import { MachineTag } from './MachineTag'
import { MenuPopup, type MenuEntry } from './MenuPopup'
import { colourMenuEntry } from './colourMenu'
import { machineColourKey, projectColourKey } from '@/data/colourChoices'
import { isMenuKey } from './menuPoint'
import { projectContextMenu, projectPlusMenu, type ProjectActions, type ProjectTarget } from './projectMenu'
import { ProjectBadge } from './ProjectBadge'
import { RowHoverHost } from './RowHoverHost'
import { sessionMenuEntries } from './sessionMenu'
import { SessionRow } from './SessionRow'
import { SidebarRail } from './SidebarRail'
import { SidebarResizer } from './SidebarResizer'
import { useHeldRow } from './useHeldRow'
import { useHoverController } from './useHoverController'
import { useSidebarFolds } from './useSidebarFolds'

export type SidebarProps = {
  /** The docked column sliding in after it was hidden, or out as it hides (`useSidebarSlide`); absent at rest. */
  slide?: 'in' | 'out' | undefined
  /** Every session of every machine. */
  sessions: readonly SessionView[]
  /** The daemon has sent its first list; until then an empty list means "not known yet", not "none". */
  listed: boolean
  /** The configured machines: this computer first, then the others. */
  machines: readonly MachineHead[]
  /** Each machine's opened projects with their sessions (`useOpenedProjects().machines`): what the sidebar lists. */
  projects: readonly MachineProjects[]
  /** The project last opened or picked (`useOpenedProjects().selected`): it is unfolded when it changes. */
  selectedProject: OpenedProject | null
  /** How often a project was opened (`useOpenedProjects().asked`): opening the selected one again unfolds it again. */
  askedProjects?: number
  /** Every opened project in the order it was opened (`useOpenedProjects().opened`), for the Recent order. */
  opened: readonly OpenedProject[]
  /** How the projects are ordered, and how the filter menu changes it. */
  sort: SidebarSort
  onSort: (sort: SidebarSort) => void
  /** Sessions under their projects (the default), or in one list by state: needs you, working, done, idle. */
  grouping?: SidebarGrouping | undefined
  /** Flips the grouping; without it the sidebar offers no such button. */
  onGrouping?: ((grouping: SidebarGrouping) => void) | undefined
  /** The agent programs on this computer, for a project's `+` menu; null while that is unknown. */
  installedAgents: readonly string[] | null
  focusedId: string | null
  mode: 'docked' | 'rail'
  online: boolean
  canStart: boolean
  /** Where portalled menus mount, so they read the theme's colours. */
  portalContainer: HTMLElement | null
  /** Collapses the docked sidebar to the rail, or expands the rail (over the window when it is narrow). */
  onToggleRail: () => void
  side: 'left' | 'right'
  /** The docked sidebar's width in px, and how the user changes it by dragging its edge. */
  width: number
  onResize: (width: number) => void
  onResizeEnd: (width: number) => void
  onAddMachine: () => void
  /** The Machines button at the foot (`SidebarMachines`); without one the foot only adds a machine. */
  /** The agents' usage limits, above the foot. */
  usage?: ReactNode
  machinesMenu?: ReactNode
  /** Shows Open a project, starting nothing: a machine's folders, or every source when no machine is named (null). */
  /** A new terminal: on `machine`, or beside the session in front when null. */
  onNewTerminal: (machine: number | null) => void
  /** What a project heading's menus do; without it a heading only folds. */
  projectActions?: ProjectActions | undefined
  onMachineSettings: () => void
  /** Dials a machine that is not up again (by its real name). */
  onRetryMachine: (name: string) => void
  /** Opens ssh to a machine in a terminal, for a login that needs a password or a second code. */
  onSignInMachine: (machine: number, name: string) => void
  /** Copies the command a down machine's sentence names. */
  onCopyCommand: (command: string) => void
  /** Asks for a name of the user's own for another machine (by its real name). */
  onRenameMachine: (name: string) => void
  /** Installs or updates the app on a machine that needs it; the window asks first. */
  onUpdateMachine: (name: string, action: UpdateAction) => void
  onShowSession: (id: string) => void
  onRenameSession: (id: string | null) => void
  /** Opens the session's status history: every status change with what set it, and the reports ignored. */
  onStatusHistory?: (id: string) => void
  /** Opens the move of this session's agent to another machine. */
  onMoveToMachine?: (id: string) => void
  onCopyPath: (id: string) => void
  /** The pointer or keyboard is on this session's row (`null`: it left), so its chat can be read ahead of a click. */
  onHoverSession?: ((id: string | null) => void) | undefined
  /** Makes a worktree off this session's repository, with a session open in it. */
  onNewWorktree?: (id: string) => void
  /** Lists the worktrees of this session's project, to start a session in one. */
  onOpenWorktree?: (id: string) => void
  onEndSession: (id: string) => void
  onOpenSettings: () => void
  /** The foot's pull-request button: how many need the person across the opened projects, and what a press opens. */
  /** The update button, beside Settings; it draws nothing while no update waits. Given at the foot's size and at the rail's. */
  update?: { foot: ReactNode; rail: ReactNode } | undefined
  /** How far an install or update of each remote machine has got, by machine name, 0 to 100; absent when none runs. */
  updateProgress?: Readonly<Record<string, number>> | undefined
}

type OpenMenu = { title: string; at: { x: number; y: number }; items: MenuEntry[]; context?: ReactNode; /** The row or heading a right-click or the menu key opened it on. */ owner?: string }

/** The gap between a heading or a tag and the menu that opens under it. */
const MENU_GAP_PX = 4

/** Where a menu opens under what was pressed: its left edge, just below it. */
function under(element: Element): { x: number; y: number } {
  const box = element.getBoundingClientRect()
  return { x: box.left, y: box.bottom + MENU_GAP_PX }
}

/** What a row's card is placed beside: the row's own height, across the whole sidebar, so every card keeps one edge. */
function cardAnchor(row: HTMLElement): DOMRect {
  const box = row.getBoundingClientRect()
  const side = row.closest('.mx-sidebar')?.getBoundingClientRect() ?? box
  return new DOMRect(side.left, box.top, side.width, box.height)
}

export function Sidebar(props: SidebarProps) {
  const [resizing, setResizing] = useState(false)
  const className = `mx-sidebar mx-card${props.mode === 'rail' ? ' is-rail' : ''}${resizing ? ' is-resizing' : ''}${props.slide === undefined ? '' : ` is-sliding-${props.slide}`}`
  return (
    <nav aria-label="Sessions" className={className}>
      {props.mode === 'rail' ? <SidebarRail {...props} /> : <Expanded {...props} />}
      {props.mode === 'docked' && <SidebarResizer side={props.side} width={props.width} onResize={props.onResize} onResizeEnd={props.onResizeEnd} onDragging={setResizing} />}
    </nav>
  )
}

function Expanded(props: SidebarProps) {
  const tip = useTipWithKeys()
  const shortcutText = useShortcutText()
  const [menu, setMenu] = useState<OpenMenu | null>(null)
  // The card beside a row the pointer rests on. It follows a controller outside React state, so a hover never draws the rows.
  const hover = useHoverController()
  const endHover = () => { hover.leave() }
  const beginHover = (id: string, element: HTMLElement) => { hover.enter(id, () => cardAnchor(element)) }
  const held = useHeldRow(props.focusedId, props.sessions)
  const byPriority = props.grouping === 'priority'
  // The list holds still while the pointer or the keyboard is in it, so a row does not move as it is being clicked.
  const [pointerIn, setPointerIn] = useState(false)
  const [focusIn, setFocusIn] = useState(false)
  const inPriority = useStillOrder(byPriority ? priorityRows(props.machines, props.projects, held) : [], pointerIn || focusIn)
  const selected = props.selectedProject
  const order = sidebarOrder(props.machines, props.projects, NO_FILTER, held, props.sort, props.opened)
  const listedSelected = selected === null ? null : order.projects.find((group) => sameProject(group.project, selected)) ?? null
  // The project just opened or picked is unfolded, so its sessions show.
  const revealKeys = listedSelected === null ? [] : [listedSelected.key, machineFoldKey(listedSelected.head)]
  const folds = useSidebarFolds(selected === null ? null : `${selected.machineName ?? ''}\n${selected.folder}\n${String(props.askedProjects ?? 0)}`, revealKeys)

  // The machines a Reconnect is turning for, by name: their dots go amber with it.
  const [reconnecting, setReconnecting] = useState<ReadonlySet<string>>(() => new Set())
  const setSpin = useCallback((name: string, spinning: boolean) => {
    setReconnecting((current) => {
      if (current.has(name) === spinning) return current
      const next = new Set(current)
      if (spinning) next.add(name)
      else next.delete(name)
      return next
    })
  }, [])
  const rename = (id: string) => {
    endHover()
    props.onRenameSession(id)
  }
  const openMenu = (event: MouseEvent | KeyboardEvent, next: OpenMenu) => {
    event.preventDefault()
    event.stopPropagation()
    // Some web views also send a right-click for the menu key; the menu the key opened under the row stays where it is.
    if (next.owner !== undefined && menu?.owner === next.owner) return
    endHover()
    setMenu(next)
  }
  const sessionMenu = (session: SessionView, at: { x: number; y: number }): OpenMenu => ({
    owner: session.id,
    title: rowTitle(session),
    at,
    items: sessionMenuEntries(props, session, shortcutText('close'), { onRename: () => { rename(session.id) }, worktreeHint: shortcutText('new-worktree') }),
  })
  const machineActions: MachineActions = { onRetry: props.onRetryMachine, onSignIn: props.onSignInMachine, onCopyCommand: props.onCopyCommand, onRename: props.onRenameMachine, onUpdate: props.onUpdateMachine, onSettings: props.onMachineSettings, onNewTerminalOn: props.canStart ? props.onNewTerminal : undefined }

  const sections = machineSections(props.machines, order.projects)
  const machineTag = (head: MachineHead, name: string) => (
    <MachineTag head={head} reconnecting={reconnecting.has(name)} progress={props.updateProgress?.[name]} onMenu={(event) => { openMenu(event, { title: machineTitle(head), at: under(event.currentTarget), items: [...machineMenuEntries(head, name, machineActions), 'separator', colourMenuEntry(machineColourKey(name))] }) }} onUpdate={() => { const fix = head.updateAction; if (fix !== null) props.onUpdateMachine(name, fix) }} />
  )

  const targetOf = (group: ProjectGroup): ProjectTarget => ({
    machine: group.head.machine,
    machineLabel: machineTitle(group.head),
    remote: group.head.name !== null,
    project: group.project,
    name: group.name,
    sessions: group.sessions,
    canStart: props.canStart && !group.head.down,
    online: props.online,
    installed: props.installedAgents,
    loose: group.loose,
  })
  /** A project's menu, with its colour at the end; the No project group is no project, so it has none. */
  const projectMenu = (actions: NonNullable<SidebarProps['projectActions']>, group: ProjectGroup): MenuEntry[] => {
    const entries = projectContextMenu(actions, targetOf(group), shortcutText)
    return group.loose ? entries : [...entries, 'separator', colourMenuEntry(projectColourKey(group.name))]
  }
  /** A heading's parts that open a menu: its `+`, its right-click and its machine tag. Null where the window gave no actions. */
  const headOf = (group: ProjectGroup): HeadMenus => {
    const actions = props.projectActions
    const name = group.head.name
    return {
      onPlus: actions === undefined ? null : (event) => {
        const plus = projectPlusMenu(actions, targetOf(group), shortcutText)
        const row = event.currentTarget.closest('[data-project]') ?? event.currentTarget
        openMenu(event, { title: `New in ${group.name}`, at: under(row), items: plus.items, context: <><Icon name={name === null ? 'monitor' : 'server'} size={12} /><span>{plus.context}</span></> })
      },
      onContextMenu: actions === undefined ? undefined : (event) => { openMenu(event, { owner: group.key, title: group.name, at: { x: event.clientX, y: event.clientY }, items: projectMenu(actions, group) }) },
      onKeyDown: actions === undefined ? undefined : (event) => { if (isMenuKey(event)) openMenu(event, { owner: group.key, title: group.name, at: under(event.currentTarget), items: projectMenu(actions, group) }) },
      // Under a machine's heading the project does not say the machine again.
      tag: name === null || sections !== null ? null : machineTag(group.head, name),
    }
  }

  const links = helperLinks(props.sessions)
  const renderRow = (session: SessionView, nested: boolean, where?: string) => (
    <div key={session.id} className={`mx-sb-item${nested ? ' is-nested' : ''}`} role="listitem" onMouseEnter={(event) => { beginHover(session.id, event.currentTarget); props.onHoverSession?.(session.id) }} onMouseLeave={() => { endHover(); props.onHoverSession?.(null) }} onMouseDown={endHover} onFocus={() => { props.onHoverSession?.(session.id) }} onBlur={() => { props.onHoverSession?.(null) }}>
      <SessionRow
        session={session}
        selected={session.id === props.focusedId}
        starter={links.starterOf.get(session.id) ?? null}
        helpers={links.helpersOf.get(session.id) ?? null}
        diff={nested ? helperDiff(session) : null}
        where={where}
        onShow={() => { props.onShowSession(session.id) }}
        onRename={() => { rename(session.id) }}
        onContextMenu={(event) => { openMenu(event, sessionMenu(session, { x: event.clientX, y: event.clientY })) }}
        onMenuKey={(event) => { openMenu(event, sessionMenu(session, under(event.currentTarget))) }}
      />
    </div>
  )
  const renderRows = (rows: readonly SessionNode[]) => rows.map((node) => (
    <Fragment key={node.session.id}>
      {renderRow(node.session, false)}
      {node.helpers.length > 0 && (
        <HelperGroup lead={node.session} helpers={node.helpers} open={folds.isOpen(helpersFoldKey(node.session.id))} onToggle={() => { folds.toggle(helpersFoldKey(node.session.id)) }}>
          {node.helpers.map((helper) => renderRow(helper, true))}
        </HelperGroup>
      )}
    </Fragment>
  ))

  /** `offline`: its machine is not connected, so nothing can start there. */
  const renderProject = (group: ProjectGroup, offline = false) => (
    <Project key={group.key} group={group} offline={offline} open={folds.isOpen(group.key)} onToggle={() => { folds.toggle(group.key) }} menus={offline ? { ...headOf(group), onPlus: null } : headOf(group)}>
      {renderRows(group.rows)}
    </Project>
  )
  return (
    <div className="mx-sidebar-expanded">
      <div className="mx-sb-top">
        <IconButton large label="Hide sidebar" tip={tip('Hide sidebar', 'toggle-sidebar')} onClick={props.onToggleRail}><Icon name="panelLeft" /></IconButton>
        <span className="mx-sb-title">Sessions</span>
        <span className="mx-spacer" />
        {/* No search here: the title bar's search bar opens the command palette, the one search for the whole window. */}
        {props.onGrouping !== undefined && (
          // Both ways to list sessions are shown and the picked one is lit, so the control says what it is doing and what the other does.
          <Segmented aria-label="List sessions" value={byPriority ? 'priority' : 'project'} onValueChange={(value) => { props.onGrouping?.(value === 'priority' ? 'priority' : 'project') }}>
            <SegmentedItem value="project" title="By project: sessions under their projects" aria-label="By project" icon={<FolderTree size={14} strokeWidth={1.9} aria-hidden="true" />} />
            <SegmentedItem value="priority" title="By priority: needs you, working, done, idle" aria-label="By priority" icon={<ArrowDownWideNarrow size={14} strokeWidth={1.9} aria-hidden="true" />} />
          </Segmented>
        )}
        <IconButton large label="New session" tip={tip('New session', 'new-terminal')} disabled={!props.canStart} onClick={() => { props.onNewTerminal(null) }}><Plus strokeWidth={1.9} aria-hidden="true" /></IconButton>
      </div>
      <div className="mx-sb-body">
        <div className="mx-sb-list" onScroll={endHover} onPointerEnter={() => { setPointerIn(true) }} onPointerLeave={() => { setPointerIn(false) }} onFocusCapture={() => { setFocusIn(true) }} onBlurCapture={() => { setFocusIn(false) }}>
          {!props.listed && props.sessions.length === 0 && <p className="mx-sb-note">Looking for your sessions…</p>}
          {/* An empty window is the main area's to say ("Nothing running"); the sidebar does not say it a second time. */}
          {byPriority
            ? inPriority.map((row) => renderRow(row.session, false, row.project))
            : sections === null
            ? order.projects.map((group) => renderProject(group))
            : sections.map((section) => (
              <Machine key={section.key} section={section} open={folds.isOpen(section.key)} onToggle={() => { folds.toggle(section.key) }} tag={section.head.name === null ? null : machineTag(section.head, section.head.name)} onNewTerminal={section.head.down ? null : () => { props.onNewTerminal(section.head.machine) }} onReconnect={section.head.name === null ? null : () => { if (section.head.name !== null) props.onRetryMachine(section.head.name) }} onSpin={setSpin} canStart={props.canStart}>
                {section.projects.map((group) => renderProject(group, section.head.down))}
              </Machine>
            ))}
        </div>
      </div>
      {props.usage}
      <div className="mx-sb-foot">
        {/* The service's state is the title bar's chip, so the foot never says it a second time. */}
        {props.machinesMenu ?? <><IconButton large label="Add a remote machine" onClick={props.onAddMachine}><Icon name="serverPlus" /></IconButton><span className="mx-spacer" /></>}
        {props.update?.foot}
        <IconButton large label="Settings" tip={tip('Settings', 'settings')} onClick={props.onOpenSettings}><Icon name="gear" /></IconButton>
      </div>
      <RowHoverHost controller={hover} sessions={props.sessions} namesMachine={props.machines.some((head) => head.name !== null)} machines={props.machines} portalContainer={props.portalContainer} />
      {menu && <MenuPopup key={`${String(menu.at.x)},${String(menu.at.y)}`} title={menu.title} at={menu.at} items={menu.items} context={menu.context} portalContainer={props.portalContainer} onClose={() => { setMenu(null) }} />}
    </div>
  )
}

/**
 * One machine and its projects. Its icon carries a dot for whether it is connected (`MachineDot`); another machine's
 * name is its tag, which opens its menu. A machine that is not connected offers Reconnect at the end of its heading.
 * Folded, the heading carries the most urgent mark under it, so nothing that needs the person goes unseen. A terminal
 * starts there from the heading's `+`.
 */
function Machine({ section, open, onToggle, tag, onNewTerminal, onReconnect, onSpin, canStart, children }: { section: MachineSection; open: boolean; onToggle: () => void; tag: ReactNode; /** Null while the machine is down. */ onNewTerminal: (() => void) | null; /** Null for this computer. */ onReconnect: (() => void) | null; onSpin: (name: string, spinning: boolean) => void; canStart: boolean; children: ReactNode }) {
  const title = machineTitle(section.head)
  const state = section.mark === null || section.mark === 'idle' ? null : section.mark
  const empty = section.projects.length === 0
  const startWords = section.head.name === null ? 'New terminal here' : `New terminal on ${title}`
  return (
    <section className="mx-sb-machine" aria-label={title}>
      <div className="mx-sb-machine-head">
        <button type="button" className="mx-sb-machine-fold" aria-expanded={open} aria-label={`${title}${open || state === null ? '' : `, ${PROJECT_STATE_WORDS[state]}`}`} onClick={onToggle}>
          <span className={`mx-sb-caret${open ? ' is-open' : ''}`} aria-hidden="true"><Icon name="caret" /></span>
          {tag === null && <><MachineDot head={section.head}><Icon name="monitor" size={12} /></MachineDot><span>{title}</span></>}
        </button>
        {tag}
        <span className="mx-spacer" />
        {state !== null && !open && <span className="mx-sb-head-state" aria-hidden="true" title={PROJECT_STATE_WORDS[state]}><StatusIcon status={state} size={SUMMARY_MARK_PX} /></span>}
        {section.head.down && section.head.updateAction === null && onReconnect !== null && <ReconnectButton head={section.head} onReconnect={onReconnect} onSpin={onSpin} />}
        {onNewTerminal !== null && (
          <IconButton className="mx-sb-add" label={startWords} disabled={!canStart} onClick={onNewTerminal}><Icon name="plus" /></IconButton>
        )}
      </div>
      <Collapse open={open}>
        {empty ? !section.head.down && <p className="mx-sb-note">No projects yet</p> : children}
      </Collapse>
    </section>
  )
}

/** What opens a menu from a project heading. `onPlus` is null and `onContextMenu` absent where the window gave no actions. */
type HeadMenus = {
  onPlus: ((event: MouseEvent<HTMLElement>) => void) | null
  onContextMenu: ((event: MouseEvent) => void) | undefined
  /** The menu key on the heading opens the same menu under it. */
  onKeyDown: ((event: KeyboardEvent<HTMLElement>) => void) | undefined
  /** The machine tag of a project on another machine. */
  tag: ReactNode
}

/** The marks on a helper summary line, the size of a row's. */
const SUMMARY_MARK_PX = 14

/**
 * A lead's helpers, one step in under its row with a rule down their left edge. The first line is the summary and the
 * fold: how many there are and, at the right, the most urgent thing among them (how many need you, else that one works,
 * else that they are done), so a folded group still says whether it wants the person.
 */
function HelperGroup({ lead, helpers, open, onToggle, children }: { lead: SessionView; helpers: readonly SessionView[]; open: boolean; onToggle: () => void; children: ReactNode }) {
  const summary = helperSummary(helpers)
  const count = helpersWord(summary.count)
  const leadName = rowTitle(lead)
  return (
    <div className="mx-sb-helpers" role="listitem">
      <button type="button" className={`mx-sb-helpers-sum is-${summary.state}`} aria-expanded={open} aria-label={`${summarySpoken(summary)}, under ${leadName}`} onClick={onToggle}>
        <span className={`mx-sb-caret${open ? ' is-open' : ''}`} aria-hidden="true"><Icon name="caret" /></span>
        <span className="mx-sb-helpers-count">{count}</span>
        {summary.state !== 'idle' && (
          <span className="mx-sb-helpers-state">
            <StatusIcon status={summary.state} size={SUMMARY_MARK_PX} />
            {summary.state === 'needs' && summary.needs}
          </span>
        )}
      </button>
      {open && <div className="mx-sb-helpers-rows" role="list" aria-label={`Helpers of ${leadName}`}>{children}</div>}
    </div>
  )
}

/** `count` sessions as a heading's name says it. */
const sessionsWord = (count: number): string => `${String(count)} ${count === 1 ? 'session' : 'sessions'}`

/** How a project's own state is said on its heading and to a screen reader. */
const PROJECT_STATE_WORDS: Readonly<Record<'needs' | 'working' | 'done', string>> = { needs: 'needs you', working: 'working', done: 'done' }

/**
 * A project and all its sessions, self-contained: its heading (badge, name, machine tag, how many sessions, and its own
 * state, the most urgent of its rows) folds its rows, `+` opens what can start in it, and a right-click its menu. A project
 * with nothing going on is drawn grey (`.is-idle`) until the pointer or the keyboard is on it. One with no session has
 * nothing to fold: its heading opens the `+` menu itself, with "No sessions" at its right.
 */
function Project({ group, offline, open, onToggle, menus, children }: { group: ProjectGroup; offline: boolean; open: boolean; onToggle: () => void; menus: HeadMenus; children: ReactNode }) {
  const { onPlus } = menus
  const empty = group.rows.length === 0
  const quiet = group.mark === null || group.mark === 'idle'
  const state = group.mark === null || group.mark === 'idle' ? null : group.mark
  const name = (
    <>
      <ProjectBadge name={group.name} loose={group.loose} />
      <span className="mx-sb-head-name">{group.name}</span>
    </>
  )
  return (
    // The guide down the left of its sessions is the project's colour, as its badge is; No project's is the quiet grey.
    <div className={`mx-sb-group${quiet ? ' is-idle' : ''}`} style={{ '--project': group.loose ? 'var(--muted)' : projectColor(group.name) } as CSSProperties}>
      {/* A row holding the folding button and the buttons beside it: a button cannot hold a button. */}
      <div className={`mx-sb-head${quiet ? ' is-idle' : ''}${empty ? ' is-empty' : ''}${offline ? ' is-offline' : ''}`} data-project={group.key} onContextMenu={menus.onContextMenu} onKeyDown={menus.onKeyDown}>
        {empty ? (
          <button type="button" className="mx-sb-head-main" {...(onPlus === null ? { disabled: true } : { 'aria-haspopup': 'menu' as const, onClick: onPlus })} title={`Start a session or a worktree in ${group.name}`}>
            {name}
            <span className="sr-only">, no sessions</span>
          </button>
        ) : (
          <button type="button" className="mx-sb-head-main" aria-expanded={open} title={group.project.folder} onClick={onToggle}>
            {name}
            <span className="sr-only">{`, ${sessionsWord(group.rows.length)}${state === null ? '' : `, ${PROJECT_STATE_WORDS[state]}`}`}</span>
          </button>
        )}
        {menus.tag}
        <span className="mx-spacer" />
        {/* The sessions under an open project show their own state; folded, the project carries the most urgent one. */}
        {state !== null && !open && <span className="mx-sb-head-state" aria-hidden="true" title={PROJECT_STATE_WORDS[state]}><StatusIcon status={state} size={SUMMARY_MARK_PX} /></span>}
        {!empty && <span className={`mx-sb-caret is-quiet${open ? ' is-open' : ''}`} aria-hidden="true"><Icon name="caret" /></span>}
        {/* With no session the heading itself opens this menu from the keyboard, so the + is only the pointer's second way in. */}
        {onPlus !== null && (
          <IconButton className="mx-sb-add" label={`New terminal or worktree in ${group.name}`} {...(empty ? { tabIndex: -1, 'aria-hidden': true } : { 'aria-haspopup': 'menu' as const })} onClick={onPlus}>
            <Icon name="plus" />
          </IconButton>
        )}
      </div>
      {!empty && (
        <Collapse open={open}>
          <div className="mx-sb-rows" role="list" aria-label={group.name}>{children}</div>
        </Collapse>
      )}
    </div>
  )
}
