import { useEffect, useState, type ReactNode } from 'react'
import '@/features/chat/chat.css'
import { Composer, type DockOpen } from '@/features/chat/components/Composer'
import { HelpersDock } from '@/features/chat/components/HelpersDock'
import { subagentEvent } from '@/features/chat/eventFixtures'
import { dockHelpers } from '@/features/chat/helpersDock'
import type { ChatComposer } from '@/features/chat/useChatComposer'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { DesktopSettings, type DesktopSettingsSection } from '@/features/settings/components/DesktopSettings'
import type { SettingsPreferences } from '@/features/settings/preferences'
import { CommandPalette } from '@/features/workspace/components/CommandPalette'
import { NewChatPage } from '@/features/workspace/components/NewChatPage'
import { OpenProjectPalette, type PaletteStart } from '@/features/open-project/OpenProjectPalette'
import type { PaletteMachine } from '@/features/open-project/openPalette'
import { RecentSessionsDialog } from '@/features/workspace/components/RecentSessionsDialog'
import { ResumeSavedDialog } from '@/features/workspace/components/ResumeSavedDialog'
import { AcpAgentsDialog } from '@/features/workspace/components/AcpAgentsDialog'
import { WorkspacePanelDialog } from '@/features/workspace/components/WorkspacePanelDialog'
import type { OpenOutcome, SavedRead, StandingRead, WorkspaceFor, WorkspaceRow, WorktreeRow, WorktreesRead } from '@/features/workspace/model/workspacePanel'
import { MenuPopup } from '@/features/workspace/components/MenuPopup'
import { projectContextMenu, type ProjectActions, type ProjectTarget } from '@/features/workspace/components/projectMenu'
import { toast } from '@/lib/toast'
import type { WorktreeStanding, WorktreesRemoved } from '@/features/worktrees/api'
import { toastOpened } from '@/features/workspace/useRecentSessions'
import { Toaster } from '@/components/ui/toaster'
import { confirmAsk } from '@/features/confirm/confirm'
import { ConfirmDialog } from '@/features/confirm/ConfirmDialog'
import type { PaletteItem } from '@/features/workspace/model/palette'
import { withLook } from '@/features/workspace/theme/look'
import { findTheme, themeStyle } from '@/features/workspace/theme/themes'
import { ErrorsGallery } from './ErrorsGallery'
import { SAMPLE_HEADS, SAMPLE_HOSTS, sampleAdd, sampleProgress, sampleSessions } from './machinesSample'
import { Onboarding } from '@/features/welcome/Onboarding'
import { galleryParams } from './galleryParams'

/*
 * The dialogs with mock data, for checking them against the design: `#dialogs?show=new&theme=Maiker%20Night`.
 * `show` is new, new-long, new-more, new-fail (a start that fails with a long reason), new-loose (New session with no project in front: the start folder, No project), open (the Open a project palette: open, open-browse, open-remote, open-offline, open-loading, open-empty, open-url, open-pick), palette, recent, resume or workspace (a project's Workspace panel: workspace, workspace-ticked, workspace-opening, workspace-opened, workspace-close, workspace-loading, workspace-empty, workspace-older, workspace-failed, workspace-checking, workspace-worktrees-failed, workspace-busy (a worktree a session runs in), workspace-unopenable (saved rows Open would skip, each saying why), workspace-remove (Remove's question), workspace-removed (a worktree the daemon kept, with its reason)); err-… are the error surfaces (ErrorsGallery). The page shows nothing but the dialog.
 * `switch` is a project's right-click menu with Switch to… open on the other opened projects, and `switch-failed` the
 * toast a switch ends with when its project's sessions could not be saved.
 */

