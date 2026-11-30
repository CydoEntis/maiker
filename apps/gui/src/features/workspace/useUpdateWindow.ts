import { useCallback, useEffect, useState, type Dispatch, type SetStateAction } from 'react'
import type { SettingsPreferences } from '@/features/settings/preferences'
import { useServiceNotice } from '@/features/updates/serviceNotice'
import { offerOf } from '@/features/updates/updateOffer'
import { dayOf, markWindowShown, opensByItself, windowShownOn } from '@/features/updates/updateWindowRule'
import type { UpdaterState } from '@/features/updates/useUpdater'

/**
 * The update window's state: what it says (an app update that needs the person, a service left on the older release)
 * and whether it is open. It opens by itself at most once a day, never over the first-run welcome or a restart.
 */
export function useUpdateWindow({ updaterState, skippedVersion, preferences, setPreferences, blocked }: {
  updaterState: UpdaterState
  skippedVersion: string | null
  preferences: SettingsPreferences
  setPreferences: Dispatch<SetStateAction<SettingsPreferences>>
  blocked: boolean
}) {
  const serviceNotice = useServiceNotice()
  const updateOffer = offerOf(updaterState, skippedVersion)
  const [updateWindowOpen, setUpdateWindowOpen] = useState(false)
  const waiting = updateOffer !== null || serviceNotice !== null
  const wanted = preferences.openUpdateWindow

  useEffect(() => {
    if (blocked) return
    const today = dayOf(new Date())
    if (!opensByItself({ wanted, waiting, today, shownOn: windowShownOn() })) return
    // Opened on the next turn, as the window's other effects open things, so the render that found the update finishes first.
    const timer = window.setTimeout(() => {
      markWindowShown(today)
      setUpdateWindowOpen(true)
    }, 0)
    return () => { window.clearTimeout(timer) }
  }, [wanted, waiting, blocked])

  const stopOpeningUpdateWindow = useCallback(() => {
    setPreferences((current) => ({ ...current, openUpdateWindow: false }))
  }, [setPreferences])

  return { updateOffer, serviceNotice, updateWindowOpen, setUpdateWindowOpen, stopOpeningUpdateWindow }
}
