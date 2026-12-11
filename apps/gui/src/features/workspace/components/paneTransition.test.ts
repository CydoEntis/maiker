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

  it('slides them by transform on Linux, where a transition takes the whole window down', async () => {
    const start = windowWithAPane()
    vi.spyOn(navigator, 'userAgent', 'get').mockReturnValue('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15')
    const pane = document.querySelector<HTMLElement>('.mx-pane')
    if (pane === null) throw new Error('no pane')
    let left = 0
    pane.getBoundingClientRect = () => new DOMRect(left, 0, 400, 300)
    const animate = vi.fn<(frames: Keyframe[]) => { finished: Promise<void> }>(() => ({ finished: Promise.resolve() }))
    Object.assign(pane, { animate })

    await placePanes(() => { left = 400 })

    expect(start).not.toHaveBeenCalled()
    expect(animate.mock.calls[0]?.[0][0]).toMatchObject({ transform: 'translate(-400px, 0px) scale(1, 1)' })
  })

  it('just moves them with Reduce motion on', async () => {
    const start = windowWithAPane()
    vi.stubGlobal('matchMedia', () => ({ matches: true }))
    const update = vi.fn()
    await placePanes(update)
    expect([start.mock.calls.length, update.mock.calls.length]).toEqual([0, 1])
  })
})