const MACHINES = [{ machine: 0, label: 'this computer', local: true }, { machine: 1, label: 'devbox', local: false }]
const PROJECTS = [
  { folder: '/home/dev/acme-store', name: 'acme-store', color: 'var(--m-working)' },
  { folder: '/home/dev/AeVoxPlatformWebApplication', name: 'AeVoxPlatformWebApplication', color: 'var(--m-ok)' },
]
const LONG_PROJECTS = [PROJECTS[1] ?? { folder: '', name: '', color: '' }, ...PROJECTS.slice(0, 1)]
const MS_PER_SECOND = 1000
const NOW_SECONDS = Math.floor(Date.now() / MS_PER_SECOND)
const HOUR = 3600
const FIVE_MINUTES = 300
const DAY = 86_400
const COLUMN_WIDTH = 760
const IN_THREE_HOURS = HOUR + HOUR + HOUR
const IN_THREE_DAYS = DAY + DAY + DAY
const NOTHING = (): Promise<void> => Promise.resolve()
const NEVER = <T,>(): Promise<T> => new Promise<T>(() => undefined)
const LISTING = { path: '/home/dev', exists: true, truncated: false, can_create: true, entries: [{ name: 'acme-store', git: 'main', has_children: true }, { name: 'AeVoxPlatformWebApplication', git: 'feat/api-key-rotation-for-the-billing-service', has_children: true }, { name: 'notes', git: null, has_children: false }] }
const ITEMS: PaletteItem[] = [
  { id: 'a1', label: 'New session', kind: 'Action', shortcut: 'Ctrl N', run: () => undefined },
  { id: 'a2', label: 'Open settings', kind: 'Action', shortcut: 'Ctrl ,', run: () => undefined },
  { id: 's1', label: 'Upgrade to React 19', detail: 'acme-store', kind: 'Session', status: 'needs', badge: 'needs you', run: () => undefined },
  { id: 's2', label: 'Move auth from JWT to sessions', detail: 'acme-store', kind: 'Session', status: 'working', run: () => undefined },
  { id: 'p1', label: 'billing-api', kind: 'Project', run: () => undefined },
]

const HELPERS = dockHelpers([
  subagentEvent('d1', { title: 'review the diff', agentType: 'Explore', status: 'running', prompt: 'Review the diff.' }),
  subagentEvent('d2', { title: 'Check the limits', report: 'The limit is checked in two places, both before the write.' }),
  subagentEvent('d4', { title: 'Update the OpenAPI spec', status: 'failed', prompt: 'Add the refunds route to the spec.', report: 'The spec file has a syntax error on line 214.' }),
], [])
const LONG_TEXT = 'I read through the refunds work so far, and before you go further I want to change the plan a bit.\n\n1. Partial refunds: allow more than one refund per charge, but the total can never go over the original amount.\n2. Idempotency: accept an Idempotency-Key header and store it for 24 hours.\n\nDo not touch the payments routes, and keep every change behind the existing feature flag.'
const QUEUE = [{ id: 1, text: 'Once the build is green, bump the version to 3.0.0 and write the changelog entry.' }, { id: 2, text: 'Then add the refunds route to the OpenAPI spec.' }, { id: 3, text: 'And run the full test suite before you stop.' }]
const SAME = (): void => undefined
const fakeComposer = (draft: string, queue: typeof QUEUE): ChatComposer => ({
  draft, setDraft: SAME, attachments: [], attach: { pick: SAME, addPaths: SAME, addImage: SAME, remove: SAME }, queue, held: [], sendHeld: SAME, removeQueued: SAME, editQueued: SAME, moveQueuedUp: SAME, clearQueued: SAME,
  submit: SAME, stop: SAME, running: false, stoppable: false, sending: false, disabledReason: null, draftable: true, error: null, sendText: () => Promise.resolve(true), sendReply: () => Promise.resolve(true), echo: null,
})
const FACTS = { mode: 'default', modeDanger: false, model: 'claude-sonnet-5-5', usage: { context: 18, limits: [{ name: '5h', used: 82, resetsAt: NOW_SECONDS + IN_THREE_HOURS }, { name: 'week', used: 41, resetsAt: NOW_SECONDS + IN_THREE_DAYS }] } }

