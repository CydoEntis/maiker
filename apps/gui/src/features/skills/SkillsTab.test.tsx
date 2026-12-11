import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import { listSkills, readSkill, removeSkill, type Skill } from '@/api/skills'
import { SkillsTab } from './SkillsTab'
import { withoutFrontMatter } from './skillFile'

vi.mock('@/api/skills', () => ({ listSkills: vi.fn(), readSkill: vi.fn(), removeSkill: vi.fn(() => Promise.resolve()) }))

const ours: Skill = { agent: 'Codex', kind: 'Skill', scope: 'Project', id: 'release', name: 'release', detail: 'Cuts a release' }
const mine: Skill = { agent: 'Claude', kind: 'Skill', scope: 'User', id: 'notes', name: 'Notes', detail: 'Keeps notes' }

function show(onOpenProjectFile = vi.fn()) {
  render(
    <QueryClientProvider client={new QueryClient()}>
      <SkillsTab folder="/work/app" projectName="app" onOpenProjectFile={onOpenProjectFile} />
    </QueryClientProvider>,
  )
  return onOpenProjectFile
}

describe('the skills tab', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(listSkills).mockResolvedValue({ skills: [ours, mine], problems: [] })
  })

  it('lists the project’s skills apart from the ones every project gets', async () => {
    show()

    expect(within(await screen.findByRole('region', { name: 'In app' })).getByText('Cuts a release')).toBeInTheDocument()
    expect(within(screen.getByRole('region', { name: 'All projects' })).getByText('Keeps notes')).toBeInTheDocument()
    expect(listSkills).toHaveBeenCalledWith('/work/app')
  })

  it('opens a project’s skill in the file viewer', async () => {
    const user = userEvent.setup()
    const open = show()

    await user.click(await screen.findByRole('button', { name: /^release/ }))

    expect(open).toHaveBeenCalledExactlyOnceWith('.agents/skills/release/SKILL.md')
    expect(readSkill).not.toHaveBeenCalled()
  })

  it('reads a user’s skill in a window, as text and never as markup', async () => {
    vi.mocked(readSkill).mockResolvedValue('---\nname: Notes\n---\n# How to\n<img src=x onerror=alert(1)>')
    const user = userEvent.setup()
    show()

    await user.click(await screen.findByRole('button', { name: /^Notes/ }))

    expect(await screen.findByText('How to')).toBeInTheDocument()
    expect(document.querySelector('img')).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Close' }))
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('removes a skill only after the question is answered yes', async () => {
    const user = userEvent.setup()
    show()

    await user.click(await screen.findByRole('button', { name: 'Remove Notes' }))
    await user.click(screen.getByRole('button', { name: 'Cancel' }))
    expect(removeSkill).not.toHaveBeenCalled()

    await user.click(screen.getByRole('button', { name: 'Remove Notes' }))
    await user.click(screen.getByRole('button', { name: 'Remove skill' }))

    expect(removeSkill).toHaveBeenCalledExactlyOnceWith(mine, '/work/app')
    await waitFor(() => { expect(listSkills).toHaveBeenCalledTimes(2) })
  })

  it('says why the list could not be read and tries again', async () => {
    vi.mocked(listSkills).mockRejectedValueOnce(new Error('the service is older than this app'))
    const user = userEvent.setup()
    show()

    expect(await screen.findByRole('alert')).toHaveTextContent('older than this app')
    await user.click(screen.getByRole('button', { name: 'Try again' }))

    expect(await screen.findByText('Keeps notes')).toBeInTheDocument()
  })
})

describe('the front matter of a skill file', () => {
  it('is left out, and a file without it is whole', () => {
    expect(withoutFrontMatter('---\nname: a\n---\n\nbody')).toBe('body')
    expect(withoutFrontMatter('body\n---\nmore')).toBe('body\n---\nmore')
  })
})
