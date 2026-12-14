/** The changed files of one folder, in the order the diff lists them. `folder` is '' for the project's top. */
export type FolderGroup<File> = { folder: string; files: File[] }

/** A path's folder, without the trailing slash; '' for a file at the project's top. */
export function folderOf(path: string): string {
  const cut = path.lastIndexOf('/')
  return cut === -1 ? '' : path.slice(0, cut)
}

/** The files grouped by the folder they sit in: the project's top first, then the folders by name. */
export function groupByFolder<File extends { path: string }>(files: readonly File[]): FolderGroup<File>[] {
  const groups = new Map<string, File[]>()
  for (const file of files) {
    const folder = folderOf(file.path)
    const group = groups.get(folder)
    if (group) group.push(file)
    else groups.set(folder, [file])
  }
  return [...groups.entries()]
    .sort(([a], [b]) => (a === '' ? -1 : b === '' ? 1 : a.localeCompare(b)))
    .map(([folder, grouped]) => ({ folder, files: grouped }))
}

type Counted = { path: string; additions: number; deletions: number }

/** What the summary row says about the ticked files: how many, and the lines they add and remove. */
export type Selection = { label: string; additions: number; deletions: number }

/**
 * The summary of a commit's selection. With every file ticked it counts the whole diff (`totals`), which also holds the
 * files a long list leaves out; with some unticked, only the ticked files the list shows.
 */
export function selectionOf(files: readonly Counted[], skipped: ReadonlySet<string>, totals: { additions: number; deletions: number }): Selection {
  const chosen = files.filter((file) => !skipped.has(file.path))
  if (chosen.length === files.length) return { label: `${String(files.length)} changed`, ...totals }
  return {
    label: `${String(chosen.length)} of ${String(files.length)} selected`,
    additions: chosen.reduce((sum, file) => sum + file.additions, 0),
    deletions: chosen.reduce((sum, file) => sum + file.deletions, 0),
  }
}
