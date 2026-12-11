import type { Skill } from '@/api/skills'

/** Where each agent keeps a project's skills, from the top of the project. */
const PROJECT_SKILLS = { Claude: '.claude/skills', Codex: '.agents/skills' } as const

/** A project skill's `SKILL.md`, as a path from the top of the project. */
export function projectSkillPath(skill: Skill): string {
  return `${PROJECT_SKILLS[skill.agent]}/${skill.id}/SKILL.md`
}

/** A `SKILL.md` without the front matter at its top: the name and description there are shown above it already. */
export function withoutFrontMatter(text: string): string {
  return text.replace(/^\uFEFF?---\n[\s\S]*?\n---[ \t]*(\n|$)/, '').trimStart()
}
