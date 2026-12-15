import { useEffect } from 'react'
import { setInterfaceZoom } from '@/api/interfaceZoom'
import { toast } from '@/lib/toast'
import { type SettingsPreferences, writeSettingsPreferences } from '@/features/settings/preferences'
import { markGpu } from '@/lib/gpu'
import { isWindowShown, subscribeWindowActivity } from '@/lib/window-activity'

const PERCENT = 100
/** How often a window that reads as hidden is asked again (see the effect below). */
const RECHECK_HIDDEN_MS = 1000

/** Saves the settings and marks them on the page, where the stylesheet reads them, and sizes the window. */
export function usePreferenceEffects({ preferences, reducedMotion }: {
  preferences: SettingsPreferences
  reducedMotion: boolean
}) {
  useEffect(() => {
    try {
      writeSettingsPreferences(preferences)
    } catch (error) {
      toast.failed('Could not save settings', error)
    }
  }, [preferences])

  useEffect(() => {
    setInterfaceZoom(preferences.interfaceSize / PERCENT).catch((error: unknown) => { toast.failed('Could not change the interface size', error) })
  }, [preferences.interfaceSize])

  useEffect(() => {
    document.documentElement.dataset.reducedMotion = String(reducedMotion)
  }, [reducedMotion])

  useEffect(() => {
    document.documentElement.dataset.fileColours = preferences.colourFileNames ? 'on' : 'off'
  }, [preferences.colourFileNames])

  useEffect(() => {
    document.documentElement.dataset.wrapLines = preferences.wrapLines ? 'on' : 'off'
  }, [preferences.wrapLines])

  useEffect(() => { markGpu() }, [])

  // Looping effects pause in the stylesheet while the window is hidden. It is an attribute on <html>, not
  // React state, so a focus change repaints nothing and re-renders nothing. WebKitGTK does not always say
  // when a hidden window shows again (no `visibilitychange`), which left every spinner standing still
  // until a click: while the window reads as hidden it is asked again each second and on any input.
  useEffect(() => {
    let recheck: number | undefined
    const mark = () => {
      const shown = isWindowShown()
      const word = shown ? 'active' : 'inactive'
      if (document.documentElement.dataset.window !== word) document.documentElement.dataset.window = word
      if (shown) {
        window.clearInterval(recheck)
        recheck = undefined
      } else {
        recheck ??= window.setInterval(mark, RECHECK_HIDDEN_MS)
      }
    }
    mark()
    const unsubscribe = subscribeWindowActivity(mark)
    window.addEventListener('pointermove', mark, { passive: true })
    window.addEventListener('keydown', mark)
    return () => {
      unsubscribe()
      window.removeEventListener('pointermove', mark)
      window.removeEventListener('keydown', mark)
      window.clearInterval(recheck)
    }
  }, [])
}
