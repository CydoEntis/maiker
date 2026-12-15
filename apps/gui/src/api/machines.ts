import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { z } from 'zod'

/**
 * Machines, as the window knows them (ADR 0007): a name, and a number the host gave it for this
 * run. The number is what the host's commands take; the name is what the window shows and what a
 * saved layout keeps, because the number changes whenever the machine list does. This computer is
 * machine 0 and has no name in a session's id.
 */
export const LOCAL_MACHINE = 0

const idsByName = new Map<string, number>()

/** Remember which number the host gave a machine this run. Names are compared in any case. */
export function registerMachine(name: string, machine: number): void {
  idsByName.set(name.toLowerCase(), machine)
}

/** Forget one machine's number: its sessions can no longer be addressed. */
export function unregisterMachine(name: string): void {
  idsByName.delete(name.toLowerCase())
}

/** Forget every machine. For tests: the registry belongs to the window's lifetime. */
export function forgetMachines(): void {
  idsByName.clear()
}

/** Where a terminal session lives: its machine, and its pane's number on that machine. */
export type SessionAddress = { machine: number; machineName: string | null; term: number }

const SESSION_ID = /^(?:([A-Za-z0-9][A-Za-z0-9._-]*)\/)?t(\d+)$/

/**
 * A terminal session's id. A pane of this computer is `t12`; a pane of another machine is
 * `build/t12`, so two machines' pane 12 never meet and a saved layout survives a restart.
 */
export function terminalSessionId(term: number, machineName: string | null = null): string {
  return machineName === null ? `t${String(term)}` : `${machineName}/t${String(term)}`
}

/**
 * A chat session of another machine: `build/c12` is conversation 12 on build. This computer's chat is its bare
 * number, as it always was. The name, not the machine's number, is in it, so a saved layout survives a restart.
 */
const REMOTE_CHAT_ID = /^([A-Za-z0-9][A-Za-z0-9._-]*)\/c(\d+)$/

/** The id of the chat session that is conversation `conversation` on the machine named `machineName`. */
export function remoteChatId(conversation: number, machineName: string): string {
  return `${machineName}/c${String(conversation)}`
}

/** Where a chat session lives: its machine, and its conversation's number on that machine. */
export type ChatAddress = { machine: number; conversation: number }

/**
 * Where a chat session id points: this computer for a bare number, another machine for `build/c12`. Null for
 * anything else (a terminal session). Throws for a machine the host has not told the window about this run.
 */
export function chatAddressOf(sessionId: string): ChatAddress | null {
  if (/^\d+$/.test(sessionId)) return { machine: LOCAL_MACHINE, conversation: Number(sessionId) }
  const match = REMOTE_CHAT_ID.exec(sessionId)
  if (match?.[1] === undefined || match[2] === undefined) return null
  const machine = idsByName.get(match[1].toLowerCase())
  if (machine === undefined) throw new Error(`${match[1]} is not one of this computer's machines`)
  return { machine, conversation: Number(match[2]) }
}

/** The pane number of a terminal session id of any machine; null for anything else (a chat's number). */
export function terminalOf(sessionId: string): number | null {
  const match = SESSION_ID.exec(sessionId)
  return match?.[2] === undefined ? null : Number(match[2])
}

/** The name of the machine a session id belongs to, a terminal's or a chat's; null for this computer. */
export function machineNameOf(sessionId: string): string | null {
  return SESSION_ID.exec(sessionId)?.[1] ?? REMOTE_CHAT_ID.exec(sessionId)?.[1] ?? null
}

/**
 * Where a terminal session id points. Null for anything that is not one, and for a machine the
 * host has not told the window about (this run): its commands cannot be sent anywhere.
 */
export function parseSessionId(sessionId: string): SessionAddress | null {
  const match = SESSION_ID.exec(sessionId)
  if (match?.[2] === undefined) return null
  const term = Number(match[2])
  const name = match[1]
  if (name === undefined) return { machine: LOCAL_MACHINE, machineName: null, term }
  const machine = idsByName.get(name.toLowerCase())
  return machine === undefined ? null : { machine, machineName: name, term }
}

/**
 * The arguments that name a session's machine to the host. Nothing for this computer, so every
 * call about one of its own panes is exactly what it was before machines.
 */
export function machineArgs(address: SessionAddress): { machine?: number } {
  return address.machine === LOCAL_MACHINE ? {} : { machine: address.machine }
}

/** The address of a terminal session, or why a command for it cannot be sent. */
export function addressOf(sessionId: string): SessionAddress | null {
  const address = parseSessionId(sessionId)
  if (address !== null) return address
  // Another machine's chat is no terminal session, whatever machine it names.
  if (REMOTE_CHAT_ID.test(sessionId)) return null
  const name = machineNameOf(sessionId)
  if (name !== null) throw new Error(`${name} is not one of this computer's machines`)
  return null
}

