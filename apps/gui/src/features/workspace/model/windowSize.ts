/** Under this width the sidebar is the narrow rail, and expanding it opens the full sidebar over the window. */
export const COMPACT_WIDTH_PX = 700
/** Under this width the docked sidebar is held slim, so every session stays named beside the main pane. */
export const SLIM_BELOW_PX = 1100
export const SLIM_SIDEBAR_PX = 220
/** Under this width panes stack in one column and the pane header folds its split buttons into the menu. */
export const NARROW_WIDTH_PX = 800

/** The docked sidebar's width. A small window starts it slim; once its edge has been dragged, the picked width stands. */
export function dockedSidebarWidth(saved: number, slim: boolean, picked: boolean): number {
  return slim && !picked ? Math.min(saved, SLIM_SIDEBAR_PX) : saved
}
