/** The CSS variables the window's size rules read, so one setting resizes every rule that uses it. */
export function sizeVariables(sidebarWidth: number): Record<string, string> {
  return { '--sidebar-w': `${String(sidebarWidth)}px` }
}
