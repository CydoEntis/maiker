import { invoke, isTauri } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import { z } from 'zod'

const MarkdownFileSchema = z.object({ path: z.string(), text: z.string() })

/**
 * A Markdown file anywhere on this computer, read by the host, which refuses anything else (ADR 0024). Call it only
 * for a file the person asked to see. `path` is full, or starts with `~/`; the answer's is where the file really is,
 * with `/`.
 */
export async function readMarkdownFile(path: string): Promise<{ path: string; text: string }> {
  if (!isTauri()) throw new Error('Files open in the desktop app')
  const file = MarkdownFileSchema.parse(await invoke('read_markdown_file', { path }))
  return { path: file.path.replaceAll('\\', '/'), text: file.text }
}

/**
 * Gives `open` each file the system asked the app to open ("Open with Maiker"), those from before the window was
 * listening included. Answers the way to stop.
 */
export function watchOpenedDocuments(open: (path: string) => void): () => void {
  if (!isTauri()) return () => undefined
  let stopped = false
  let unlisten: (() => void) | undefined
  const take = async () => {
    const paths = z.array(z.string()).parse(await invoke('take_opened_documents'))
    for (const path of paths) open(path.replaceAll('\\', '/'))
  }
  const failed = (error: unknown) => { console.warn('Could not take the files opened with the app', error) }
  listen('documents-opened', () => { take().catch(failed) }).then((stop) => {
    if (stopped) {
      stop()
      return
    }
    unlisten = stop
    take().catch(failed)
  }).catch(failed)
  return () => {
    stopped = true
    unlisten?.()
  }
}
