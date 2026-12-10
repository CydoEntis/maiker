import { render, screen } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { describe, expect, it, vi } from 'vitest'
import { UpdateWindow } from './UpdateWindow'
import { UpdateButton } from './UpdateButton'
import { publishServiceNotice } from './serviceNotice'
import type { Offer } from './updateOffer'

const available: Offer = { status: 'available', version: '0.89.0', notes: '- Faster chats\n- Fewer toasts' }
const service = { version: '0.87.0', canRestart: true, waitingForIdle: true }

function show(extra: Partial<Parameters<typeof UpdateWindow>[0]> = {}) {
  const props = {
    open: true, onClose: vi.fn(), offer: available, service: null, version: '0.88.0', opensByItself: true,
    onDownload: vi.fn(), onRestartNow: vi.fn(), onRetry: vi.fn(), onSkip: vi.fn(), onStopOpening: vi.fn(), ...extra,
  }
  render(<UpdateWindow {...props} />)
  return props
}

describe('the update window', () => {
  it('names the new version, says what is new and updates on its main button', async () => {
    const props = show()
    expect(screen.getByRole('dialog', { name: 'Maiker 0.89.0 is ready' })).toBeVisible()
    expect(screen.getByText('v0.88.0 → v0.89.0')).toBeVisible()
    expect(screen.getByText('Fewer toasts')).toBeVisible()
    await userEvent.click(screen.getByRole('button', { name: 'Update' }))
    expect(props.onDownload).toHaveBeenCalledOnce()
  })

  it('turns off opening by itself on Don’t show again, and closes', async () => {
    const props = show()
    await userEvent.click(screen.getByRole('button', { name: 'Don’t show again' }))
    expect(props.onStopOpening).toHaveBeenCalledOnce()
    expect(props.onClose).toHaveBeenCalledOnce()
  })

  it('has no Don’t show again once it no longer opens by itself', () => {
    show({ opensByItself: false })
    expect(screen.queryByRole('button', { name: 'Don’t show again' })).toBeNull()
  })

  it('closes on Later, and Esc, leaving the update for the sidebar button', async () => {
    const props = show()
    await userEvent.click(screen.getByRole('button', { name: 'Later' }))
    await userEvent.keyboard('{Escape}')
    expect(props.onClose).toHaveBeenCalledTimes(2)
    expect(props.onDownload).not.toHaveBeenCalled()
  })

  it('says plainly that a service on the older release finishes when chats are quiet, and finishes it on request', async () => {
    const askRestart = vi.fn()
    publishServiceNotice(service, askRestart)
    const props = show({ offer: null, service })
    expect(screen.getByRole('dialog', { name: 'Almost done updating Maiker' })).toBeVisible()
    expect(screen.getByText(/still on 0\.87\.0\. Maiker finishes updating it when no session is busy/)).toBeVisible()
    await userEvent.click(screen.getByRole('button', { name: 'Finish now' }))
    expect(props.onClose).toHaveBeenCalledOnce()
    expect(askRestart).toHaveBeenCalledOnce()
    publishServiceNotice(null, null)
  })

  it('offers no Finish now for a service whose sessions are not saved', () => {
    show({ offer: null, service: { ...service, canRestart: false, waitingForIdle: false } })
    expect(screen.queryByRole('button', { name: 'Finish now' })).toBeNull()
    expect(screen.getByText(/sessions are not saved/)).toBeVisible()
  })

  it('restarts into a downloaded update', async () => {
    const props = show({ offer: { status: 'ready', version: '0.89.0' } })
    await userEvent.click(screen.getByRole('button', { name: 'Restart now' }))
    expect(props.onRestartNow).toHaveBeenCalledOnce()
  })
})

describe('the sidebar update button', () => {
  it('draws nothing while no update waits', () => {
    const { container } = render(<UpdateButton offer={null} service={null} onOpen={vi.fn()} />)
    expect(container).toBeEmptyDOMElement()
  })

  it('names the update and opens the window', async () => {
    const onOpen = vi.fn()
    render(<UpdateButton offer={available} service={null} onOpen={onOpen} />)
    await userEvent.click(screen.getByRole('button', { name: 'Update to 0.89.0' }))
    expect(onOpen).toHaveBeenCalledOnce()
  })

  it('shows for a service left on the older release alone', () => {
    render(<UpdateButton offer={null} service={service} onOpen={vi.fn()} />)
    expect(screen.getByRole('button', { name: /Finish updating/ })).toBeVisible()
  })

  it('names the session a waiting restart is held by', () => {
    show({ offer: null, service: { ...service, waitingOn: 'Sub agents dying' } })
    expect(screen.getByText(/It is waiting for “Sub agents dying”\./)).toBeInTheDocument()
  })
})
