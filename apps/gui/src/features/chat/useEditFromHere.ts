import { useCallback, useEffect, useMemo, useState } from 'react'
import { toast } from '@/lib/toast'
import { errorMessage } from '@/lib/error-message'
import { useLatest } from '@/lib/useLatest'
import { repoSnapshots, restoreCount, restoreSnapshot } from '@/features/inspect/api'
import { snapshotBefore } from '@/features/inspect/turnRange'
import type { ChatEvent } from './chatEvents'
import { peekComposer, updateComposer } from './composerStore'
import type { ForkPoint } from '@/api/daemon'
import { confirmBody, forkPointOf, restoreNote, saidFrom, stripRestoreNote, turnSpanOf, type ForkPlace, type MessageActions, type MessageOffer, type RewindPlace } from './editFromHere'
import { messageIntoDraft } from './useChatComposer'

/** A restore waiting for the person's yes: the message to put back, the snapshot, and the confirm's words. */
export type RestoreAsk = { readonly text: string; readonly at: ForkPoint; readonly commit: string; readonly body: string; readonly confirmLabel: string }

type Input = {
  /** Null where the chat offers no Edit from here at all. */
  place: RewindPlace | null
  conversation: number
  events: readonly ChatEvent[]
  agent: string
  /** Where the agent's conversation can be copied up to a message; null where it cannot. */
  fork: ForkPlace | null
  /** Why nothing can be restored right now (the agent works, the daemon is away), or null. */
  busy: string | null
}

const refused = (why: string) => { toast.error(`Can't edit from here: ${why}`) }

/**
 * Edit from here on a message the person sent: the checkout goes back to the snapshot taken before that message's turn,
 * once the person confirmed how many files change, and the message goes back in the box with a note for the agent.
 */
export function useEditFromHere({ place, fork, conversation, events, agent, busy }: Input) {
  const [ask, setAsk] = useState<RestoreAsk | null>(null)
  const eventsNow = useLatest(() => events)
  const term = place !== null && 'term' in place ? place.term : null

  const rewinds = fork?.rewind != null
  const pick = useCallback<MessageOffer['pick']>((message) => {
    if (term === null) return
    const turn = turnSpanOf(eventsNow(), message.turnId)
    if (turn === null) {
      refused("this message's turn has no times from the Maiker service to find its snapshot by")
      return
    }
    const prepare = async () => {
      const before = snapshotBefore(await repoSnapshots(term), turn)
      if (before === undefined) {
        refused('no snapshot from before this message is kept')
        return
      }
      // Counted now, against the files as they are: the confirm never offers a restore it cannot size.
      const count = await restoreCount(term, before.commit)
      const hasDraft = peekComposer(conversation).draft.trim() !== ''
      const at = forkPointOf(eventsNow(), message)
      setAsk({ text: message.text, at, commit: before.commit, body: confirmBody(count, agent, hasDraft, rewinds ? saidFrom(eventsNow(), message.id) : null), confirmLabel: count === 0 ? 'Edit from here' : `Restore ${count === 1 ? '1 file' : `${String(count)} files`}` })
    }
    prepare().catch((failure: unknown) => { refused(errorMessage(failure, "couldn't count the files a restore would change")) })
  }, [term, eventsNow, conversation, agent, rewinds])

  const disabled = place === null ? null : 'refusal' in place ? place.refusal : busy
  const disabledNow = useLatest(() => disabled)
  const confirm = useCallback(() => {
    if (ask === null) return
    setAsk(null)
    const why = disabledNow()
    if (why !== null) {
      refused(why)
      return
    }
    if (term === null) return
    const noted = () => {
      updateComposer(conversation, (state) => ({ ...messageIntoDraft(stripRestoreNote(ask.text))(state), note: restoreNote(ask.text) }))
    }
    restoreSnapshot(term, ask.commit).then(
      async (changed) => {
        const files = changed === 0 ? 'The files already matched' : `Restored ${changed === 1 ? '1 file' : `${String(changed)} files`}`
        const rewind = fork?.rewind ?? null
        if (rewind === null) {
          noted()
          toast.success(`${files}; the message is back in the box`)
          return
        }
        try {
          await rewind(conversation, ask.at)
          toast.success(`${files}; the conversation is back to before that message`)
        } catch (failure) {
          // The files are back already, so the message still returns with the note that says so.
          noted()
          toast.failed(`${files}, but the conversation was not rewound`, failure)
        }
      },
      (failure: unknown) => { toast.failed('Could not restore the files', failure) },
    )
  }, [ask, term, disabledNow, conversation, fork])
  const cancel = useCallback(() => { setAsk(null) }, [])

  // Leaving the chat drops the note: it belongs to the message the person was about to send here.
  useEffect(() => () => { updateComposer(conversation, (state) => (state.note === null ? state : { ...state, note: null })) }, [conversation])

  const offered = place !== null
  const forkTo = fork?.fork ?? null
  const [forking, setForking] = useState(false)
  const pickFork = useCallback<MessageOffer['pick']>((message) => {
    if (forkTo === null) return
    setForking(true)
    forkTo(conversation, forkPointOf(eventsNow(), message))
      .catch((failure: unknown) => { toast.failed('Could not fork the chat', failure) })
      .finally(() => { setForking(false) })
  }, [forkTo, conversation, eventsNow])
  const actions = useMemo<MessageActions | null>(() => (!offered && forkTo === null ? null : {
    edit: offered ? { disabled, pick } : null,
    fork: forkTo === null ? null : { disabled: forking ? 'A fork is being made' : null, pick: pickFork },
  }), [offered, disabled, pick, forkTo, forking, pickFork])
  return { actions, ask, confirm, cancel }
}
