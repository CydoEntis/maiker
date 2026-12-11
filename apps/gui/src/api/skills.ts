import { invoke, isTauri } from '@tauri-apps/api/core'
import { z } from 'zod'

/**
 * The skills of Claude Code and Codex on this computer, through its daemon: list them, read one's `SKILL.md`, remove
 * one. The daemon cleans every string; it is still other people's text, so the window shows it as text and never as
 * markup.
 */

const AgentSchema = z.enum(['Claude', 'Codex'])
const ScopeSchema = z.enum(['User', 'Project', 'Local'])

export type SkillAgent = z.infer<typeof AgentSchema>

const SkillSchema = z.object({
  agent: AgentSchema,
  kind: z.literal('Skill'),
  scope: ScopeSchema,
  /** The skill's folder name, which a request names it by. */
  id: z.string(),
  name: z.string(),
  /** Its one-line description; may be empty. */
  detail: z.string(),
})

export type Skill = z.infer<typeof SkillSchema>
export type SkillList = { skills: Skill[]; problems: string[] }

const ErrorSchema = z.union([
  z.literal('NotFound'),
  z.object({ Invalid: z.string() }),
  z.object({ Failed: z.string() }),
])

function answerOf<T>(ok: z.ZodType<T>) {
  return z.union([z.object({ Ok: ok }), z.object({ Err: ErrorSchema })])
}

const ListAnswer = answerOf(z.object({ List: z.object({ items: z.array(SkillSchema), problems: z.array(z.string()).default([]) }) }))
const DoneAnswer = answerOf(z.object({ Done: z.string() }))
const TextAnswer = answerOf(z.string())

function words(error: z.infer<typeof ErrorSchema>): string {
  if (error === 'NotFound') return 'That skill is not there any more.'
  return 'Invalid' in error ? error.Invalid : error.Failed
}

/** Asks the daemon and unwraps its answer; rejects with one line saying why not. */
async function ask<T>(command: string, args: Record<string, unknown>, schema: z.ZodType<{ Ok: T } | { Err: z.infer<typeof ErrorSchema> }>): Promise<T> {
  if (!isTauri()) throw new Error('Skills are only available in the desktop app')
  const answer = schema.parse(await invoke<unknown>(command, args))
  if ('Err' in answer) throw new Error(words(answer.Err))
  return answer.Ok
}

/** What names one listed skill. A project's skill needs the project's folder. */
const targetOf = (skill: Skill, project: string | null) => ({ agent: skill.agent, kind: skill.kind, id: skill.id, scope: skill.scope, project: skill.scope === 'User' ? null : project })

/** The user's skills, and those of the project at `project` (a folder on this computer) when one is given. */
export async function listSkills(project: string | null): Promise<SkillList> {
  const { List } = await ask('skills', { request: { List: { project } } }, ListAnswer)
  return { skills: List.items, problems: List.problems }
}

/** The text of a skill's `SKILL.md`. */
export async function readSkill(skill: Skill, project: string | null): Promise<string> {
  return ask('skill_file', { target: targetOf(skill, project) }, TextAnswer)
}

/** Deletes a skill's folder; a linked one loses only the link. */
export async function removeSkill(skill: Skill, project: string | null): Promise<void> {
  await ask('skills', { request: { Remove: { target: targetOf(skill, project) } } }, DoneAnswer)
}