/** The dock above the message box and the box itself, in the chat column's width, as the chat draws them. */
function DockBox({ what }: { what: string }) {
  const [open, setOpen] = useState<DockOpen>(what === 'dock-helpers' ? 'helpers' : what === 'dock-queue' ? 'queue' : null)
  const [width] = useState(() => Number(new URLSearchParams(window.location.hash.slice(window.location.hash.indexOf('?') + 1)).get('w') ?? COLUMN_WIDTH))
  const long = what === 'box-long'
  const queue = what === 'box' || what === 'box-focus' || long ? [] : what === 'dock-one' ? QUEUE.slice(0, 1) : QUEUE
  const helpers = what.startsWith('dock') && what !== 'dock-one' && what !== 'dock-stack' ? <HelpersDock helpers={HELPERS} open={open === 'helpers'} onOpenChange={(next) => { setOpen(next ? 'helpers' : null) }} /> : null
  return (
    <div className="mx-chat" style={{ position: 'absolute', left: 0, right: 0, bottom: 0, display: 'flex', justifyContent: 'center', padding: 16, background: 'var(--main)' }}>
      <div style={{ width }}>
        <Composer agent="claude" composer={fakeComposer(long ? LONG_TEXT : '', queue)} facts={FACTS} helpers={helpers} dock={{ open, set: setOpen }} />
      </div>
    </div>
  )
}

const PREFS = { exportFolder: '', spinner: 'braille', restoreLayout: true, statusBar: true, reduceMotion: false, compactSidebar: false, notifyNeedsYou: true, notifyFinished: true, notificationSound: false, terminalFontSize: 13, terminalFontFamily: '', terminalFontWeight: 400, terminalFontWeightBold: 700, startFolder: '', themeMode: 'dark', darkTheme: 'Maiker Dark', lightTheme: 'Maiker Light', cursorStyle: 'block', scrollback: 10000, scrollSpeed: 1, terminalLineHeight: 1.2, sidebarWidth: 264, sidebarSide: 'left', terminalDock: 'bottom', terminalScreenReader: false, autoDownloadUpdates: true, restartWhenIdle: false, restartServiceWhenIdle: false, openUpdateWindow: true, monthlyBudget: null, openSessionsIn: 'terminal', defaultAgent: 'claude', hideSuccessfulTools: false, colourFileNames: true, bypassOff: [], updateMachines: true, cursorBlink: false, chatWidth: 'auto', chatTextSize: 100, keyOverrides: {} } as unknown as SettingsPreferences
const CLIENT = new QueryClient()
const SETTINGS_MACHINES = { known: true, list: SAMPLE_HEADS, sessionsOn: sampleSessions, onRetry: SAME, onRemove: () => Promise.resolve(true), onGrant: SAME, onUpdate: () => Promise.resolve(), onAskUpdate: SAME, onCheckActivity: () => Promise.resolve({ sessions: 3, busy: 1, current: false }), onCopyCommand: SAME, onOpenLogin: SAME, onRename: SAME, add: { loadHosts: () => Promise.resolve(SAMPLE_HOSTS), onAdd: sampleAdd, onCancel: SAME, onProgress: sampleProgress, open: SAME } }

function Settings({ section }: { section: DesktopSettingsSection }) {
  const [prefs, setPrefs] = useState(PREFS)
  return (
    <QueryClientProvider client={CLIENT}>
      <DesktopSettings section={section} onSection={SAME} preferences={prefs} onChange={setPrefs} systemReducedMotion={false} systemDark onPreviewTheme={SAME} onShowWelcome={SAME} onChooseFolder={() => Promise.resolve(null)} platform="linux" daemon={{ online: true, sessionCount: 3 }}
        machines={SETTINGS_MACHINES} appVersion="0.80.0" usage={{ budget: null, onBudget: SAME, sessionForTerm: () => null, onOpenSession: SAME }} onClose={SAME} />
    </QueryClientProvider>
  )
}

/** How long a scripted page waits for a field to open. */
const FIELD_OPEN_MS = 150

/** Sets the value of a React-controlled input the way typing does. */
function typeInto(input: HTMLInputElement, text: string) {
  Object.getOwnPropertyDescriptor(HTMLInputElement.prototype, 'value')?.set?.call(input, text)
  input.dispatchEvent(new Event('input', { bubbles: true }))
}

