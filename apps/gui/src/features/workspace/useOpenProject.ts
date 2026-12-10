import { useState } from 'react'
import type { PaletteStart } from '@/features/open-project/OpenProjectPalette'

/**
 * What the Open a project palette is shown for, null while it is not shown: where it starts, and whether the folder it
 * takes gets a session (the New session draft opens on it) or is opened as a project alone, kept in the sidebar.
 */
export type OpenProjectRequest = { start: PaletteStart; purpose: 'session' | 'project' }

/** The request every Add a remote machine control makes: the palette on its New machine level, the folder then browsed opened as a project alone. */
export const ADD_MACHINE: OpenProjectRequest = { start: { kind: 'machine' }, purpose: 'project' }

/** The window's one Open a project state: `useWorkspaceState` owns it, `WorkspaceDialogs` shows it. */
export function useOpenProjectState() {
  return useState<OpenProjectRequest | null>(null)
}
