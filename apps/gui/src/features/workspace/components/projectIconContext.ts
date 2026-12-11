import { createContext } from 'react'

/** How a project's icon is drawn (Settings › Appearance). */
export const PROJECT_ICON_STYLES = ['letters', 'swatch', 'folder', 'filled'] as const
export type ProjectIconStyle = (typeof PROJECT_ICON_STYLES)[number]
export const PROJECT_ICON_TINTS = ['colour', 'gray'] as const
export type ProjectIconTint = (typeof PROJECT_ICON_TINTS)[number]

export type ProjectIconLook = { style: ProjectIconStyle; tint: ProjectIconTint }

export const ProjectIconContext = createContext<ProjectIconLook>({ style: 'letters', tint: 'colour' })