export const MACHINE_KINDS = ['connecting', 'connected', 'reconnecting', 'needs-login', 'needs-update', 'unreachable', 'refused'] as const

/** Which failure a machine has, as the host names it (`FailureClass::kind` in crates/maitty-machines): buttons are picked by it, never by the words. */
export const FAILURE_KINDS = ['key-refused', 'needs-person', 'host-key-changed', 'host-key-unknown', 'update', 'update-here', 'install', 'install-failed', 'not-running', 'unreachable', 'refusing-connections', 'refused'] as const
export type FailureKind = (typeof FAILURE_KINDS)[number]

const MachineStateSchema = z.object({
  machine: z.number().int().nonnegative(),
  name: z.string(),
  state: z.enum(MACHINE_KINDS),
  /** The failure as one sentence that names the machine and gives the fix, worded by the host so both apps say the same; null when nothing failed. */
  why: z.string().nullable(),
  failure: z.enum(FAILURE_KINDS).nullish(),
  /** The one command `why` asks for, for a Copy button. */
  fix_command: z.string().nullish(),
  /** On needs-login: ssh's own last line, why it could not log in. */
  said: z.string().nullable().optional(),
  /** On needs-login: the line to run in a terminal to log in by hand. */
  login_command: z.string().nullable().optional(),
  /** How the machine is reached over ssh (`user@host`, a host, or an alias). */
  target: z.string().nullable().optional(),
  /** Which dial a reconnect is on. */
  attempt: z.number().nullable(),
  /** On connecting: how many keystrokes the machine could not take while it was down. */
  unsent: z.number().nullable().optional(),
  /** Since when the machine has not been connected, in ms since the epoch. */
  since: z.number().nullable().optional(),
  /** What the machine may do to this computer, from its entry in config.local.toml; off unless it says. */
  clipboard: z.boolean().optional(),
  notices: z.boolean().optional(),
  sounds: z.boolean().optional(),
})
export type MachineState = z.infer<typeof MachineStateSchema>

const MachineOverviewSchema = MachineStateSchema.extend({ snapshot: z.unknown().nullable() })
export type MachineOverview = z.infer<typeof MachineOverviewSchema>

/** Every machine but this computer: its state, and the snapshot it last gave. For a window that started late. */
export async function loadMachinesOverview(): Promise<MachineOverview[]> {
  if (!isTauri()) return []
  const overview = z.array(MachineOverviewSchema).parse(await invoke<unknown>('list_machines_overview'))
  for (const machine of overview) registerMachine(machine.name, machine.machine)
  return overview
}

/** Calls back each time a machine's connection changes state (this computer's too, as machine 0). */
export function listenMachineState(onState: (state: MachineState) => void): Promise<() => void> {
  return listen<unknown>('machine-state', (event) => {
    const state = MachineStateSchema.safeParse(event.payload)
    if (!state.success) {
      console.warn('The host sent a machine state this window cannot read', state.error.issues)
      return
    }
    registerMachine(state.data.name, state.data.machine)
    onState(state.data)
  })
}

const MachineSessionsSchema = z.object({ machine: z.number().int().positive(), snapshot: z.unknown().nullable() })

/** Calls back with another machine's whole snapshot each time it changes. */
export function listenMachineSessions(onChange: (machine: number, snapshot: unknown) => void): Promise<() => void> {
  return listen<unknown>('machine-sessions-changed', (event) => {
    const sessions = MachineSessionsSchema.safeParse(event.payload)
    if (!sessions.success) {
      console.warn('The host sent a machine snapshot this window cannot read', sessions.error.issues)
      return
    }
    onChange(sessions.data.machine, sessions.data.snapshot)
  })
}

const MachineErrorSchema = z.object({ machine: z.number().int().positive(), text: z.string() })

/** Calls back with what another machine's daemon said went wrong with a request (already cleaned, led by its name). */
export function listenMachineError(onError: (text: string) => void): Promise<() => void> {
  return listen<unknown>('machine-error', (event) => {
    const error = MachineErrorSchema.safeParse(event.payload)
    if (error.success) onError(error.data.text)
  })
}


/** Dial a machine now; a daemon that was refused is looked at again. */
export async function retryMachine(name: string): Promise<void> {
  if (isTauri()) await invoke('retry_machine', { name })
}

/** Ask a machine for its whole list; it arrives as that machine's next `machine-sessions-changed`. */
export async function askMachineList(machine: number): Promise<void> {
  if (isTauri()) await invoke('ask_machine_list', { machine })
}

