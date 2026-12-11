import { createContext } from 'react'

/** How status marks are drawn (Settings › Appearance): the shaped icons, or small dots. */
export const STATUS_MARK_STYLES = ['icons', 'dots'] as const
export type StatusMarkStyle = (typeof STATUS_MARK_STYLES)[number]

/** The window's choice; outside the window (a test, the gallery) the icons. */
export const StatusMarkStyleContext = createContext<StatusMarkStyle>('icons')
