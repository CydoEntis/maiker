import { BoneRows } from '@/components/ui/bones'
import { useQuery, useQueryClient } from '@tanstack/react-query'
import { Trash2 } from 'lucide-react'
import { useState } from 'react'
import { listSkills, readSkill, removeSkill, type Skill, type SkillAgent } from '@/api/skills'
import { Dialog, DialogContent } from '@/components/ui/dialog'
import { IconButton } from '@/components/ui/icon-button'
import { ModalBody, ModalHead } from '@/components/ui/modal'
import { ConfirmDialog } from '@/features/confirm/ConfirmDialog'
import { Markdown } from '@/features/markdown/components/Markdown'
import { errorMessage } from '@/lib/error-message'
import { toast } from '@/lib/toast'
import { projectSkillPath, withoutFrontMatter } from './skillFile'
import './skills.css'

const AGENT_NAMES: Record<SkillAgent, string> = { Claude: 'Claude', Codex: 'Codex' }
const LIST_KEY = 'skills'

const keyOf = (skill: Skill) => `${skill.agent}:${skill.scope}:${skill.id}`

type Props = {
  /** The focused session's checkout on this computer. */
  folder: string
  projectName: string
  /** Opens a file of the project, by its path from the checkout, in the app's file viewer. */
  onOpenProjectFile: (path: string) => void
}

/**
 * The skills the agents have here, in two groups: the project's, then the ones every project gets. A project's skill
 * opens in the file viewer like any of its files; one of the user's is outside the project, which the viewer cannot
 * read, so it opens in a window over the app.
 */
export function SkillsTab({ folder, projectName, onOpenProjectFile }: Props) {
  const client = useQueryClient()
  const list = useQuery({ queryKey: [LIST_KEY, folder], queryFn: () => listSkills(folder), retry: false })
  const [reading, setReading] = useState<Skill | null>(null)
  const [removing, setRemoving] = useState<Skill | null>(null)

  const remove = (skill: Skill) => {
    setRemoving(null)
    removeSkill(skill, folder)
      .catch((error: unknown) => { toast.failed(`Could not remove ${skill.name}`, error) })
      // Whether or not it worked, the list is read again so it shows what is really there.
      .finally(() => { void client.invalidateQueries({ queryKey: [LIST_KEY] }) })
  }

  if (list.isPending) return <BoneRows label="Reading the skills" />
  if (list.isError) {
    return (
      <div className="mx-skills">
        <p className="mx-inspect-note is-error" role="alert">Could not read the skills: {errorMessage(list.error, 'the service did not answer')}</p>
        <button type="button" className="mx-skills-retry" onClick={() => { void list.refetch() }}>Try again</button>
      </div>
    )
  }

  const open = (skill: Skill) => {
    if (skill.scope === 'Project') onOpenProjectFile(projectSkillPath(skill))
    else setReading(skill)
  }
  const group = (title: string, empty: string, skills: readonly Skill[]) => (
    <section aria-label={title}>
      <h3 className="mx-skills-title">{title}</h3>
      {skills.length === 0 && <p className="mx-inspect-note">{empty}</p>}
      <ul className="mx-skills-list">
        {skills.map((skill) => (
          <li key={keyOf(skill)} className="mx-skills-item">
            <button type="button" className="mx-skills-row" title={skill.detail === '' ? skill.name : skill.detail} onClick={() => { open(skill) }}>
              <span className="mx-skills-name">{skill.name}</span>
              <span className="mx-skills-agent">{AGENT_NAMES[skill.agent]}</span>
              <span className="mx-skills-detail">{skill.detail === '' ? 'No description' : skill.detail}</span>
            </button>
            <IconButton className="mx-skills-remove" label={`Remove ${skill.name}`} tip="Remove" onClick={() => { setRemoving(skill) }}><Trash2 aria-hidden="true" /></IconButton>
          </li>
        ))}
      </ul>
    </section>
  )

  return (
    <div className="mx-skills">
      {list.data.problems.map((problem) => <p key={problem} className="mx-inspect-note is-error" role="status">{problem}</p>)}
      {group(`In ${projectName}`, 'No skills in this project. They go in .claude/skills (Claude) or .agents/skills (Codex).', list.data.skills.filter((skill) => skill.scope === 'Project'))}
      {group('All projects', 'No skills of your own yet. They go in ~/.claude/skills or ~/.codex/skills.', list.data.skills.filter((skill) => skill.scope === 'User'))}
      {reading !== null && <SkillWindow skill={reading} folder={folder} onClose={() => { setReading(null) }} />}
      {removing !== null && (
        <ConfirmDialog
          title={`Remove ${removing.name}?`}
          body={`This deletes the ${removing.id} skill folder and everything in it, ${removing.scope === 'User' ? 'for every project' : `from ${projectName}`}. It cannot be undone. If the folder is a link, only the link is removed.`}
          confirmLabel="Remove skill"
          danger
          firstFocus="cancel"
          onConfirm={() => { remove(removing) }}
          onCancel={() => { setRemoving(null) }}
        />
      )}
    </div>
  )
}

/** One of the user's skills: its `SKILL.md`, read only. */
function SkillWindow({ skill, folder, onClose }: { skill: Skill; folder: string; onClose: () => void }) {
  const text = useQuery({ queryKey: [LIST_KEY, folder, 'text', keyOf(skill)], queryFn: () => readSkill(skill, folder), retry: false })
  return (
    <Dialog open onOpenChange={(open) => { if (!open) onClose() }}>
      <DialogContent unstyled asChild aria-describedby={undefined}>
        <div
          aria-label={skill.name}
          className="mx-rename mx-modal"
          // Radix closes on Escape; this keeps the key from closing the side panel under the window too.
          onKeyDown={(event) => { if (event.key === 'Escape') event.stopPropagation() }}
        >
          <ModalHead title={skill.name} onClose={onClose} />
          <ModalBody>
            {skill.detail !== '' && <p className="mx-modal-note">{AGENT_NAMES[skill.agent]} · {skill.detail}</p>}
            {text.isPending && <p className="mx-modal-note" role="status">Reading SKILL.md…</p>}
            {text.isError && <p className="mx-inspect-note is-error" role="alert">Could not read it: {errorMessage(text.error, 'the service did not answer')}</p>}
            {text.data !== undefined && <Markdown text={withoutFrontMatter(text.data)} className="mx-skills-text" />}
          </ModalBody>
        </div>
      </DialogContent>
    </Dialog>
  )
}
