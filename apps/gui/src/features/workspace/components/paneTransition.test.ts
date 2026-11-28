import { afterEach, describe, expect, it, vi } from 'vitest'
import { placePanes } from './paneTransition'

describe('moving panes', () => {
  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    document.body.innerHTML = ''
    Reflect.deleteProperty(document, 'startViewTransition')
  })

  function windowWithAPane() {
    document.body.innerHTML = '<div class="mx-panes"><div class="mx-pane" data-session-id="s"></div></div>'
    vi.stubGlobal('matchMedia', () => ({ matches: false }))
    const start = vi.fn((update: () => void) => { update(); return { finished: Promise.resolve() } })
    Object.assign(document, { startViewTransition: start })
    return start
  }

  it('glides where the web view can', async () => {
    const start = windowWithAPane()
    const update = vi.fn()
    await placePanes(update)
    expect([start.mock.calls.length, update.mock.calls.length]).toEqual([1, 1])
  })

  it('just moves them on Linux, where a transition takes the whole window down', async () => {
    const start = windowWithAPane()
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15')
    const update = vi.fn()
    await placePanes(update)
    expect([start.mock.calls.length, update.mock.calls.length]).toEqual([0, 1])
  })
})
