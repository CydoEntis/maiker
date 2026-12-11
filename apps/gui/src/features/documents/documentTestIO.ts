import { vi } from 'vitest'
import type { DocumentIO } from './useDocument'

/** A document on a pretend disk. */
export function fakeDisk(initial: string) {
  const disk = { text: initial }
  const io: DocumentIO = { read: vi.fn(() => Promise.resolve(disk.text)) }
  return { io, disk, agentEdits: (text: string) => { disk.text = text } }
}