const PALETTE_MACHINES: readonly PaletteMachine[] = [
  { machine: 0, name: null, label: 'This computer', address: null, ready: true, why: null, start: '/home/dev' },
  { machine: 1, name: 'devbox', label: 'devbox', address: 'cydo@10.0.4.7', ready: true, why: null, start: '~' },
  { machine: 2, name: 'build-01', label: 'build-01', address: 'ci@build-01', ready: false, why: 'build-01 did not answer on port 22.', start: '~' },
]
const PALETTE_STARTS: Readonly<Record<string, PaletteStart>> = {
  'open-browse': { kind: 'folder', machine: 0 }, 'open-remote': { kind: 'folder', machine: 1 }, 'open-offline': { kind: 'folder', machine: 2 },
  'open-loading': { kind: 'folder', machine: 1 }, 'open-empty': { kind: 'folder', machine: 0 }, 'open-url': { kind: 'url' }, 'open-pick': { kind: 'folder', machine: 1 },
}
const CLOSED = [{ agent: 'claude', session: 'a', cwd: '/home/dev/old-portfolio', branch: 'main', title: null, at: 0, folder_present: true, worktree: null, repo: null }]

/** The Open a project palette on mock machines: `open` is its first level, `open-…` one of its other states. */
function PaletteShown({ what }: { what: string }) {
  const listing = what === 'open-empty' ? { ...LISTING, entries: [] } : LISTING
  const services = {
    list: what === 'open-loading' ? () => NEVER<typeof LISTING>() : () => Promise.resolve(listing),
    create: () => Promise.resolve({ kind: 'created' as const, path: '/home/dev/new' }),
    closed: () => Promise.resolve(CLOSED),
    chooseSystemFolder: () => Promise.resolve(null),
  }
  return <OpenProjectPalette mode={what === 'open-pick' ? 'pick' : 'open'} start={PALETTE_STARTS[what] ?? { kind: 'sources' }} machines={PALETTE_MACHINES} localOs="linux" home="/home/dev" opened={[{ machineName: null, folder: '/home/dev/acme-store' }]} onTake={() => NEVER()} onClose={SAME} services={services} />
}

/** For the palette's New machine states: types an address and presses Enter, or clicks a host of the SSH config, once the palette is up, as a person would. */
function ScriptedAdd({ what, children }: { what: string; children: ReactNode }) {
  useEffect(() => {
    const click = (name: string) => { Array.from(document.querySelectorAll<HTMLElement>('[role="option"]')).find((option) => option.textContent.startsWith(name))?.click() }
    const type = (text: string) => {
      const field = document.querySelector<HTMLInputElement>('input[role="combobox"]')
      if (field === null) return
      typeInto(field, text)
      // Enter is read against what the field held when it was last drawn, so it waits for the text to land.
      window.setTimeout(() => { field.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true })) }, FIELD_OPEN_MS)
    }
    const timer = window.setTimeout(() => {
      if (what === 'add-error') type('dev@10.0.4')
      if (what === 'add-done') type('ubuntu@40.160.103.45')
      if (what === 'add-no-answer') type('cydo@10.9.9.9')
      if (what === 'add-busy') click('homelab')
      if (what === 'add-key') click('server-15')
      if (what === 'add-host-key') click('pi')
    }, STATE_READ_MS)
    return () => { window.clearTimeout(timer) }
  }, [what])
  return children
}

/** How long the mark draws before the window is up, with room to spare. */
const WINDOW_UP_MS = 1900
const STYLE_SCREEN = 2

/** The first run at a stage (0 is the mark drawing, 1 the setup screen, 2 the style screen): continues as a person would. */
function OnboardingShown({ step }: { step: number }) {
  const [root] = useState(() => document.querySelector<HTMLElement>('.mx-app'))
  useEffect(() => {
    if (step < STYLE_SCREEN) return undefined
    const timer = window.setTimeout(() => {
      Array.from(document.querySelectorAll<HTMLElement>('button')).find((node) => node.textContent.includes('Continue'))?.click()
    }, WINDOW_UP_MS)
    return () => { window.clearTimeout(timer) }
  }, [step])
  return <Onboarding home="C:\Users\cstin" startFolder="" onChooseFolder={() => Promise.resolve(null)} theme="Maiker Dark" onPreviewTheme={SAME} reducedMotion={false} portalContainer={root} onFinish={SAME} onSkip={SAME} />
}

