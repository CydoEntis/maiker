import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { cancelTurn, dequeueMessage, resumeChat, sendQueuedMessageNow, submitMessage } from '@/api/daemon'
import { errorMessage } from '@/lib/error-message'
import { useLatest } from '@/lib/useLatest'
import type { ChatLink } from '@/features/workspace/model/chatView'
import { steersIntoTurn } from '@/features/workspace/model/agentAbilities'
import { hasPendingApproval, type ChatFeed } from './chatFeed'
import { buildAttachmentMessage, parseAttachmentMessage } from './attachmentMessage'
import { buildQuoteMessage, MAX_QUOTES, parseQuoteMessage, sameQuote, type MessageSegment } from './quoteMessage'
import { onOutsideSend } from './outsideSends'
import { selectChatEvents } from './projection'
import { countUserMessages } from './workPhase'
import { newQuoteId, peekComposer, updateComposer, useComposerSlice, type ComposerState, type DraftAttachment } from './composerStore'

import { newId, revokePreviews, useAttachmentIntake, type AttachmentIntake } from './useAttachmentIntake'
import { wireChoice } from './agentChoice'
import { reserveOperation, STALE_OPERATION } from './sendOperation'
import { isBangLine, isSlashLine } from './slashCommands'
import { withRestoreNote } from './editFromHere'

export const PENDING_APPROVAL_NOTE = 'Answer the request above first'
export const OFFLINE_NOTE = 'The Maiker service is offline'
/** How long a message just sent stays on screen before the history shows it; past this it is dropped rather than left as a claim. */
const ECHO_MAX_MS = 20_000
/** How long a message just sent claims the agent is thinking; after this the status itself has to say it. */
const ECHO_THINKING_MS = 4_000
/** What was just sent, and how many times those words were already in the history. */
export type SentEcho = { readonly text: string; readonly baseline: number; readonly quiet: boolean; /** Which send drew it, so a timer of an earlier send of the same words leaves it alone. */ readonly id?: number }

/** A message the daemon holds until the running turn ends. `id` is its operation number. */
const NO_PENDING: ReadonlySet<number> = new Set()

export type QueuedItem = { readonly id: number; readonly text: string }

type Input = {
  link: ChatLink
  /** The chat's agent: the model and reasoning picked for it go with each message. */
  agent?: string
  feed: ChatFeed
  /** The daemon is connected, so a message can be sent. */
  online: boolean
  /** Reads the conversation again now. */
  refresh: () => void
  /** The pane itself says its agent is working, which is known before the conversation's next read says so. */
  paneWorking?: boolean
  /** Only the checks run: the reply has ended. */
  checking?: boolean
}

/** A send or a change to the queue that failed: what, and why. `sendAnyway` is there when only the person can decide to go on. */
export type ComposerError = { readonly title: string; readonly reason: string; readonly sendAnyway?: () => void }

/** The daemon holds the chat: a message before may or may not have arrived, and it never sends past that by itself. */
const UNCERTAIN = /delivery (is|remains) uncertain/i

/** A failure as it is held: with the message kept back because the one before it may have arrived. */
type Failure = { readonly title: string; readonly reason: string; readonly held?: { readonly text: string; readonly fromBox: boolean } }

const failed = (title: string, failure: unknown): Failure => ({ title, reason: errorMessage(failure, 'The service did not say why.') })
const NOT_SENT = 'Your message did not go through'
const HELD = 'The agent stopped before answering your last message'
const HELD_REASON = 'It may already have read it. Send anyway if reading it twice is fine.'

