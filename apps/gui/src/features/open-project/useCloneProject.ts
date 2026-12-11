import { useCallback, useEffect, useRef, useState } from 'react'
import { cloneRepository, type CancelClone, type ClonePhase, type CloneProgress } from '@/api/cloneRepository'
import { errorMessage } from '@/lib/error-message'
import { explainCloneFailure, type CloneProblem } from '@/features/workspace/model/repoAddress'

/**
 * Where the palette's one clone stands: none, running, or not made. A clone that ends well is handed on at once.
 * While it runs, `stopping` is how a cancel stands: not asked, asked, or refused with the machine's words.
 */
export type CloneState =
  | { kind: 'idle' }
  | { kind: 'cloning'; label: string; machine: number; target: string; progress: CloneProgress | null; stopping: CloneStopping }
  | { kind: 'problem'; machine: number; problem: CloneProblem }

export type CloneStopping = { kind: 'no' } | { kind: 'asked' } | { kind: 'refused'; why: string }

const IDLE: CloneState = { kind: 'idle' }
const NOT_STOPPING: CloneStopping = { kind: 'no' }

/** What git is doing, in the words a person would use. */
export const PHASE_WORDS: Readonly<Record<ClonePhase, string>> = {
  counting: 'Counting objects',
  compressing: 'Compressing',
  receiving: 'Receiving',
  resolving: 'Resolving deltas',
  'checking-out': 'Writing files',
}

export type CloneRequest = { machine: number; label: string; address: string; parent: string; target: string }

/**
 * The palette's clone: `clone` has a machine's daemon clone into `parent` there and follows its progress, then gives
 * the new folder to `onCloned`; `cancel` stops a running one, and a cancelled clone goes back to none; `reset` forgets
 * a refusal. A clone left behind (the palette gone) is not reported on, though the daemon still finishes it.
 */
export function useCloneProject(onCloned: (machine: number, folder: string) => void): { state: CloneState; clone: (request: CloneRequest) => void; cancel: () => void; reset: () => void } {
  const [state, setState] = useState<CloneState>(IDLE)
  const turn = useRef(0)
  // How to stop the running clone, once its machine has it.
  const stopper = useRef<CancelClone | null>(null)
  const stopping = useRef<CloneStopping>(NOT_STOPPING)
  const done = useRef(onCloned)
  useEffect(() => { done.current = onCloned }, [onCloned])
  useEffect(() => () => { turn.current += 1 }, [])

  const clone = useCallback(({ machine, label, address, parent, target }: CloneRequest) => {
    turn.current += 1
    const mine = turn.current
    stopper.current = null
    stopping.current = NOT_STOPPING
    let last: CloneProgress | null = null
    const show = () => { if (turn.current === mine) setState({ kind: 'cloning', label, machine, target, progress: last, stopping: stopping.current }) }
    show()
    const progress = (step: CloneProgress) => { last = step; show() }
    const started = (cancel: CancelClone) => {
      if (turn.current !== mine) return
      stopper.current = () => {
        stopping.current = { kind: 'asked' }
        show()
        return cancel().catch((error: unknown) => {
          stopping.current = { kind: 'refused', why: errorMessage(error, 'The clone could not be cancelled') }
          show()
        })
      }
    }
    cloneRepository(machine, address, parent, progress, started).then(
      (folder) => {
        if (turn.current !== mine) return
        setState(IDLE)
        done.current(machine, folder)
      },
      (error: unknown) => {
        if (turn.current !== mine) return
        // A clone the person stopped goes back to none: its refusal says only what they asked for.
        if (stopping.current.kind === 'asked') setState(IDLE)
        else setState({ kind: 'problem', machine, problem: explainCloneFailure(errorMessage(error, 'The repository could not be cloned')) })
      },
    )
  }, [])
  const cancel = useCallback(() => {
    if (stopping.current.kind === 'asked') return
    void stopper.current?.()
  }, [])
  const reset = useCallback(() => {
    turn.current += 1
    setState(IDLE)
  }, [])
  return { state, clone, cancel, reset }
}