const FAILED_START = 'The agent could not be started in that worktree: the branch name is already taken by another worktree on this computer, so nothing was created and your checkout was left as it was.'
const STATE_READ_MS = 500

/** For the New session states: the permission menu open (new-more), or a message typed and a start that fails, once the page has read its folder. */
function ScriptedNew({ what, children }: { what: string; children: ReactNode }) {
  useEffect(() => {
    if (what !== 'new-more' && what !== 'new-fail') return undefined
    const timer = window.setTimeout(() => {
      if (what === 'new-more') {
        document.querySelector<HTMLElement>('.mx-newchat .mx-mode-button')?.click()
        return
      }
      const box = document.querySelector<HTMLTextAreaElement>('.mx-newchat .mx-box-text')
      if (box === null) return
      Object.getOwnPropertyDescriptor(HTMLTextAreaElement.prototype, 'value')?.set?.call(box, 'Fix the failing test')
      box.dispatchEvent(new Event('input', { bubbles: true }))
      window.setTimeout(() => { document.querySelector<HTMLButtonElement>('.mx-newchat .mx-send')?.click() }, FIELD_OPEN_MS)
    }, STATE_READ_MS)
    return () => { window.clearTimeout(timer) }
  }, [what])
  return children
}

/** A session from the project's saved set, closed `ago` seconds before now. */
function closedRow(title: string, branch: string, ago: number, skip: string | null = null, agent = 'claude'): WorkspaceRow {
  const saved = { agent, session: branch, cwd: '/home/dev/acme-store', branch, title, at: NOW_SECONDS - ago, folder_present: true, worktree: null, repo: null }
  return { key: `saved:${agent}:${branch}`, name: title, agent, branch, at: saved.at, state: 'closed', saved, skip }
}

/** A project's sessions as its Workspace panel lists them: two running in the window, then two from its saved set. */
const WORKSPACE_ROWS: WorkspaceRow[] = [
  { key: 'session:t3', name: 'Upgrade to React 19', agent: 'claude', branch: 'feat/react-19', at: NOW_SECONDS - FIVE_MINUTES, state: 'running', sessionId: 't3', conversation: null },
  { key: 'session:t5', name: 'Move auth from JWT to sessions', agent: 'codex', branch: 'main', at: NOW_SECONDS - HOUR, state: 'running', sessionId: 't5', conversation: null },
  closedRow('Fix the flaky checkout test', 'fix-checkout-test', IN_THREE_HOURS),
  closedRow('Write the billing webhook docs', 'docs/billing-webhooks', IN_THREE_DAYS),
]
/**
 * workspace-unopenable's rows: the usual ones, then two Open would skip, each saying why in place of its age, with its
 * tick off: one whose folder is gone and cannot be made again, and a chat over ACP seen from the Terminal view.
 */
const UNOPENABLE_ROWS: WorkspaceRow[] = [
  ...WORKSPACE_ROWS,
  closedRow('Sketch the pricing page', 'pricing-sketch', IN_THREE_DAYS, 'folder removed; cannot be made again'),
  closedRow('Ask about the cache', 'cache-question', IN_THREE_DAYS, 'its agent runs only in the Chat view', 'opencode'),
]
/** The rows workspace-ticked ticks once the panel is up: one running, one closed and one worktree (by its folder). */
const WORKSPACE_TICKED = ['Upgrade to React 19', 'Fix the flaky checkout test', '/home/dev/acme-store-wt/fix-checkout-test']

/** A linked worktree of the gallery's project at `/home/dev/acme-store-wt/<branch>`, its standing as given. */
function linkedWorktree(branch: string, standing: StandingRead, running = false): WorktreeRow {
  const path = `/home/dev/acme-store-wt/${branch}`
  return { key: `worktree:${path}`, path, name: branch, main: false, standing, running }
}