export type ChatComposer = {
  /** The conversation whose stored draft this is; the box reads the text itself with `useComposerDraft`, so typing does not redraw the chat. */
  conversationKey?: number
  /** A draft the view holds itself, for a chat that has no conversation yet; it wins over the stored one. */
  draft?: string
  setDraft: (text: string) => void
  /** The files attached to the draft, in the order they were added. */
  attachments: readonly DraftAttachment[]
  /** Adding and removing them. */
  attach: AttachmentIntake
  /** Whether files can be attached; when absent, they can. */
  attachable?: boolean
  /** What the daemon holds for the running turn, oldest first. */
  queue: readonly QueuedItem[]
  /** Messages whose agent stopped before they went, oldest first: they go only when the person sends one. */
  held: readonly QueuedItem[]
  sendHeld: (id: number) => void
  removeQueued: (id: number) => void
  /** Takes a queued message back into the message box, ahead of anything typed there, so it can be changed and sent again. */
  editQueued: (id: number) => void
  /** Puts a queued message one place nearer the front: the sends after it are queued again behind it, in the new order. */
  moveQueuedUp: (id: number) => void
  /** Removes every queued message. */
  clearQueued: () => void
  /**
   * Has the daemon send a queued message now (steered into the turn, or the turn stopped for it); a refusal leaves it
   * queued. Absent while a request waits for an answer.
   */
  sendQueuedNow?: ((id: number) => void) | undefined
  /** Send now goes into the running turn instead of stopping it, as the daemon reports for this chat. */
  sendNowSteers?: boolean | undefined
  /** The queued messages whose Send now the daemon has not answered yet, so a second click cannot send it twice. */
  sendingNow?: ReadonlySet<number> | undefined
  /** Sends the draft; while the agent works the daemon holds it and sends it when the turn ends. */
  submit: () => void
  /** Interrupts the running turn. */
  stop: () => void
  /** There is a turn to stop: one that runs, or one that waits for an answer. */
  stoppable: boolean
  running: boolean
  sending: boolean
  /** Why the composer is off, or `null` when it takes input. */
  disabledReason: string | null
  /** The box takes typing, even if it cannot send now (the daemon is offline). */
  draftable: boolean
  /** What last failed here, or `null`. Cleared by the next send. */
  error: ComposerError | null
  /** Sends this text now, as `submit` would send the draft; true when it went. */
  sendText: (text: string) => Promise<boolean>
  /** Sends a message built elsewhere through the box's own send path, leaving the box's text and files alone; true when it went or was queued. */
  sendReply: (message: string) => Promise<boolean>
  /** The message just sent, until the history shows it; null otherwise. */
  echo: SentEcho | null
}

/**
 * A message put back in the box, ahead of anything written there: its files come back as attachments, as they were
 * when it was written, not as the lines that name them.
 */
export function messageIntoDraft(text: string): (state: ComposerState) => ComposerState {
  const parsed = parseAttachmentMessage(text)
  const said = parsed?.text ?? text
  // Its quotes come back to the strip, and what was said to the box.
  const segments = parseQuoteMessage(said)
  const words = segments === null ? said : segments.flatMap((segment) => (segment.kind === 'words' ? [segment.text] : [])).join('\n\n')
  const quotes = (segments ?? []).flatMap((segment) => (segment.kind === 'quote' ? [{ who: segment.who, text: segment.text, id: newQuoteId() }] : []))
  const files = (parsed?.files ?? []).map((file) => ({ id: newId(), path: file.path, name: file.name, size: null, kind: file.kind, preview: null }))
  return (state) => ({
    ...state,
    draft: state.draft.trim() === '' ? words : words === '' ? state.draft : `${words}\n\n${state.draft}`,
    attachments: [...files, ...state.attachments],
    quotes: [...quotes, ...state.quotes.filter((held) => !quotes.some((back) => sameQuote(back, held)))].slice(0, MAX_QUOTES),
  })
}

/**
 * The composer's behaviour. A message goes to the daemon through the conversation's own send, with
 * an operation number the daemon uses to tell a retry from a new message. While a turn runs the
 * daemon holds the message and delivers it when the turn ends, in order and once each, whether or
 * not this window stays open; what it holds comes back with every read (`feed.queued`) and is shown
 * until it is sent. While an approval waits, nothing is sent.
 */
