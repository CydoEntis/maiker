import { useRef, useState } from 'react'
import { Button } from '@/components/ui/button'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { ModalBody, ModalFoot, ModalHead } from '@/components/ui/modal'
import { Segmented, SegmentedItem } from '@/components/ui/radio-group'
import { FAN_OUT_AGENTS, FAN_OUT_MAX, FAN_OUT_MIN, type FanOutAgent } from '../model/fanOut'
import { agentLabel } from '../model/session'
import { windowRoot } from './windowRoot'

type Props = {
  /** The project it starts in: its folder on this computer, and its name. */
  folder: string
  project: string
  onStart: (prompt: string, agents: FanOutAgent[]) => void
  onClose: () => void
}

const COUNTS = Array.from({ length: FAN_OUT_MAX + 1 }, (_, n) => n)

/**
 * Fan-out (MAITTY-694): one prompt to several agents, each in a new worktree of its own in this project, to compare
 * their work side by side and keep the best.
 */
export function FanOutDialog({ folder, project, onStart, onClose }: Props) {
  const box = useRef<HTMLTextAreaElement>(null)
  const [prompt, setPrompt] = useState('')
  const [counts, setCounts] = useState<Record<FanOutAgent, number>>({ claude: 2, codex: 0 })
  const agents = FAN_OUT_AGENTS.flatMap((agent) => Array.from({ length: counts[agent] }, () => agent))
  const total = agents.length
  const problem = prompt.trim() === '' ? 'Write the prompt' : total < FAN_OUT_MIN ? `Pick at least ${String(FAN_OUT_MIN)} agents` : total > FAN_OUT_MAX ? `At most ${String(FAN_OUT_MAX)} agents` : null
  const start = () => { if (problem === null) onStart(prompt.trim(), agents) }
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild container={windowRoot()} aria-describedby={undefined} onOpenAutoFocus={(event) => { event.preventDefault(); box.current?.focus() }}>
        <div aria-label="Fan out a prompt" className="mx-rename mx-modal mx-fan" onKeyDown={(event) => { if (event.key === 'Escape') event.stopPropagation() }}>
          <ModalHead title={`Fan out · ${project}`} onClose={onClose} />
          <ModalBody>
            <p className="mx-fan-lead">Each agent gets the prompt in a new worktree of its own, so their work never mixes. Compare them when they finish and keep one; the others are removed after you say so.</p>
            <textarea
              ref={box}
              className="mx-fan-prompt"
              aria-label="Prompt"
              placeholder="What should they all do?"
              value={prompt}
              onChange={(event) => { setPrompt(event.target.value) }}
              onKeyDown={(event) => { if (event.key === 'Enter' && (event.metaKey || event.ctrlKey)) { event.preventDefault(); start() } }}
            />
            {FAN_OUT_AGENTS.map((agent) => (
              <div key={agent} className="mx-fan-count">
                <span>{agentLabel(agent)}</span>
                <Segmented aria-label={`How many ${agentLabel(agent)}`} value={String(counts[agent])} onValueChange={(next) => { setCounts((current) => ({ ...current, [agent]: Number(next) })) }}>
                  {COUNTS.map((n) => <SegmentedItem key={n} value={String(n)}>{String(n)}</SegmentedItem>)}
                </Segmented>
              </div>
            ))}
            <p className="mx-fan-where">In {folder}</p>
          </ModalBody>
          <ModalFoot>
            {problem !== null && <span className="mx-fan-problem" role="status">{problem}</span>}
            <Button type="button" variant="ghost" size="lg" onClick={onClose}>Cancel</Button>
            <Button type="button" size="lg" disabled={problem !== null} onClick={start}>{`Start ${String(total)} agents`}</Button>
          </ModalFoot>
        </div>
      </DialogContent>
    </Dialog>
  )
}