const CLEAN: WorktreeStanding = { dirty: 0, branch: null, merged: true, last_commit: '2 weeks ago', inactive_days: null, missing: false }

/**
 * The project's worktrees as its Workspace panel lists them: the main checkout, then one with work only on it, one merged
 * and quiet for 16 days, and one whose folder was deleted by hand. `checking` leaves every standing unread; `busy` has a
 * session running in the first.
 */
function workspaceWorktrees(checking: boolean, busy: boolean): WorktreeRow[] {
  const read = (standing: Partial<WorktreeStanding>): StandingRead => (checking ? { kind: 'checking' } : { kind: 'read', standing: { ...CLEAN, ...standing } })
  return [
    { key: 'worktree:/home/dev/acme-store', path: '/home/dev/acme-store', name: 'main', main: true },
    linkedWorktree('feat/react-19', read({ dirty: 3, merged: false, last_commit: '5 minutes ago' }), busy),
    linkedWorktree('fix-checkout-test', read({ inactive_days: 16, last_commit: '3 weeks ago' })),
    linkedWorktree('docs/billing-webhooks', read({ missing: true, merged: false })),
  ]
}

/** What workspace-opened says after an Open: one with a skipped session and a Gemini one started anew, and one where a start failed. */
const OPENED_SKIPPED: OpenOutcome = { opened: 2, failed: 0, lastError: null, skipped: [{ name: 'Write the billing webhook docs', why: 'folder removed; cannot be made again' }], fresh: [{ name: 'Sketch the onboarding copy', why: 'Gemini cannot continue a conversation from here' }] }
const OPENED_FAILED: OpenOutcome = { opened: 1, failed: 1, lastError: new Error('Claude did not start: the conversation file is missing.'), skipped: [], fresh: [] }
/** The worktrees workspace-remove and workspace-removed tick before pressing Remove, by their folders. */
const REMOVE_TICKED = ['/home/dev/acme-store-wt/feat/react-19', '/home/dev/acme-store-wt/fix-checkout-test']

/** What the gallery's daemon answers a removal: it keeps each one, saying why, so workspace-removed shows the reason. */
function keepEach(items: readonly { path: string; force: boolean }[]): Promise<WorktreesRemoved> {
  return Promise.resolve({ removed: [], kept: items.map((item) => ({ path: item.path, why: 'something is running in it' })) })
}

/** The foot's Remove button: the list's, or once its question is up, the question's. */
const pressRemove = () => {
  const buttons = document.querySelectorAll<HTMLButtonElement>('.mx-workspace .mx-modal-foot button')
  Array.from(buttons).find((button) => button.textContent.startsWith('Remove'))?.click()
}

/** What workspace-close asks: Close on the panel's running rows, named as Close project names them. */
const WORKSPACE_CLOSE_ASK = confirmAsk('close-session', { names: WORKSPACE_ROWS.filter((row) => row.state !== 'closed').map((row) => row.name) })

/**
 * The Workspace panel in each state: the saved set listed, loading, unread or from an older service, a session of each
 * kind and a worktree ticked (Open 1 and Close 1 on), an Open under way, the toasts an Open ends with, and Close's question.
 */
