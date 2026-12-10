import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { beforeEach, describe, expect, it, vi } from 'vitest'

const host = vi.hoisted(() => ({
  installed: ['claude', 'codex'] as string[],
  progress: vi.fn<(progress: { agent: string; percent: number | null; line: string }) => void>(),
  command: vi.fn((agent: string) => Promise.resolve(`install-${agent} --yes`)),
  install: vi.fn<(agent: string) => Promise<{ version: string | null }>>(),
}))

vi.mock('@/api/daemon', () => ({ agentsInstalled: () => Promise.resolve(host.installed) }))
vi.mock('@/api/agentInstall', () => ({
  agentInstallCommand: host.command,
  installAgent: host.install,
  listenInstallProgress: (handler: (progress: { agent: string; percent: number | null; line: string }) => void) => { host.progress.mockImplementation(handler); return Promise.resolve(() => undefined) },
}))
vi.mock('@/api/folders', () => ({
  listFolders: (_machine: number, path: string) => Promise.resolve(path.endsWith('code')
    ? { path, exists: true, entries: [{ name: 'api', git: 'main', has_children: true }, { name: 'web', git: 'dev', has_children: true }, { name: 'notes', git: null, has_children: false }], truncated: false, can_create: true }
    : { path, exists: false, entries: [], truncated: false, can_create: false }),
}))

import { DEFAULT_LIGHT_THEME, DEFAULT_THEME } from '@/features/workspace/theme/themes'
import { Onboarding } from './Onboarding'

const HOME = '/home/ada'

function setup(over: { reducedMotion?: boolean; startFolder?: string } = {}) {
  const props = {
    home: HOME,
    startFolder: over.startFolder ?? '',
    onChooseFolder: vi.fn(() => Promise.resolve<string | null>(null)),
    look: { themeMode: 'dark' as const, darkTheme: DEFAULT_THEME, lightTheme: DEFAULT_LIGHT_THEME, terminalFontFamily: '', terminalFontSize: 13 },
    systemDark: true,
    reducedMotion: over.reducedMotion ?? true,
    portalContainer: null,
    onFinish: vi.fn(),
  }
  render(<Onboarding {...props} />)
  return props
}

/** Past the drawing, as any key takes it. */
async function toWindow(user: ReturnType<typeof userEvent.setup>) {
  await user.keyboard('a')
  return screen.findByRole('heading', { name: /Welcome/ })
}

/** Install, then the confirm under the command it shows. */
async function confirmInstall(user: ReturnType<typeof userEvent.setup>, label: string) {
  await user.click(await screen.findByRole('button', { name: `Install ${label}` }))
  const run = await screen.findByRole('button', { name: `Run the install of ${label}` })
  await waitFor(() => { expect(run).toBeEnabled() })
  await user.click(run)
}

beforeEach(() => { host.install.mockReset(); host.command.mockClear(); host.installed = ['claude', 'codex'] })

describe('the drawing', () => {
  it('gives way to the window on any key, and the scans have started under it', async () => {
    const user = userEvent.setup()
    setup({ reducedMotion: false })
    expect(screen.queryByRole('heading', { name: /Welcome/ })).toBeNull()
    await toWindow(user)
    expect(await screen.findByRole('list', { name: 'Ready to use' })).toBeInTheDocument()
  })

  it('gives way by itself, and leaves no timer running after it', async () => {
    vi.useFakeTimers()
    try {
      setup({ reducedMotion: false })
      await act(async () => { await vi.advanceTimersByTimeAsync(2000) })
      expect(screen.getByRole('heading', { name: /Welcome/ })).toBeInTheDocument()
      // Whatever was queued when the window came up runs once; nothing re-arms itself.
      await act(async () => { await vi.runOnlyPendingTimersAsync() })
      expect(vi.getTimerCount()).toBe(0)
    } finally {
      vi.useRealTimers()
    }
  })

  it('keeps Esc for the drawing: it shows the window and ends nothing', async () => {
    const user = userEvent.setup()
    const props = setup()
    await user.keyboard('{Escape}')
    expect(props.onFinish).not.toHaveBeenCalled()
    expect(await screen.findByRole('heading', { name: /Welcome/ })).toBeInTheDocument()
  })
})

/** Presses Continue as many times as it takes to reach a step. */
async function onTo(user: ReturnType<typeof userEvent.setup>, heading: 'Make it yours' | 'Where’s your code?') {
  await toWindow(user)
  while (screen.queryByRole('heading', { name: heading }) === null) await user.click(screen.getByRole('button', { name: 'Continue' }))
}

