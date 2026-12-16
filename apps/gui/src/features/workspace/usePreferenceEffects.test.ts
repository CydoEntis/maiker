import { renderHook } from '@testing-library/react'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { readSettingsPreferences } from '@/features/settings/preferences'
import { usePreferenceEffects } from './usePreferenceEffects'

describe('the settings marked on the page', () => {
  beforeEach(() => { localStorage.clear() })

  it('turns the file-name colours on and off with Colour file names', () => {
    const preferences = readSettingsPreferences()
    const { rerender } = renderHook((props: { colourFileNames: boolean }) => {
      usePreferenceEffects({ preferences: { ...preferences, ...props }, reducedMotion: false })
    }, { initialProps: { colourFileNames: true } })
    expect(document.documentElement.dataset.fileColours).toBe('on')
    rerender({ colourFileNames: false })
    expect(document.documentElement.dataset.fileColours).toBe('off')
  })
})

describe('whether looping effects run', () => {
  let hidden = false
  beforeEach(() => {
    hidden = false
    vi.useFakeTimers()
    vi.spyOn(document, 'hidden', 'get').mockImplementation(() => hidden)
  })
  afterEach(() => {
    vi.useRealTimers()
    vi.restoreAllMocks()
  })

  const mount = () => renderHook(() => { usePreferenceEffects({ preferences: readSettingsPreferences(), reducedMotion: false }) })

  it('pauses them while the window is hidden and runs them again once it shows, even when nothing says so', () => {
    const { unmount } = mount()
    expect(document.documentElement.dataset.window).toBe('active')
    hidden = true
    document.dispatchEvent(new Event('visibilitychange'))
    expect(document.documentElement.dataset.window).toBe('inactive')
    // WebKitGTK may show the window again without a visibilitychange: the next look finds it.
    hidden = false
    vi.advanceTimersByTime(1000)
    expect(document.documentElement.dataset.window).toBe('active')
    unmount()
  })

  it('runs them again on a pointer move, without waiting for the next look', () => {
    const { unmount } = mount()
    hidden = true
    document.dispatchEvent(new Event('visibilitychange'))
    hidden = false
    window.dispatchEvent(new Event('pointermove'))
    expect(document.documentElement.dataset.window).toBe('active')
    unmount()
  })
})