export function useChatComposer({ link, agent, feed, online, refresh, paneWorking = false, checking = false }: Input): ChatComposer {
  const attachments = useComposerSlice(link.conversation, (state) => state.attachments)
  const [sending, setSending] = useState(false)
  const [error, setError] = useState<Failure | null>(null)
  const [sendingNow, setSendingNow] = useState<ReadonlySet<number>>(NO_PENDING)
  const [echo, setEcho] = useState<SentEcho | null>(null)
  // A send that failed is tried again with the same operation number, so the daemon can tell it is the same message.
  const retry = useRef<{ text: string; operation: number; generation: number } | null>(null)
  // A chat being checked is listed as working, but no turn runs: nothing to stop and nothing to queue behind.
  const running = (feed.status === 'Working' && !checking) || paneWorking
  const awaitingAnswer = hasPendingApproval(feed)
  // A turn that waits for an answer is still a turn to stop.
  const stoppable = running || (feed.status === 'Blocked' && awaitingAnswer)
  const disabledReason = !online ? OFFLINE_NOTE : awaitingAnswer ? PENDING_APPROVAL_NOTE : null
  const conversation = link.conversation
  const attach = useAttachmentIntake({ conversation, blocked: disabledReason, machine: link.machine ?? null })
  const [queue, heldMessages] = useMemo<readonly [readonly QueuedItem[], readonly QueuedItem[]]>(() => {
    const items = (held: boolean) => feed.queued.filter((message) => message.held === held).map((message) => ({ id: message.operation, text: message.text }))
    return [items(false), items(true)]
  }, [feed.queued])

  const setDraft = useCallback((text: string) => {
    updateComposer(conversation, (state) => (state.draft === text ? state : { ...state, draft: text }))
  }, [conversation])

  // A comment sent from the diff is drawn in the chat at once, like a message typed here.
  const eventsNow = useLatest(() => selectChatEvents(feed.projection))
  // Each drawn message has its own number: the same words sent twice in a row keep their full time each.
  const echoes = useRef(0)
  const showEcho = useCallback((text: string, baseline: number, quiet: boolean) => {
    echoes.current += 1
    const id = echoes.current
    setEcho({ text, baseline, quiet, id })
    // The "thinking" line it brings is only a stand-in until the agent's own status says so: it stops after a few seconds, the message stays.
    if (!quiet) window.setTimeout(() => { setEcho((current) => (current?.id === id ? { ...current, quiet: true } : current)) }, ECHO_THINKING_MS)
    window.setTimeout(() => { setEcho((current) => (current?.id === id ? null : current)) }, ECHO_MAX_MS)
    return id
  }, [])
  useEffect(() => onOutsideSend(link.conversation, (text) => {
    showEcho(text, countUserMessages(eventsNow(), text), false)
    refresh()
  }), [link.conversation, eventsNow, refresh, showEcho])

  const send = useCallback(async (text: string, { anyway = false, fromBox = false }: { anyway?: boolean; fromBox?: boolean } = {}): Promise<boolean> => {
    setSending(true)
    setError(null)
    // Sent anyway it is a new message: the number of the one in doubt stays that one's.
    const earlier = !anyway && retry.current?.text === text ? retry.current : null
    // Drawn at once, as the agent's own history only has it once the turn has begun. A message that
    // is queued behind a running turn shows in the queue instead, so it is not drawn twice.
    const drawn = running ? null : showEcho(text, countUserMessages(selectChatEvents(feed.projection), text), true)
    try {
      const picked = agent === undefined ? null : wireChoice(conversation, agent)
      const held = { id: String(conversation), generation: link.generation }
      // A stopped chat starts again on its own session first, and answers once its past is read back.
      const target = link.stopped === true ? { ...held, generation: (await resumeChat(held)).generation } : held
      // A retry keeps its number only within one generation: the service keys its receipts by generation, and a chat
      // that was started again has none of the old one's, so the old number would be refused as stale.
      const operation = earlier !== null && earlier.generation === target.generation ? earlier.operation : reserveOperation(conversation, feed)
      retry.current = { text, operation, generation: target.generation }
      const choice = anyway ? { ...picked, sendAnyway: true } : picked
      await (choice === null ? submitMessage(target, operation, text) : submitMessage(target, operation, text, choice))
      retry.current = null
      refresh()
      return true
    } catch (failure) {
      const message = errorMessage(failure, '')
      const why = failed(NOT_SENT, failure)
      const uncertain = UNCERTAIN.test(message)
      setError(uncertain ? { title: HELD, reason: HELD_REASON, held: { text, fromBox } }
        : fromBox ? { ...why, reason: `${why.reason.replace(/\.$/, '')}. Your message is still in the box.` } : why)
      if (drawn !== null) setEcho((current) => (current?.id === drawn ? null : current))
      // A number the daemon has passed (another window sent in between) is not tried again; read, then pick a new one.
      if (STALE_OPERATION.test(message)) {
        retry.current = null
        refresh()
      }
      return false
    } finally {
      setSending(false)
    }
  }, [conversation, link.generation, link.stopped, agent, feed, refresh, running, showEcho])

  /** Sends a finished message by the one path every send takes; `settle` hears whether it went. */
  const dispatch = useCallback((text: string, files: readonly DraftAttachment[], note: string | null, settle: (delivered: boolean) => void, how: { anyway?: boolean; fromBox?: boolean } = {}) => {
    void send(withRestoreNote(note, buildAttachmentMessage(text, files)), how).then(settle)
  }, [send])

  const submitBox = useCallback((anyway: boolean) => {
    const { draft, attachments, quotes, note: boxNote } = peekComposer(conversation)
    const words = draft.trim()
    // A message may be only attachments; the block naming them is then the whole text. Quotes alone are not a message.
    if ((words === '' && attachments.length === 0) || disabledReason !== null || sending) return
    const files = attachments
    // Quotes make it a message to the agent, never one of its commands.
    const text = quotes.length === 0 ? words : buildQuoteMessage([...quotes.map((quote): MessageSegment => ({ kind: 'quote', who: quote.who, text: quote.text })), { kind: 'words', text: words }])
    const command = quotes.length === 0 && (isSlashLine(words) || isBangLine(words))
    // The agent's own command is not a message to it, so the note waits for the next one that is.
    const note = command ? null : boxNote
    updateComposer(conversation, (state) => ({ ...state, draft: '', attachments: [], quotes: [] }))
    if (note === null && boxNote !== null) updateComposer(conversation, (state) => ({ ...state, note: boxNote }))
    dispatch(text, files, note, (delivered) => {
      if (delivered) {
        revokePreviews(files)
        return
      }
      // A message that did not go is given back, ahead of anything typed or attached meanwhile.
      updateComposer(conversation, (state) => ({
        ...state,
        draft: state.draft.trim() === '' ? words : words === '' ? state.draft : `${words}\n\n${state.draft}`,
        attachments: [...files, ...state.attachments],
        quotes: [...quotes, ...state.quotes.filter((held) => !quotes.some((back) => sameQuote(back, held)))].slice(0, MAX_QUOTES),
        note: note ?? state.note,
      }))
    }, { anyway, fromBox: true })
  }, [disabledReason, sending, conversation, dispatch])
  const submit = useCallback(() => { submitBox(false) }, [submitBox])
  // The box goes as it is when this is pressed, so a change made meanwhile goes too.
  const held = error?.held
  const sendAnyway = useCallback(() => {
    if (held === undefined) return
    if (held.fromBox) submitBox(true)
    else void send(held.text, { anyway: true })
  }, [held, submitBox, send])
  const sendText = useCallback((text: string) => send(text), [send])

  /**
   * Sends a message built elsewhere (a quick reply to several questions) by the same path as the box: queued behind a
   * running turn, retried the same way. The box's own text and files are left as they are.
   */
  const sendReply = useCallback((message: string): Promise<boolean> => {
    if (disabledReason !== null || sending || message.trim() === '') return Promise.resolve(false)
    return new Promise((resolve) => { dispatch(message.trim(), [], null, resolve) })
  }, [disabledReason, sending, dispatch])

  const sendQueuedNow = useCallback((operation: number) => {
    if (disabledReason !== null || sending) return
    // The daemon holds it: it answers only once the message was taken, and refuses with a reason (the turn ended, an
    // approval waits) otherwise, so the message is still in its queue then and the next read shows it.
    if (sendingNow.has(operation)) return
    const settled = () => { setSendingNow((current) => new Set([...current].filter((pending) => pending !== operation))) }
    setSendingNow((current) => new Set([...current, operation]))
    sendQueuedMessageNow({ id: String(conversation), generation: link.generation }, operation)
      .then(() => {
        setError(null)
        settled()
        refresh()
      })
      .catch((failure: unknown) => {
        setError(failed('Could not send the queued message now', failure))
        settled()
        refresh()
      })
  }, [disabledReason, sending, sendingNow, conversation, link.generation, refresh])

  const removeQueued = useCallback((operation: number) => {
    dequeueMessage({ id: String(conversation), generation: link.generation }, operation)
      .then(refresh)
      .catch((failure: unknown) => {
        setError(failed('Could not remove the queued message', failure))
        // Most often it was sent a moment ago: show what the daemon has now.
        refresh()
      })
  }, [conversation, link.generation, refresh])

  const editQueued = useCallback((operation: number) => {
    const message = [...queue, ...heldMessages].find((item) => item.id === operation)
    if (message === undefined) return
    const intoDraft = messageIntoDraft(message.text)
    // The words go back in the box only once the daemon has let go of them, or a message sent a moment ago would be sent twice.
    dequeueMessage({ id: String(conversation), generation: link.generation }, operation)
      .then(() => {
        updateComposer(conversation, intoDraft)
        refresh()
      })
      .catch((failure: unknown) => {
        setError(failed('Could not take the queued message back', failure))
        refresh()
      })
  }, [queue, heldMessages, conversation, link.generation, refresh])

  /** Sends a held message as a new one, once the daemon has let go of it; one that does not go is put in the box. */
  const sendHeld = useCallback((operation: number) => {
    const message = heldMessages.find((item) => item.id === operation)
    if (message === undefined || disabledReason !== null || sending) return
    void (async () => {
      try {
        await dequeueMessage({ id: String(conversation), generation: link.generation }, operation)
      } catch (failure) {
        setError(failed(NOT_SENT, failure))
        refresh()
        return
      }
      if (!(await send(message.text, { fromBox: true }))) updateComposer(conversation, messageIntoDraft(message.text))
      refresh()
    })()
  }, [heldMessages, disabledReason, sending, conversation, link.generation, send, refresh])

  /**
   * The daemon's queue only takes a message at its end, so a message moves up by taking it and everything after the
   * one above it out and queueing them again in the new order. A message the daemon will not let go of (it was just
   * sent) stops the move, and what was already taken out goes back as it was. One that cannot be queued again goes
   * back in the box, so no words are lost.
   */
  const moveQueuedUp = useCallback((operation: number) => {
    const at = queue.findIndex((item) => item.id === operation)
    const above = queue[at - 1]
    const moved = queue[at]
    if (at < 1 || above === undefined || moved === undefined || disabledReason !== null || sending) return
    const tail = queue.slice(at - 1)
    const target = { id: String(conversation), generation: link.generation }
    void (async () => {
      const removed: QueuedItem[] = []
      let refused: unknown = null
      // From the back, so the places of the ones still to be taken out do not move.
      for (const item of [...tail].reverse()) {
        try {
          await dequeueMessage(target, item.id)
          removed.unshift(item)
        } catch (failure) {
          refused = failure
          break
        }
      }
      const again = refused === null ? [moved, above, ...queue.slice(at + 1)] : removed
      for (const item of again) {
        if (!(await send(item.text))) updateComposer(conversation, messageIntoDraft(item.text))
      }
      if (refused !== null) setError(failed('Could not move the queued message', refused))
      refresh()
    })()
  }, [queue, disabledReason, sending, conversation, link.generation, send, refresh])

  const clearQueued = useCallback(() => {
    for (const { id } of queue) removeQueued(id)
  }, [queue, removeQueued])

  const stop = useCallback(() => {
    if (!stoppable || feed.cancelling) return
    cancelTurn({ id: String(conversation), generation: link.generation })
      .then(refresh)
      .catch((failure: unknown) => { setError(failed('Could not interrupt the turn', failure)) })
  }, [stoppable, feed.cancelling, conversation, link.generation, refresh])

  return { conversationKey: link.conversation, setDraft, attachments, attach, queue, held: heldMessages, sendHeld, removeQueued, editQueued, moveQueuedUp, clearQueued, sendQueuedNow: disabledReason === null ? sendQueuedNow : undefined, sendNowSteers: steersIntoTurn(link.steers), sendingNow, submit, stop, running, stoppable, sending, disabledReason,
    // Offline, the message cannot go but the person can still write it: a reconnect a few seconds later should not
    // cost them what they were typing, nor the box its focus.
    draftable: disabledReason === null || disabledReason === OFFLINE_NOTE,
    error: error === null ? null : { title: error.title, reason: error.reason, ...(held === undefined ? {} : { sendAnyway }) }, sendText, sendReply, echo }
}
