import { movePanes } from './components/paneTransition'
import { type Dispatch, type RefObject, type SetStateAction, useCallback, useRef } from 'react'
import type { QueryClient } from '@tanstack/react-query'
import { type RemoteMachine, remoteStartRefusal, remoteTargetOf } from './model/machines'
import { toast } from '@/lib/toast'
import { everywhereModel } from '@/features/agents/agentChoice'
import { addWorktree, defaultSessionFolder, handoffBrief, startAgentSession as launchAgentSession, loadConversations, renameConversationOnDaemon, sendTerminalInput, sendWhenAgentReady, startShellSession, switchBranch } from '@/api/daemon'
import { LOCAL_MACHINE, startSessionOnMachine } from '@/api/machines'
import { startGitHubSignIn } from '@/api/githubAccounts'
import { useSessionsEnded } from './useSessionsEnded'
import type { DesktopSettingsSection } from '@/features/settings/components/DesktopSettings'
import type { SettingsPreferences } from '@/features/settings/preferences'
import { newWorktreeSession } from '@/features/worktrees/api'
import { terminalSendOperation } from '@/features/agents/sendOperation'
import { copyBlock } from '@/features/markdown/saveBlock'
import { connectAgentOnce } from './model/agentHooks'
import { nameFromMessage } from './model/newSession'
import type { ChatAgent } from './model/chatView'
import { rememberShellStart } from './model/shellStarts'
import type { NewChatRequest, NewChatStartOptions } from './model/startRequest'
import { rememberBypassSession } from '@/features/agents/bypassSessions'
import { bypasses } from '@/features/settings/preferences'
import { launchFlags, startsBypassed, withBypass } from './model/newChatHost'
import { type Layout, openArrangement } from './model/layout'
import type { SessionView } from './model/session'
import { bypassFor, resolveStartFolder } from './model/startFolder'
import { resumeWords } from './model/moveToWorktree'
import { hasAbility } from './model/agentAbilities'
import { makeId } from './makeId'
import { agentLabel } from '@/features/workspace/model/session'
import { REMOTE_HOME } from './model/openedProjects'

/** How a start runs beside others: `alone` (refused while anything starts, and holds off the rest), `alongside` (a new chat
 * page start that opens its pane), `background` (one that opens nothing and rejects with the reason it failed). */
type StartMode = 'alone' | 'alongside' | 'background'
const ANOTHER_START_RUNNING = 'Another start is running. Try again in a moment.'
const NOT_LISTED = 'The Maiker service did not list the new session'

/** How long a new session on another machine is waited for, and how often its list is looked at. */
const REMOTE_START_WAIT_MS = 8000
const REMOTE_START_POLL_MS = 250

/** How long a session started as an agent is taken to be it while the daemon has not said so; a command that never starts one stops claiming it. */
const EXPECTED_AGENT_MS = 30_000
/** The words each agent's command line takes to sign its account in. */
const SIGN_IN_WORDS: Readonly<Record<'claude' | 'codex', readonly string[]>> = { claude: ['auth', 'login'], codex: ['login'] }

function omitKey<T>(record: Record<string, T>, key: string): Record<string, T> {
  return Object.fromEntries(Object.entries(record).filter(([name]) => name !== key))
}

/** Every way the window starts a session: a shell, an agent in a terminal, a chat, a worktree, on this computer or another machine. */
/**
 * Hands a terminal session's first message to its daemon, which types it in once the agent takes input, so it is delivered
 * even if this window closes first. One the daemon does not take is said, with the words to copy.
 */
function handFirstMessage(id: string, agent: string, text: string): void {
  // The send may refuse before it asks (a session that is not a terminal), which must not stop the start.
  void Promise.resolve().then(() => sendWhenAgentReady(id, text, terminalSendOperation())).catch((error: unknown) => {
    toast.failed(`${agent} started, but did not get the first message`, error, { action: { label: 'Copy message', onClick: () => { copyBlock(text, 'Could not copy the message') } } })
  })
}

