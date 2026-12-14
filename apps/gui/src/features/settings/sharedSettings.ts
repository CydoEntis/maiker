import { useEffect, useRef } from 'react'
import { toast } from '@/lib/toast'
import {
  listenSharedSettings, requestSharedSettings, setSharedSetting, type SharedSettingKey, type SharedSettings,
} from '@/api/sharedSettings'
import { rememberSoundChoices } from '@/data/notificationSound'
import { framesOfTuiSpinner, isWebSpinner, tuiSpinnerOfFrames } from '@/lib/spinner-styles'
import { themeIdOf, themeNameOf } from '@/features/workspace/theme/themes'
import { bypassOffOf, type SettingsPreferences } from './preferences'

type Update = (change: (current: SettingsPreferences) => SettingsPreferences) => void

/**
 * The shared settings as this window's own preferences would write them. A key is left out when this
 * window holds something the shared config cannot (a web spinner, the System theme mode, an agent
 * the shared "last used" stands for), so it never overwrites the other app's choice with a stand-in.
 */
export function sharedFrom(preferences: SettingsPreferences): Partial<SharedSettings> {
  const shared: Partial<SharedSettings> = {
    default_agent: preferences.defaultAgent,
    sidebar_side: preferences.sidebarSide,
    theme_dark: themeIdOf(preferences.darkTheme),
    theme_light: themeIdOf(preferences.lightTheme),
    start_dir: preferences.startFolder,
    reduce_motion: preferences.reduceMotion,
    bypass_off: [...preferences.bypassOff],
    update_machines: preferences.updateMachines,
  }
  if (preferences.themeMode !== 'system') shared.appearance = preferences.themeMode
  if (!isWebSpinner(preferences.spinner)) shared.spinner = [...framesOfTuiSpinner(preferences.spinner)]
  return shared
}

/** These preferences, with what the daemon says laid over them. Values this window cannot show are kept as they are. */
export function applyShared(preferences: SettingsPreferences, shared: SharedSettings): SettingsPreferences {
  const next: SettingsPreferences = {
    ...preferences,
    sidebarSide: shared.sidebar_side,
    startFolder: shared.start_dir,
    reduceMotion: shared.reduce_motion,
    bypassOff: bypassOffOf(shared.bypass_off) ?? preferences.bypassOff,
    updateMachines: shared.update_machines,
  }
  if (shared.default_agent === 'claude' || shared.default_agent === 'codex') next.defaultAgent = shared.default_agent
  const dark = themeNameOf(shared.theme_dark)
  const light = themeNameOf(shared.theme_light)
  if (dark !== null) next.darkTheme = dark
  if (light !== null) next.lightTheme = light
  // The shared config has two modes; this window also has System, which stays unless the other app moved off it.
  if (preferences.themeMode !== 'system') next.themeMode = shared.appearance
  const spinner = tuiSpinnerOfFrames(shared.spinner)
  if (spinner !== null) next.spinner = spinner
  return next
}

const same = (a: unknown, b: unknown) => JSON.stringify(a) === JSON.stringify(b)

/**
 * The settings to send after the preferences went from `before` to `after`: the keys this window's
 * user changed that the daemon does not already have (all of them while what it has is not known). Keys that did not change are never sent, so
 * a stand-in this window holds (its own agent for the shared "last used") cannot overwrite the other app's choice.
 */
export function changesToSend(before: SettingsPreferences, after: SettingsPreferences, shared: SharedSettings | null): Array<[SharedSettingKey, SharedSettings[SharedSettingKey]]> {
  const was = sharedFrom(before)
  const now = sharedFrom(after)
  const changes: Array<[SharedSettingKey, SharedSettings[SharedSettingKey]]> = []
  for (const key of Object.keys(now) as SharedSettingKey[]) {
    const value = now[key]
    if (value !== undefined && !same(value, was[key]) && !same(value, shared?.[key])) changes.push([key, value])
  }
  return changes
}

const entriesOf = (settings: Partial<SharedSettings>) => Object.entries(settings) as Array<[SharedSettingKey, SharedSettings[SharedSettingKey]]>

function send(key: SharedSettingKey, value: SharedSettings[SharedSettingKey]): void {
  void setSharedSetting(key, value).catch((error: unknown) => { toast.failed('Could not save a shared setting', error) })
}

const CONFIG_PROBLEM_TOAST = 'config-problem'

/**
 * Says that config.toml cannot be used whole, once per problem, and takes it back when it can. Until then the service runs
 * without the part that is wrong, and may ask before agents act, so this is not a change to let pass unseen.
 */
export function tellConfigProblem(problem: string, told: string): void {
  if (problem === told) return
  if (problem === '') {
    toast.dismiss(CONFIG_PROBLEM_TOAST)
    return
  }
  toast.warning('Part of your settings file could not be used', {
    id: CONFIG_PROBLEM_TOAST,
    description: 'The rest of your settings apply. Open the details to see what to fix.',
    details: problem,
  })
}

/**
 * Keeps the shared keys of the preferences in step with the daemon's config: what the daemon says
 * (at start, and when the other app changes one) is laid over the preferences, and a change made
 * here is sent to the daemon. The daemon is the source of truth while it is reachable; the
 * browser-storage copy of the preferences is only what shows before it answers.
 */
export function useSharedSettings(preferences: SettingsPreferences, update: Update, connected: boolean) {
  const known = useRef<SharedSettings | null>(null)
  /** Changed here while the daemon could not be told: sent with its first answer, which must not undo them. */
  const unsent = useRef<Partial<SharedSettings>>({})
  const before = useRef(preferences)

  useEffect(() => {
    if (!connected) return undefined
    let stop: (() => void) | undefined
    let stopped = false
    void listenSharedSettings((shared) => {
      tellConfigProblem(shared.config_problem, known.current?.config_problem ?? '')
      known.current = shared
      rememberSoundChoices({ needs: shared.sound_needs, done: shared.sound_done, volume: shared.sound_volume })
      const held = unsent.current
      unsent.current = {}
      update((current) => applyShared(current, { ...shared, ...held }))
      for (const [key, value] of entriesOf(held)) {
        if (!same(value, shared[key])) send(key, value)
      }
    }).then((unlisten) => {
      if (stopped) unlisten()
      else stop = unlisten
      return requestSharedSettings()
    }).catch((error: unknown) => { toast.failed('Could not read the shared settings', error) })
    return () => {
      stopped = true
      stop?.()
      known.current = null
    }
  }, [connected, update])

  useEffect(() => {
    const was = before.current
    before.current = preferences
    const shared = known.current
    if (shared === null) {
      unsent.current = { ...unsent.current, ...Object.fromEntries(changesToSend(was, preferences, null)) }
      return
    }
    // The daemon's answer lands in `known`, so each change is sent once.
    for (const [key, value] of changesToSend(was, preferences, shared)) send(key, value)
  }, [preferences])
}
