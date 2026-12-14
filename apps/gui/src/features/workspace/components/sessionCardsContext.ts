import { createContext } from 'react'

/** How much a session row shows (Settings › Appearance): its name and mark, or a second line saying where and what it runs. */
export const SESSION_CARDS = ['compact', 'detailed'] as const
export type SessionCards = (typeof SESSION_CARDS)[number]

/** The window's choice; outside the window (a test, the gallery) the compact row. */
export const SessionCardsContext = createContext<SessionCards>('compact')