export function useSessionStarts({ queryClient, sessions, setWorktreeFrom, setLayout, flash, focusedSession, online, starting, setStarting, setStartedFrom, sessionMap, preferences, setExpectedAgents, setSettingsSection, home, machinesRef }: {
  queryClient: QueryClient
  sessions: SessionView[]
  setWorktreeFrom: Dispatch<SetStateAction<SessionView | null>>
  setLayout: Dispatch<SetStateAction<Layout>>
  flash: (text: string) => void
  focusedSession: SessionView | undefined
  online: boolean
  starting: boolean
  setStarting: Dispatch<SetStateAction<boolean>>
  setStartedFrom: Dispatch<SetStateAction<ReadonlySet<string> | null>>
  sessionMap: Map<string, SessionView>
  preferences: SettingsPreferences
  setExpectedAgents: Dispatch<SetStateAction<Record<string, ChatAgent>>>
  setSettingsSection: Dispatch<SetStateAction<DesktopSettingsSection | null>>
  home: string
  machinesRef: RefObject<ReadonlyMap<number, RemoteMachine>>
}) {
  // The session the daemon made since `known` was the whole list, if one appeared.
  const newSessionSince = useCallback(async (known: ReadonlySet<string>): Promise<string | null> => {
    await queryClient.invalidateQueries({ queryKey: ['conversations'] })
    const fresh = await queryClient.query({ queryKey: ['conversations'], queryFn: loadConversations, staleTime: 0 })
    const created = fresh.filter((item) => item.kind === 'terminal' && !known.has(item.id)).sort((a, b) => (a.nativePane ?? 0) - (b.nativePane ?? 0)).at(-1)
    return created?.id ?? null
  }, [queryClient])

  // A start knows its session only as the one new in the daemon's list, so launches take turns: each waits for the one
  // before it, and never takes a session an earlier start already claimed.
  const launches = useRef<Promise<unknown>>(Promise.resolve())
  const claimed = useRef(new Set<string>())
  const startShell = useCallback((folder: string, launch?: (folder: string) => Promise<void>): Promise<string | null> => {
    const turn = launches.current.then(async () => {
      const known = new Set([...sessions.map((session) => session.id), ...claimed.current])
      await (launch ?? startShellSession)(folder)
      const id = await newSessionSince(known)
      if (id) claimed.current.add(id)
      return id
    })
    // The next launch waits for this one to end, failed or not; this one's failure is its own caller's to report.
    launches.current = turn.then(() => undefined, () => undefined)
    return turn
  }, [sessions, newSessionSince])

  const createWorktree = useCallback(async (from: SessionView, branch: string, base: string | null) => {
    const known = new Set(sessions.map((session) => session.id))
    await newWorktreeSession(from.pane, branch, base, from.machine)
    const id = await newSessionSince(known)
    setWorktreeFrom(null)
    if (id) movePanes(() => { setLayout((current) => openArrangement(current, id, makeId)) })
    flash(`Worktree ${branch} ready`)
  }, [sessions, newSessionSince, setWorktreeFrom, setLayout, flash])

  // The starts in flight. Starts from the New session draft (`alongside`, `background`) may run together; any other start runs
  // alone, as it always has: refused while something is starting, and nothing else starts until it ends. Only a start
  // that opens a pane (`opening`) keeps the sessions it did not know about off the sidebar until its pane is there.
  const inFlight = useRef({ count: 0, alone: false, opening: 0 })
  const beginStart = useCallback((mode: StartMode): boolean => {
    const now = inFlight.current
    if (now.alone || (now.count > 0 && mode === 'alone')) return false
    const opens = mode !== 'background'
    inFlight.current = { count: now.count + 1, alone: mode === 'alone', opening: now.opening + (opens ? 1 : 0) }
    setStarting(true)
    if (opens) setStartedFrom((current) => current ?? new Set(sessionMap.keys()))
    return true
  }, [setStarting, setStartedFrom, sessionMap])
  const endStart = useCallback((mode: StartMode) => {
    const now = inFlight.current
    inFlight.current = { count: now.count - 1, alone: false, opening: now.opening - (mode === 'background' ? 0 : 1) }
    if (inFlight.current.count === 0) setStarting(false)
    if (inFlight.current.opening === 0) setStartedFrom(null)
  }, [setStarting, setStartedFrom])

  // Resolves once the session is placed (true) or the start did not happen or failed (false, said in a toast). A start from
  // the New session page (`alongside` or `background`) rejects instead, with the reason, for the page to say and to keep the message.
  const runStart = useCallback((folder: () => Promise<string>, place: (sessionId: string) => void, launch?: (folder: string) => Promise<void>, mode: StartMode = 'alone'): Promise<boolean> => {
    const rejects = mode !== 'alone'
    if (!online) return rejects ? Promise.reject(new Error('The Maiker service is not reachable')) : Promise.resolve(false)
    if (!beginStart(mode)) return rejects ? Promise.reject(new Error(ANOTHER_START_RUNNING)) : Promise.resolve(false)
    return folder()
      .then((path) => startShell(path, launch))
      .then((id) => {
        if (!id) {
          if (rejects) throw new Error(NOT_LISTED)
          return false
        }
        // A start with no launch command is a plain shell, whoever asked (New terminal, a split, a restart): an agent typed into
        // it later stays in its terminal instead of turning the pane into the chat.
        if (launch === undefined) rememberShellStart(id)
        place(id)
        return true
      })
      .catch((error: unknown) => {
        if (rejects) throw error
        toast.failed('Could not start a shell', error)
        return false
      })
      .finally(() => { endStart(mode) })
  }, [online, beginStart, endStart, startShell])

  // A new session is the default agent, running in a terminal the daemon owns. The agent is the new session's first
  // command, so it starts as soon as the shell does. Its status hooks are connected first: an agent already running
  // never loads them.
  const bypassOff = preferences.bypassOff
  // The words an agent is started with, its Bypass Permissions switch taken into account. A warm agent is taken only for
  // exactly these, so both ask through here.
  // `bypass` is the choice made for one session in the New session draft; without it Settings says.
  const startWords = useCallback((agent: ChatAgent, flags: string, bypass?: boolean) => withBypass(agent, flags.split(' ').filter((word) => word !== ''), bypass ?? bypasses({ bypassOff }, agent)), [bypassOff])
  const launchAgent = useCallback((agent: ChatAgent, flags: string, bypass?: boolean) => async (folder: string): Promise<void> => {
    await connectAgentOnce(agent).catch((error: unknown) => { console.warn(`Could not connect ${agent}'s status hooks`, error) })
    await launchAgentSession(folder, agent, startWords(agent, flags, bypass))
  }, [startWords])

  // `background` leaves the new session unopened, listed in the sidebar, and the window as it was.
  const startAgentSession = useCallback((folder: () => Promise<string>, agent: ChatAgent, firstMessage = '', flags = '', placed: { afterPlace?: (id: string, unopened: boolean) => void; alongside?: boolean; background?: boolean; /** This session's Bypass Permissions choice, over Settings. */ bypass?: boolean; /** A name typed for it, in place of the first message's words. */ name?: string } = {}): Promise<boolean> => {
    const unopened = () => placed.background === true
    return runStart(folder, (id) => {
      if (firstMessage !== '') handFirstMessage(id, agentLabel(agent), firstMessage)
      // Its words name the session.
      const named = placed.name ?? (firstMessage === '' ? '' : nameFromMessage(firstMessage))
      if (named !== '') void renameConversationOnDaemon({ id }, named).catch((error: unknown) => { console.warn('Could not name the new session', error) })
      // The daemon learns which agent runs from the agent's own hook, a moment after it starts; until then the
      // session is known to be this agent, so it never shows as a shell.
      setExpectedAgents((current) => ({ ...current, [id]: agent }))
      if (startsBypassed(agent, startWords(agent, flags, placed.bypass))) rememberBypassSession(id)
      window.setTimeout(() => { setExpectedAgents((current) => omitKey(current, id)) }, EXPECTED_AGENT_MS)
      // `afterPlace` (which closes the page) goes in the same update as the pane opens: `movePanes` commits its update at
      // once and the browser pictures the window right after it, so anything set after it would show a frame later, as a
      // flash of the page still open.
      const settle = () => { placed.afterPlace?.(id, unopened()) }
      if (unopened()) {
        setStartedFrom((current) => (current === null ? null : new Set([...current, id])))
        settle()
      } else {
        movePanes(() => {
          setLayout((current) => openArrangement(current, id, makeId))
          settle()
        })
      }
    }, launchAgent(agent, flags, placed.bypass), placed.background ? 'background' : placed.alongside ? 'alongside' : 'alone')
  }, [runStart, launchAgent, setExpectedAgents, startWords, setLayout, setStartedFrom])

  // Signing an agent's account in is the agent's own interactive command, so it runs in a terminal of its own, in
  // the home folder: a browser opens from it, or it asks for a code. The session is a terminal, never a chat.
  const signInAgent = useCallback((agent: 'claude' | 'codex') => {
    setSettingsSection(null)
    void runStart(
      async () => home || (await defaultSessionFolder()),
      (id) => { rememberShellStart(id); movePanes(() => { setLayout((current) => openArrangement(current, id, makeId)) }) },
      (folder) => launchAgentSession(folder, agent, SIGN_IN_WORDS[agent]),
    )
  }, [runStart, home, setLayout, setSettingsSection])

  // Starts a shell on another machine and opens it once the machine lists it; resolves to its id.
  const startOnMachine = useCallback(async (target: { machine: number; name: string }, folder: string, launch?: () => Promise<void>, open = true): Promise<string | null> => {
    const known = new Set((machinesRef.current.get(target.machine)?.conversations ?? []).map((item) => item.id))
    await (launch ?? (() => startSessionOnMachine(target.machine, folder)))()
    // The machine tells its new session in its next list; its layout opens when it does.
    const deadline = Date.now() + REMOTE_START_WAIT_MS
    while (Date.now() < deadline) {
      const fresh = machinesRef.current.get(target.machine)?.conversations.find((item) => item.kind === 'terminal' && !known.has(item.id))
      if (fresh) {
        if (open) movePanes(() => { setLayout((current) => openArrangement(current, fresh.id, makeId)) })
        return fresh.id
      }
      await new Promise((resolve) => { setTimeout(resolve, REMOTE_START_POLL_MS) })
    }
    toast.error(`${target.name} did not report the new session`)
    return null
  }, [machinesRef, setLayout])

  // An agent on another machine is its daemon's terminal session with the agent typed into the shell. The line is built from the closed set `launchFlags` allows (the agent, a permission mode from
  // the fixed list, a model the agent takes by name everywhere, an effort level), so no free text reaches the remote shell;
  // the first message waits until the agent takes input. A new worktree is made by that machine's daemon in its own
  // checkout, as on this computer, and the agent starts in it; switching that checkout's branch is not done from here
  // (ADR 0007), so asking for it is refused rather than left to edit the checkout.
  const startRemoteChat = useCallback(async (request: NewChatRequest, { background = false, onPlaced }: NewChatStartOptions = {}): Promise<void> => {
    if (request.branch?.worktree === false) throw new Error(`A branch is switched only on this computer. Start it in a new worktree, or in ${request.machineName}'s folder as it is.`)
    const folder = request.branch ? await addWorktree(request.folder, request.branch.name, request.machine, request.branch.base) : request.folder
    const id = await startOnMachine({ machine: request.machine, name: request.machineName }, folder, undefined, !background)
    if (id === null) throw new Error(`${request.machineName} did not report the new session`)
    if (request.message !== '') handFirstMessage(id, agentLabel(request.agent), request.message)
    setExpectedAgents((current) => ({ ...current, [id]: request.agent }))
    window.setTimeout(() => { setExpectedAgents((current) => omitKey(current, id)) }, EXPECTED_AGENT_MS)
    if (request.name !== undefined) void renameConversationOnDaemon({ id }, request.name).catch((error: unknown) => { console.warn('Could not name the new session', error) })
    const words = startWords(request.agent, launchFlags(request.agent, everywhereModel(request.agent, request.model), request.reasoning, request.mode), request.bypass)
    if (startsBypassed(request.agent, words)) rememberBypassSession(id)
    await sendTerminalInput({ id, generation: 0 }, `${[request.agent, ...words].join(' ')}\r`)
    onPlaced?.(id)
  }, [startOnMachine, setExpectedAgents, startWords])

  // A new session is the agent in a terminal the daemon owns, the same for every agent. Starts from the page run alongside each
  // other; one in the `background` is not opened and leaves the page open for the next.
  const startNewChat = useCallback(async (asked: NewChatRequest, { background = false, onPlaced }: NewChatStartOptions = {}): Promise<void> => {
    if (!online) throw new Error('The Maiker service is not reachable')
    // A start that made no Bypass choice (one with no draft) skips no prompts in the start folder.
    const request = asked.machine === LOCAL_MACHINE ? { ...asked, bypass: bypassFor(asked.bypass, asked.folder, resolveStartFolder(preferences.startFolder, home)) } : asked
    if (request.machine !== LOCAL_MACHINE) return startRemoteChat(request, { background, ...(onPlaced === undefined ? {} : { onPlaced }) })
    const resume = request.resume === null ? [] : !hasAbility(request.agent, 'resumeSaved') ? null : resumeWords(request.agent, request.resume)
    if (resume === null) throw new Error('This saved conversation cannot be resumed from here')
    // The branch is settled before the agent starts, and a failure stays on the page with its words.
    let folder = request.folder
    if (request.branch?.worktree) folder = await addWorktree(folder, request.branch.name, LOCAL_MACHINE, request.branch.base)
    else if (request.branch) await switchBranch(folder, request.branch.name, request.branch.create)
    const flags = `${resume.map((word) => ` ${word}`).join('')}${launchFlags(request.agent, request.model, request.reasoning, request.mode)}`
    // The page stays, with the message in it, until the session that replaces it is there: closing it first showed the
    // empty window (or the last session) for a moment between the two.
    await startAgentSession(() => Promise.resolve(folder), request.agent, request.message, flags, { alongside: true, background, ...(request.bypass === undefined ? {} : { bypass: request.bypass }), ...(request.name === undefined ? {} : { name: request.name }), afterPlace: (id) => { onPlaced?.(id) } })
  }, [online, startAgentSession, startRemoteChat, preferences.startFolder, home])

  // "Hand off to …": a new session of another agent in the same folder, starting with a text brief of this one's work.
  const handoffSession = useCallback(async (from: SessionView, to: ChatAgent) => {
    const refusal = remoteStartRefusal(from.machine !== LOCAL_MACHINE, from.machineName, 'A handoff')
    if (refusal) {
      toast.info(refusal)
      return
    }
    if (!online || starting) return
    try {
      const brief = await handoffBrief(from)
      await startAgentSession(() => Promise.resolve(from.cwd), to, brief)
    } catch (error: unknown) {
      toast.failed(`Could not hand off to ${agentLabel(to)}`, error)
    }
  }, [online, starting, startAgentSession])

  // A shell in another machine's home folder, opened in the window when that machine lists it.
  const startRemoteShell = useCallback((machine: number) => startOnMachine({ machine, name: 'The machine' }, REMOTE_HOME), [startOnMachine])

  // A plain shell: terminal view only, whatever the default agent is. In `folder` (a project's) when one is given;
  // otherwise the start folder, or on another machine that machine's home folder.
  const newTerminal = useCallback((machine?: number, folder?: string) => {
    setSettingsSection(null)
    const target = machine ?? remoteTargetOf(focusedSession)?.machine ?? LOCAL_MACHINE
    if (target !== LOCAL_MACHINE) {
      void startOnMachine({ machine: target, name: 'The machine' }, folder ?? REMOTE_HOME).then((id) => { if (id !== null) rememberShellStart(id) })
      return
    }
    void runStart(async () => folder ?? resolveStartFolder(preferences.startFolder, home || (await defaultSessionFolder())), (id) => { movePanes(() => { setLayout((current) => openArrangement(current, id, makeId)) }) })
  }, [setSettingsSection, focusedSession, runStart, startOnMachine, preferences.startFolder, home, setLayout])

  // Signing in to GitHub is `gh`'s own interactive command, in a terminal of its own in the machine's home folder: it
  // shows a code and opens a browser. The host holds the command; only the machine is chosen here. The session is
  // watched so that whoever shows the sign-in can ask again once it has ended.
  const { watch: watchSignIn, ended: gitHubSignInsEnded } = useSessionsEnded(sessionMap)
  const signInGitHub = useCallback((machine: number, name: string) => {
    setSettingsSection(null)
    const started = (id: string) => { rememberShellStart(id); watchSignIn(id) }
    if (machine !== LOCAL_MACHINE) {
      void startOnMachine({ machine, name }, REMOTE_HOME, () => startGitHubSignIn(machine)).then(
        (id) => { if (id !== null) started(id) },
        (error: unknown) => { toast.failed(`Could not start the sign-in on ${name}`, error) },
      )
      return
    }
    void runStart(
      async () => home || (await defaultSessionFolder()),
      (id) => { started(id); movePanes(() => { setLayout((current) => openArrangement(current, id, makeId)) }) },
      () => startGitHubSignIn(LOCAL_MACHINE),
    )
  }, [setSettingsSection, watchSignIn, startOnMachine, runStart, home, setLayout])

  return { signInAgent, signInGitHub, gitHubSignInsEnded, runStart, startRemoteShell, newTerminal, startAgentSession, handoffSession, startNewChat, createWorktree }
}
