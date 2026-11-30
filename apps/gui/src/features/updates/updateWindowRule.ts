const SHOWN_ON_KEY = 'maiker.gui.update.window-shown-on'

/** The local calendar day, so "once a day" turns over at the person's midnight. */
const TWO_DIGITS = 2

export function dayOf(time: Date): string {
  const pad = (value: number) => String(value).padStart(TWO_DIGITS, '0')
  return `${String(time.getFullYear())}-${pad(time.getMonth() + 1)}-${pad(time.getDate())}`
}

/**
 * Whether the update window opens by itself: something about an update waits, the person has not turned it off, and it
 * has not opened by itself yet today. Past that, the sidebar's update button is the way in.
 */
export function opensByItself({ wanted, waiting, today, shownOn }: { wanted: boolean; waiting: boolean; today: string; shownOn: string | null }): boolean {
  return wanted && waiting && shownOn !== today
}

export function windowShownOn(): string | null {
  try {
    return window.localStorage.getItem(SHOWN_ON_KEY)
  } catch {
    return null
  }
}

export function markWindowShown(day: string): void {
  try {
    window.localStorage.setItem(SHOWN_ON_KEY, day)
  } catch {
    // Without storage it may open again on the next launch today; that is all that is lost.
  }
}
