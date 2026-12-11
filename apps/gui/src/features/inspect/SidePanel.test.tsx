import { fireEvent, render, screen, within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { useState, type ReactNode } from 'react'
import { describe, expect, it, vi } from 'vitest'
import { closeOtherTabs, closeTab, EMPTY_PANEL, openTab, pinTerminal, showTab, tabOf, type PanelTabs, type SurfaceKind } from './panelTabs'
import { SidePanel } from './SidePanel'
import { SURFACES } from './surfaces'

const ALL: readonly SurfaceKind[] = ['files', 'changes']

/** The panel over the real tab model, as the window holds it: each terminal it starts is `new1`, `new2`, … */
function Panel({ start = EMPTY_PANEL, offered = ALL, onClosePanel = vi.fn() }: { start?: PanelTabs; offered?: readonly SurfaceKind[]; onClosePanel?: () => void }) {
  const [panel, setPanel] = useState(start)
  const [started, setStarted] = useState(0)
  return (
    <SidePanel
      tabs={panel.tabs}
      active={panel.active}
      offered={offered}
      nameOf={(tab) => (tab.kind === 'terminal' ? `Terminal ${tab.id}` : SURFACES[tab.kind].label)}
      menuRoot={null}
      onOpen={(kind) => {
        setPanel((current) => openTab(current, kind === 'terminal' ? tabOf(kind, `new${String(started + 1)}`) : tabOf(kind)))
        if (kind === 'terminal') setStarted(started + 1)
      }}
      onShow={(id) => { setPanel((current) => showTab(current, id)) }}
      onClose={(id) => { setPanel((current) => closeTab(current, id)) }}
      onCloseOthers={(id) => { setPanel((current) => closeOtherTabs(current, id)) }}
      onPin={(id) => { setPanel((current) => pinTerminal(current, id)) }}
      onClosePanel={onClosePanel}
    >
      {(tab) => (tab.kind === 'terminal' ? <div data-terminal-surface><input aria-label={`Shell ${tab.id}`} /></div> : <p>Body of {tab.id}</p>)}
    </SidePanel>
  )
}

const OFFERED: readonly SurfaceKind[] = ['files', 'changes']

/** The switcher's choices, by name, and the one picked. */
const choices = () => screen.getAllByRole('radio').map((choice) => choice.getAttribute('aria-label'))
const picked = () => screen.getByRole('radio', { checked: true }).getAttribute('aria-label')
const filesAndTerminal = openTab(openTab(EMPTY_PANEL, tabOf('files')), tabOf('terminal', 't1'))

describe('the side panel', () => {
  it('opens on its first screen with no tab, which offers the surfaces; the switcher then brings the other forward', async () => {
    const user = userEvent.setup()
    render(<Panel offered={OFFERED} />)
    const picker = screen.getByRole('group', { name: 'Open a surface' })
    expect(within(picker).getAllByRole('button')).toHaveLength(OFFERED.length)
    expect(screen.queryByRole('radio')).toBeNull()

    await user.click(within(picker).getByRole('button', { name: /Files/ }))

    expect(screen.queryByRole('group', { name: 'Open a surface' })).toBeNull()
    expect(choices()).toEqual(['Files', 'Changes'])
    expect(picked()).toBe('Files')
    expect(screen.getByRole('region', { name: 'Files' })).toHaveTextContent('Body of files')

    await user.click(screen.getByRole('radio', { name: 'Changes' }))

    expect(picked()).toBe('Changes')
    expect(screen.getByRole('region', { name: 'Changes' })).toHaveTextContent('Body of changes')
  })

  it('opens a surface on its letter while the first screen has the keys', async () => {
    const user = userEvent.setup()
    render(<Panel offered={OFFERED} />)
    expect(screen.getByRole('group', { name: 'Open a surface' })).toHaveFocus()
    await user.keyboard('d')
    expect(picked()).toBe('Changes')
  })

  it('counts the changed files beside Changes, and says nothing for none', () => {
    const { rerender } = render(<SidePanel tabs={[tabOf('files')]} active="files" offered={OFFERED} counts={{ changes: 3 }} nameOf={(tab) => SURFACES[tab.kind].label} menuRoot={null} onOpen={vi.fn()} onShow={vi.fn()} onClose={vi.fn()} onCloseOthers={vi.fn()} onPin={vi.fn()} onClosePanel={vi.fn()}>{() => null}</SidePanel>)
    expect(screen.getByRole('radio', { name: 'Changes, 3' })).toBeInTheDocument()
    rerender(<SidePanel tabs={[tabOf('files')]} active="files" offered={OFFERED} counts={{ changes: 0 }} nameOf={(tab) => SURFACES[tab.kind].label} menuRoot={null} onOpen={vi.fn()} onShow={vi.fn()} onClose={vi.fn()} onCloseOthers={vi.fn()} onPin={vi.fn()} onClosePanel={vi.fn()}>{() => null}</SidePanel>)
    expect(screen.getByRole('radio', { name: 'Changes' })).toBeInTheDocument()
  })

  it('keeps a terminal opened before as a choice after the surfaces, and shows it when picked', async () => {
    const user = userEvent.setup()
    render(<Panel start={filesAndTerminal} offered={OFFERED} />)
    expect(choices()).toEqual(['Files', 'Changes', 'Terminal t1'])
    await user.click(screen.getByRole('radio', { name: 'Terminal t1' }))
    expect(picked()).toBe('Terminal t1')
    expect(screen.getByRole('textbox', { name: 'Shell t1' })).toBeInTheDocument()
  })

  it('offers Close, Close others, pinning and a new terminal on a right-click of a terminal', async () => {
    render(<Panel start={filesAndTerminal} offered={OFFERED} />)
    fireEvent.contextMenu(screen.getByRole('radio', { name: 'Terminal t1' }))
    const menu = within(await screen.findByRole('menu'))
    expect(menu.getByRole('menuitem', { name: 'New terminal' })).toBeInTheDocument()
    fireEvent.click(menu.getByRole('menuitem', { name: 'Pin to the bottom' }))
    // Pinned, it is no longer in the panel: the drawer under the pane shows it.
    expect(choices()).toEqual(['Files', 'Changes'])
  })

  it('closes the other tabs from a terminal\'s right-click and keeps the one it was asked on', async () => {
    render(<Panel start={openTab(filesAndTerminal, tabOf('changes'))} offered={OFFERED} />)
    fireEvent.contextMenu(screen.getByRole('radio', { name: 'Terminal t1' }))
    fireEvent.click(within(await screen.findByRole('menu')).getByRole('menuitem', { name: 'Close others' }))
    expect(picked()).toBe('Terminal t1')
  })

  it('pins the terminal in front from the header, which other surfaces do not offer', async () => {
    const user = userEvent.setup()
    render(<Panel start={filesAndTerminal} offered={OFFERED} />)
    await user.click(screen.getByRole('button', { name: 'Pin terminal to the bottom' }))
    expect(choices()).toEqual(['Files', 'Changes'])
    expect(screen.queryByRole('button', { name: 'Pin terminal to the bottom' })).toBeNull()
  })

  it('closes on Esc and on its close button, but leaves Esc to the program in a terminal', async () => {
    const user = userEvent.setup()
    const onClosePanel = vi.fn()
    render(<Panel start={filesAndTerminal} offered={OFFERED} onClosePanel={onClosePanel} />)

    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Shell t1' }), { key: 'Escape' })
    expect(onClosePanel).not.toHaveBeenCalled()

    fireEvent.keyDown(screen.getByRole('radio', { name: 'Terminal t1' }), { key: 'Escape' })
    expect(onClosePanel).toHaveBeenCalledTimes(1)
    await user.click(screen.getByRole('button', { name: 'Close panel' }))
    expect(onClosePanel).toHaveBeenCalledTimes(['esc', 'button'].length)
  })

  it('draws a file\'s sheet inside the panel while it floats; Esc puts the sheet away before the panel', async () => {
    const onClosePanel = vi.fn()
    const onCloseSheet = vi.fn()
    const props = { tabs: [tabOf('files')], active: 'files', offered: OFFERED, nameOf: (tab: { kind: SurfaceKind }) => SURFACES[tab.kind].label, menuRoot: null, onOpen: vi.fn(), onShow: vi.fn(), onClose: vi.fn(), onCloseOthers: vi.fn(), onPin: vi.fn(), onClosePanel }
    const sheet = { node: <p>The file</p>, max: false, onClose: onCloseSheet }
    // The sheet's room is measured from the main card to the panel, as the window lays them out.
    const inWindow = (panel: ReactNode) => <div className="mx-app"><main className="mx-main" />{panel}</div>
    const { rerender } = render(inWindow(<SidePanel {...props} floating sheet={sheet}>{() => <p>List</p>}</SidePanel>))
    const panel = screen.getByRole('complementary', { name: 'Side panel' })
    expect(await within(panel).findByText('The file')).toBeInTheDocument()

    fireEvent.keyDown(screen.getByRole('radio', { name: 'Files' }), { key: 'Escape' })
    expect(onCloseSheet).toHaveBeenCalledTimes(1)
    expect(onClosePanel).not.toHaveBeenCalled()

    // Closed, the file stays drawn while it slides out, and takes no more input.
    rerender(inWindow(<SidePanel {...props} floating sheet={{ ...sheet, leaving: true }}>{() => <p>List</p>}</SidePanel>))
    expect(screen.getByText('The file').closest('.mx-inspect-sheet')).toHaveAttribute('inert')
    // Pinned, the panel is a column of its own, and the sheet floats over the terminals instead.
    rerender(inWindow(<SidePanel {...props} floating={false} sheet={sheet}>{() => <p>List</p>}</SidePanel>))
    expect(within(panel).queryByText('The file')).toBeNull()
  })

  it('puts itself away on Esc from a terminal behind it while it floats, and leaves Esc alone in a window over the app', () => {
    const onClosePanel = vi.fn()
    const props = { tabs: [tabOf('files')], active: 'files', offered: OFFERED, nameOf: (tab: { kind: SurfaceKind }) => SURFACES[tab.kind].label, menuRoot: null, onOpen: vi.fn(), onShow: vi.fn(), onClose: vi.fn(), onCloseOthers: vi.fn(), onPin: vi.fn(), onClosePanel }
    render(<><textarea aria-label="Terminal behind" /><div role="dialog"><input aria-label="Palette" /></div><SidePanel {...props} floating escapeFromAnywhere>{() => <p>List</p>}</SidePanel></>)
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Palette' }), { key: 'Escape' })
    expect(onClosePanel).not.toHaveBeenCalled()
    fireEvent.keyDown(screen.getByRole('textbox', { name: 'Terminal behind' }), { key: 'Escape' })
    expect(onClosePanel).toHaveBeenCalledTimes(1)
  })
})