function WorkspaceShown({ what }: { what: string }) {
  useEffect(() => {
    if (what !== 'workspace-ticked' && what !== 'workspace-opening') return undefined
    const timer = window.setTimeout(() => {
      for (const name of WORKSPACE_TICKED) document.querySelector<HTMLInputElement>(`.mx-workspace label[title="${name}"] input`)?.click()
    }, STATE_READ_MS)
    return () => { window.clearTimeout(timer) }
  }, [what])
  useEffect(() => {
    if (what !== 'workspace-remove' && what !== 'workspace-removed') return undefined
    // Tick, ask, and for workspace-removed answer yes, a step per timer so each view is drawn before the next click.
    const steps = [
      () => { for (const path of REMOVE_TICKED) document.querySelector<HTMLInputElement>(`.mx-workspace label[title="${path}"] input`)?.click() },
      pressRemove,
      ...(what === 'workspace-removed' ? [pressRemove] : []),
    ]
    const timers = steps.map((step, index) => window.setTimeout(step, STATE_READ_MS * (index + 1)))
    return () => { for (const timer of timers) window.clearTimeout(timer) }
  }, [what])
  useEffect(() => {
    if (what !== 'workspace-opened') return
    toastOpened(OPENED_FAILED, 'acme-store')
    toastOpened(OPENED_SKIPPED, 'acme-store')
  }, [what])
  const saved: SavedRead = what === 'workspace-loading' ? { kind: 'loading' } : what === 'workspace-older' ? { kind: 'older' } : what === 'workspace-failed' ? { kind: 'failed' } : { kind: 'listed', list: [] }
  const rows = what === 'workspace-empty' ? [] : what === 'workspace-unopenable' ? UNOPENABLE_ROWS : saved.kind === 'listed' ? WORKSPACE_ROWS : WORKSPACE_ROWS.filter((row) => row.state !== 'closed')
  return (
    <>
      <WorkspacePanelDialog name="acme-store" rows={rows} saved={saved} worktrees={workspaceWorktreesRead(what)} now={NOW_SECONDS} opening={what === 'workspace-opening'} onOpen={SAME} onClose={SAME} onRemove={keepEach} onRetry={SAME} onRetryWorktrees={SAME} onCancel={SAME} />
      {what === 'workspace-opened' && <Toaster />}
      {what === 'workspace-close' && <ConfirmDialog {...WORKSPACE_CLOSE_ASK} offersDontAskAgain onConfirm={SAME} onCancel={SAME} />}
    </>
  )
}

/** The opened projects of switch: the one its menu is opened on, then the ones Switch to… offers. */
const SWITCH_TARGETS: WorkspaceFor[] = [...PROJECTS, { folder: '/home/dev/billing-api', name: 'billing-api' }].map(({ folder, name }) => ({ project: { machineName: null, folder }, name }))
const SWITCH_FROM: ProjectTarget = { machine: 0, machineLabel: 'This computer', remote: false, project: { machineName: null, folder: '/home/dev/acme-store' }, name: 'acme-store', sessions: [], canStart: true, online: true, installed: ['claude', 'codex'] }
const SWITCH_ACTIONS: ProjectActions = { onNewSession: SAME, onNewWorktree: SAME, onOpenWorktree: SAME, onCopyPath: SAME, onShowFiles: SAME, onWorkspace: SAME, switchTargets: SWITCH_TARGETS, onSwitch: SAME, onClose: SAME }
/** Where switch opens the menu, as a right-click near the sidebar's top would. */
const SWITCH_MENU_AT = { x: 48, y: 64 }
const SWITCH_SAVE_FAILED = new Error('The Maiker service could not write the saved sessions: No space left on device (os error 28)')

/** A project's right-click menu with Switch to… opened from the keyboard, or the toast a switch whose save failed ends with. */
function SwitchShown({ what }: { what: string }) {
  useEffect(() => {
    if (what === 'switch-failed') {
      toast.failed('acme-store stays open: its sessions could not be saved', SWITCH_SAVE_FAILED)
      return undefined
    }
    const timer = window.setTimeout(() => {
      const trigger = Array.from(document.querySelectorAll<HTMLElement>('.mx-ctx-item')).find((row) => row.textContent.startsWith('Switch to'))
      trigger?.focus()
      trigger?.dispatchEvent(new KeyboardEvent('keydown', { key: 'ArrowRight', bubbles: true }))
    }, STATE_READ_MS)
    return () => { window.clearTimeout(timer) }
  }, [what])
  if (what === 'switch-failed') return <Toaster />
  return <MenuPopup title="acme-store" at={SWITCH_MENU_AT} items={projectContextMenu(SWITCH_ACTIONS, SWITCH_FROM, () => '')} portalContainer={null} onClose={SAME} />
}