const MachineActivitySchema = z.object({ sessions: z.number().int().nonnegative(), busy: z.number().int().nonnegative(), current: z.boolean().default(false) }).nullable()
/** `current`: the app there is already this version, so an update is only a restart of its daemon. */
export type MachineActivity = { sessions: number; busy: number; current: boolean }

/**
 * How many sessions are open on a machine and how many are busy, so the question before an
 * update can say what it will interrupt. Null when the machine cannot say (its app is too old).
 */
export async function machineActivity(name: string): Promise<MachineActivity | null> {
  if (!isTauri()) return null
  return MachineActivitySchema.parse(await invoke('machine_activity', { name }))
}

/**
 * Install this version on a machine and restart its daemon, now or (`whenIdle`) once nothing is
 * open there, for up to half an hour. Its saved sessions come back with their agents resumed; a
 * turn in progress is lost when it restarts now. Resolves with the result line and rejects
 * with the real reason, so the page never claims an update that did not happen.
 */
export async function updateMachine(name: string, install: boolean, whenIdle: boolean): Promise<string> {
  if (!isTauri()) throw new Error('Updating a machine needs the desktop app.')
  return z.string().parse(await invoke('update_machine', { name, install, whenIdle }))
}

/**
 * Stop the service on a machine whose old service refused to restart after an update, ending every session it runs, so
 * the next connection starts the new version there. Only after the person confirmed it. Resolves with what the far side
 * said; rejects with the real reason.
 */
export async function restartMachineService(name: string): Promise<string> {
  if (!isTauri()) throw new Error('Restarting a machine needs the desktop app.')
  return z.string().parse(await invoke('restart_machine_service', { name }))
}

const PERCENT_MAX = 100
const UpdateProgressSchema = z.object({ name: z.string(), percent: z.number().int().min(0).max(PERCENT_MAX) })
export type UpdateProgress = z.infer<typeof UpdateProgressSchema>

/** Calls back as the host says how far a machine's install or update has got: the stage it just finished, as a percent. */
export function listenMachineUpdateProgress(onProgress: (progress: UpdateProgress) => void): Promise<() => void> {
  return listen<unknown>('machine-update-progress', (event) => {
    const parsed = UpdateProgressSchema.safeParse(event.payload)
    if (!parsed.success) {
      console.warn('The host sent an update progress this window cannot read', parsed.error.issues)
      return
    }
    onProgress(parsed.data)
  })
}

/**
 * Take a machine out of the list. Its sessions keep running on it and the layout saved under its
 * name is kept. Rejects with the host's words when the entry could not be removed.
 */
export async function removeMachine(name: string): Promise<void> {
  if (isTauri()) await invoke('remove_machine', { name })
}

/** Calls back with the number of a machine that was removed from the list. */
export function listenMachineRemoved(onRemoved: (machine: number) => void): Promise<() => void> {
  return listen<unknown>('machine-removed', (event) => {
    const machine = z.number().int().positive().safeParse(event.payload)
    if (machine.success) onRemoved(machine.data)
  })
}

const HostChoiceSchema = z.object({ alias: z.string(), detail: z.string(), /** The host is already a machine's target. */ added: z.boolean().default(false) })
export type HostChoice = z.infer<typeof HostChoiceSchema>

/** The hosts of ~/.ssh/config that are not machines yet. */
export async function listSshHosts(): Promise<HostChoice[]> {
  if (!isTauri()) return []
  return z.array(HostChoiceSchema).parse(await invoke<unknown>('list_ssh_hosts'))
}

const AddedSchema = z.discriminatedUnion('outcome', [
  z.object({
    outcome: z.literal('added'),
    name: z.string(),
    version: z.string().nullable(),
    reach: z.enum(['answered', 'missing', 'older', 'newer-here', 'not-running']),
    /** How long the login and the question took, not the connect. */
    took_ms: z.number(),
    /** How long the machine took to be reached (a plain connect); null when it cannot be told (a jump host). */
    reach_ms: z.number().nullish(),
    /** File name only of the key that signed in (`id_ed25519`); null for a password or an agent key. */
    key: z.string().nullish(),
    /** Set when the app was missing and `installHelper` asked for it to be installed as part of adding. */
    helper_install: z.object({ installed: z.boolean(), said: z.string() }).nullish(),
    /** What is still wrong there, as the host's one sentence; null once the app answered. */
    message: z.string().nullish(),
  }),
  z.object({
    outcome: z.literal('login'),
    name: z.string(),
    target: z.string(),
    said: z.string(),
    /** Why ssh could not log in and what to do, as the host's one sentence. */
    message: z.string(),
    failure: z.enum(FAILURE_KINDS),
    /** The command `message` asks for, for a Copy button. */
    fix_command: z.string().nullable(),
    command: z.string().nullable(),
  }),
  /** Nothing was written: ssh could not reach the machine, or its host key changed. */
  z.object({
    outcome: z.literal('failed'),
    /** The host's one sentence for what failed and the fix. */
    message: z.string(),
    failure: z.enum(FAILURE_KINDS),
    /** The command `message` asks for, for a Copy button. */
    fix_command: z.string().nullable(),
  }),
  z.object({ outcome: z.literal('needs-name') }),
  z.object({ outcome: z.literal('cancelled') }),
])
/** What adding a machine came to. A request the host refuses before looking (a bad target, a taken name) rejects with the words to show. */
export type Added = z.infer<typeof AddedSchema>

