import { useCallback, useEffect, useRef, useState, type Dispatch, type SetStateAction } from 'react'
import type { SettingsPreferences } from '@/features/settings/preferences'
import { useServiceNotice } from '@/features/updates/serviceNotice'
import { offerOf } from '@/features/updates/updateOffer'
import { dayOf, markWindowShown, opensByItself, windowShownOn } from '@/features/updates/updateWindowRule'
import type { UpdaterState } from '@/features/updates/useUpdater'

/**
 * The update window's state: what it says (an app update that needs the person, a service left on the older release)
 * and whether it is open. It opens by itself at most once a day, never over the first-run welcome or a restart.
 * Nor over Settings, which has its own update buttons.
 */
export function useUpdateWindow({ updaterState, skippedVersion, preferences, setPreferences, blocked, settingsOpen }: {
  updaterState: UpdaterState
  skippedVersion: string | null
  preferences: SettingsPreferences
  setPreferences: Dispatch<SetStateAction<SettingsPreferences>>
  blocked: boolean
  settingsOpen: boolean
}) {
  const serviceNotice = useServiceNotice()
  const updateOffer = offerOf(updaterState, skippedVersion)
  const [updateWindowOpen, setUpdateWindowOpen] = useState(false)
  const waiting = updateOffer !== null || serviceNotice !== null
  const wanted = preferences.openUpdateWindow

  useEffect(() => {
    if (blocked || settingsOpen) return
    const today = dayOf(new Date())
    if (!opensByItself({ wanted, waiting, today, shownOn: windowShownOn() })) return
    // Opened on the next turn, as the window's other effects open things, so the render that found the update finishes first.
    const timer = window.setTimeout(() => {
      markWindowShown(today)
      setUpdateWindowOpen(true)
    }, 0)
    return () => { window.clearTimeout(timer) }
  }, [wanted, waiting, blocked, settingsOpen])

  // A downloaded update waits for a restart, and updates are a dialog, never a toast: the window opens when one is ready,
  // once for each version, even after it opened today for the offer, and not over the welcome or a restart.
  const readyVersion = updaterState.status === 'ready' ? updaterState.version : null
  const offeredReady = useRef<string | null>(null)
  useEffect(() => {
    if (readyVersion === null || blocked || offeredReady.current === readyVersion) return
    offeredReady.current = readyVersion
    // Ready while the person is in Settings, they have its button: no popup then, or once they close it.
    if (settingsOpen) return
    const timer = window.setTimeout(() => { setUpdateWindowOpen(true) }, 0)
    return () => { window.clearTimeout(timer) }
  }, [readyVersion, blocked, settingsOpen])

  const stopOpeningUpdateWindow = useCallback(() => {
    setPreferences((current) => ({ ...current, openUpdateWindow: false }))
  }, [setPreferences])

  return { updateOffer, serviceNotice, updateWindowOpen, setUpdateWindowOpen, stopOpeningUpdateWindow }
}
