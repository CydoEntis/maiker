/** How a file's changes are drawn: one column, or the old and the new side by side. */
export type DiffLayout = 'unified' | 'split'

const KEY = 'maiker.diffLayout'

export const isDiffLayout = (value: unknown): value is DiffLayout => value === 'unified' || value === 'split'

/** The layout last chosen, for every file. A per-person convenience; a blocked store just forgets. */
export function rememberedLayout(): DiffLayout {
  try {
    const kept = window.localStorage.getItem(KEY)
    return isDiffLayout(kept) ? kept : 'unified'
  } catch {
    return 'unified'
  }
}

export function rememberLayout(layout: DiffLayout): void {
  try {
    window.localStorage.setItem(KEY, layout)
  } catch {
    // Private windows and blocked storage: the choice lasts until the viewer closes.
  }
}