/** What an add may also say: a private key file for ssh to sign in with (checked to exist, never read), and whether to install the helper when it is missing. */
export type AddMachineOptions = { keyFile?: string | null; installHelper?: boolean }

/**
 * Look at `target` over ssh without asking anyone anything and, when it holds up, add it and start
 * dialling it. `name` is only needed when none can be made from the target. A host key ssh has not
 * seen is recorded by ssh itself; a changed one is `failed`, and nothing is added.
 */
export async function addMachine(target: string, name?: string, port?: number, options: AddMachineOptions = {}): Promise<Added> {
  if (!isTauri()) throw new Error('Machines can only be added in the desktop app')
  return AddedSchema.parse(
    await invoke<unknown>('add_machine', {
      target,
      name: name ?? null,
      port: port ?? null,
      keyFile: options.keyFile ?? null,
      installHelper: options.installHelper ?? false,
    }),
  )
}

/** Open ssh in a session on this computer for a machine that needs a login, so its prompts can be answered. */
export async function openMachineLogin(machine: number): Promise<void> {
  if (isTauri()) await invoke('open_machine_login', { machine })
}

/** End the look that is running. */
export async function cancelAddMachine(): Promise<void> {
  if (isTauri()) await invoke('cancel_add_machine')
}

/** Start a terminal session in a folder of another machine; the host says why it could not. */
export async function startSessionOnMachine(machine: number, folder: string): Promise<void> {
  if (isTauri()) await invoke('start_session_on_machine', { machine, folder })
}

/** Calls back with what a machine that is allowed to raise notices wants shown (already cleaned, led by its name). */
export function listenMachineNotice(onNotice: (text: string) => void): Promise<() => void> {
  return listen<unknown>('machine-notice', (event) => {
    const notice = MachineErrorSchema.safeParse(event.payload)
    if (notice.success) onNotice(notice.data.text)
  })
}

const AttentionSchema = z.object({
  machine: z.number().int().positive(),
  term: z.number().int().nonnegative(),
  status: z.enum(['blocked', 'done']),
})
export type Attention = z.infer<typeof AttentionSchema>

/** Calls back each time a daemon decides a pane needs a person: it asks, or it finished. The daemon says it once per event. */
export function listenAttention(onAttention: (attention: Attention) => void): Promise<() => void> {
  return listen<unknown>('session-attention', (event) => {
    const attention = AttentionSchema.safeParse(event.payload)
    if (attention.success) onAttention(attention.data)
  })
}

/** What a machine may be allowed to do to this computer, that the window can act on. */
export type Grant = 'clipboard' | 'notices'

/** Allow or stop one of a machine's powers; written to config.local.toml. Rejects with the host's words. */
export async function setMachineGrant(name: string, grant: Grant, on: boolean): Promise<void> {
  if (isTauri()) await invoke('set_machine_grant', { name, grant, on })
}

/** Calls back with text a machine that was allowed to asks to be copied (cut to a size the host allows). */
export function listenMachineClipboard(onCopy: (machine: number, text: string) => void): Promise<() => void> {
  return listen<unknown>('machine-clipboard', (event) => {
    const copy = MachineErrorSchema.safeParse(event.payload)
    if (copy.success) onCopy(copy.data.machine, copy.data.text)
  })
}

const MovedAgentSchema = z.object({ folder: z.string(), branch: z.string(), committed: z.boolean() })
/** An agent moved to another machine: its new worktree there, its branch, and whether work had to be committed. */
export type MovedAgent = z.infer<typeof MovedAgentSchema>

/**
 * Moves the agent in this computer's pane `term` to the connected machine numbered `machine` (ADR 0026): its work is
 * committed and pushed, its conversation sent, and that machine starts its resume in a new worktree. The original is
 * left running; the error says which step failed and why.
 */
export async function moveAgentToMachine(term: number, machine: number): Promise<MovedAgent> {
  if (!isTauri()) throw new Error('Moving an agent is only available in the desktop app')
  return MovedAgentSchema.parse(await invoke<unknown>('move_agent', { term, machine }))
}