describe('the steps', () => {
  it('goes forward and back, one decision a screen', async () => {
    const user = userEvent.setup()
    setup()
    await toWindow(user)
    expect(screen.queryByRole('button', { name: 'Back' })).toBeNull()
    await user.click(screen.getByRole('button', { name: 'Continue' }))
    expect(screen.getByRole('heading', { name: 'Make it yours' })).toHaveFocus()
    await user.keyboard('{Enter}')
    expect(screen.getByRole('img', { name: 'Step 3 of 3' })).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Back' }))
    expect(screen.getByRole('heading', { name: 'Make it yours' })).toBeInTheDocument()
  })

  it('shows the installed agents first and offers an install for the others', async () => {
    const user = userEvent.setup()
    setup()
    await toWindow(user)
    const ready = await screen.findByRole('list', { name: 'Ready to use' })
    expect(within(ready).getAllByRole('listitem')).toHaveLength(2)
    expect(within(screen.getByRole('list', { name: 'Add more' })).getByRole('button', { name: 'Install Gemini' })).toBeInTheDocument()
  })

  it('saves the picked theme, font and size with the first terminal', async () => {
    const user = userEvent.setup()
    const props = setup({ startFolder: '/work' })
    await onTo(user, 'Make it yours')
    await user.click(screen.getByRole('button', { name: 'Dracula' }))
    expect(screen.getByRole('button', { name: 'Dracula' })).toHaveAttribute('aria-pressed', 'true')
    await user.click(screen.getByRole('button', { name: 'Terminal font: Geist Mono' }))
    await user.click(await screen.findByRole('menuitem', { name: 'Fira Code' }))
    fireEvent.change(screen.getByRole('slider'), { target: { value: '15' } })
    expect(props.onFinish).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'Continue' }))
    await user.click(screen.getByRole('button', { name: 'Open my first terminal' }))
    expect(props.onFinish).toHaveBeenCalledWith({ themeMode: 'dark', darkTheme: 'Dracula', terminalFontFamily: 'Fira Code', terminalFontSize: 15, startFolder: '/work' }, '/work')
  })

  it('moves along the themes with the arrow keys', async () => {
    const user = userEvent.setup()
    setup()
    await onTo(user, 'Make it yours')
    const pressed = () => within(screen.getByRole('group', { name: 'Themes' })).getByRole('button', { pressed: true }).getAttribute('aria-label')
    const first = pressed()
    await user.keyboard('{ArrowRight}')
    expect(pressed()).not.toBe(first)
    await user.keyboard('{ArrowLeft}')
    expect(pressed()).toBe(first)
  })

  it('opens the first terminal in the folder that holds git projects', async () => {
    const user = userEvent.setup()
    const props = setup()
    await onTo(user, 'Where’s your code?')
    expect(await screen.findByRole('button', { name: /~\/code/ })).toHaveAttribute('aria-pressed', 'true')
    await user.click(screen.getByRole('button', { name: 'Open my first terminal' }))
    expect(props.onFinish).toHaveBeenCalledWith({ startFolder: `${HOME}/code` }, `${HOME}/code`)
  })

  it('goes on with Enter too', async () => {
    const user = userEvent.setup()
    const props = setup({ startFolder: '/work' })
    await onTo(user, 'Where’s your code?')
    await user.keyboard('{Enter}')
    expect(props.onFinish).toHaveBeenCalledWith({ startFolder: '/work' }, '/work')
  })

  it('takes a folder from the system picker in one press', async () => {
    const user = userEvent.setup()
    const props = setup()
    props.onChooseFolder.mockResolvedValue('/srv/work')
    await onTo(user, 'Where’s your code?')
    await user.click(screen.getByRole('button', { name: 'Choose another folder…' }))
    expect(await screen.findByRole('button', { name: /\/srv\/work/ })).toHaveAttribute('aria-pressed', 'true')
  })
})

describe('with no agent installed', () => {
  beforeEach(() => { host.installed = [] })

  it('shows the exact command and runs nothing until it is confirmed', async () => {
    const user = userEvent.setup()
    setup()
    await toWindow(user)
    await user.click(await screen.findByRole('button', { name: 'Install Gemini' }))
    expect(await screen.findByText('install-gemini --yes')).toBeInTheDocument()
    expect(host.install).not.toHaveBeenCalled()
    await user.click(screen.getByRole('button', { name: 'Cancel installing Gemini' }))
    expect(screen.getByRole('button', { name: 'Install Gemini' })).toBeInTheDocument()
  })

  it('installs in the background, then marks the agent installed', async () => {
    const user = userEvent.setup()
    let finish: (result: { version: string | null }) => void = () => undefined
    host.install.mockReturnValue(new Promise((resolve) => { finish = resolve }))
    setup()
    await toWindow(user)
    await confirmInstall(user, 'Gemini')
    expect(await screen.findByRole('progressbar', { name: 'Installing Gemini' })).toBeInTheDocument()
    await act(async () => { finish({ version: '0.6.1' }); await Promise.resolve() })
    expect(await screen.findByRole('list', { name: 'Ready to use' })).toHaveTextContent('Gemini')
  })

  it('runs a second install after the first, since the shell runs one at a time', async () => {
    const user = userEvent.setup()
    host.install.mockReturnValue(new Promise(() => undefined))
    setup()
    await toWindow(user)
    await confirmInstall(user, 'Gemini')
    await confirmInstall(user, 'OpenCode')
    expect(host.install).toHaveBeenCalledTimes(1)
  })

  it('says why an install failed and offers it again', async () => {
    const user = userEvent.setup()
    host.install.mockRejectedValue(new Error('npm is not on this computer'))
    setup()
    await toWindow(user)
    await confirmInstall(user, 'Gemini')
    expect(await screen.findByRole('alert')).toHaveTextContent(/not on this computer/)
    expect(screen.getByRole('button', { name: 'Try installing Gemini again' })).toBeInTheDocument()
  })
})

describe('skipping', () => {
  it.each(['key', 'button'])('ends by %s, keeps the choices and opens no terminal', async (how) => {
    const user = userEvent.setup()
    const props = setup({ startFolder: '/work' })
    await toWindow(user)
    if (how === 'key') await user.keyboard('{Escape}')
    else await user.click(screen.getByRole('button', { name: 'Skip' }))
    expect(props.onFinish).toHaveBeenCalledExactlyOnceWith({ startFolder: '/work' }, null)
  })
})