/** The Worktrees section of each Workspace state: being listed while the saved set loads, unread, outside git when empty. */
function workspaceWorktreesRead(what: string): WorktreesRead {
  if (what === 'workspace-empty') return { kind: 'not-a-repo' }
  if (what === 'workspace-loading') return { kind: 'loading' }
  if (what === 'workspace-worktrees-failed') return { kind: 'failed' }
  return { kind: 'listed', rows: workspaceWorktrees(what === 'workspace-checking', what === 'workspace-busy') }
}

function Show({ what }: { what: string }): ReactNode {
  if (what.startsWith('err-')) return <ErrorsGallery what={what} />
  const long = what === 'new-long'
  if (what === 'new' || what.startsWith('new-')) {
    const start = what === 'new-fail' ? () => Promise.reject(new Error(FAILED_START)) : NOTHING
    const seed = what === 'new-loose' ? { folder: '/home/you', message: '' } : null
    return <ScriptedNew what={what}><div style={{ position: 'relative', height: '100vh' }}><NewChatPage machines={MACHINES} machine={0} projects={long ? LONG_PROJECTS : PROJECTS} defaultAgent="claude" pickFolder={() => NEVER()} onStart={start} onOtherMachine={() => undefined} onCancel={() => undefined} looseFolder="/home/you" seed={seed} /></div></ScriptedNew>
  }
  if (what === 'open' || what.startsWith('open-')) return <PaletteShown what={what} />
  if (what === 'add' || what.startsWith('add-')) {
    return <ScriptedAdd what={what}><OpenProjectPalette mode="open" start={{ kind: 'machine' }} machines={PALETTE_MACHINES} localOs="linux" home="/home/dev" opened={[]} onTake={() => NEVER()} onClose={SAME} adding={SETTINGS_MACHINES} /></ScriptedAdd>
  }
  if (what.startsWith('onboarding')) return <OnboardingShown step={Number(what.split('-')[1] ?? 0)} />
  if (what.startsWith('dock') || what.startsWith('box')) return <DockBox what={what} />
  if (what.startsWith('settings')) return <Settings section={(what.split('-')[1] ?? 'appearance') as DesktopSettingsSection} />
  if (what === 'palette') return <CommandPalette items={ITEMS} outputItem={() => null} onClose={() => undefined} />
  if (what === 'agents') return <AcpAgentsDialog onPick={() => undefined} onCancel={() => undefined} />
  if (what === 'recent') return <RecentSessionsDialog home="/home/dev" onPick={() => undefined} onStart={() => Promise.resolve()} onReopened={() => undefined} onCancel={() => undefined} />
  if (what === 'workspace' || what.startsWith('workspace-')) return <WorkspaceShown what={what} />
  if (what === 'switch' || what === 'switch-failed') return <SwitchShown what={what} />
  if (what === 'resume') return <ResumeSavedDialog projects={PROJECTS} defaultAgent="claude" locked={false} onPick={() => undefined} onCancel={() => undefined} />
  return null
}

/** One dialog over an empty window, in the theme the hash asks for. */
export function DialogsGallery() {
  const { theme: themeName } = galleryParams(window.location.hash)
  const what = new URLSearchParams(window.location.hash.slice(window.location.hash.indexOf('?') + 1)).get('show') ?? 'new'
  const theme = withLook(findTheme(themeName))
  const style = themeStyle(theme)
  // The dialogs mount once the themed root exists, since they read it for their portal.
  const [root, setRoot] = useState<HTMLDivElement | null>(null)
  useEffect(() => {
    const root = document.documentElement
    for (const [name, value] of Object.entries(style)) if (name.startsWith('--')) root.style.setProperty(name, value)
    root.style.colorScheme = theme.light ? 'light' : 'dark'
  }, [style, theme.light])
  return (
    <div ref={setRoot} className="mx-app" data-theme-kind={theme.light ? 'light' : 'dark'} style={{ ...style, position: 'fixed', inset: 0, background: 'var(--bg)', color: 'var(--fg)', fontFamily: 'var(--ui)' }}>
      {root !== null && <Show what={what} />}
    </div>
  )
}
