import { createContext } from 'react'

/** The replies of one chat being typed in right now, so a turn's footer does not say Done above words still appearing. */
export class TypingRows {
  private readonly keys = new Set<string>()
  private readonly listeners = new Set<() => void>()

  readonly busy = (): boolean => this.keys.size > 0

  readonly subscribe = (listener: () => void): (() => void) => {
    this.listeners.add(listener)
    return () => { this.listeners.delete(listener) }
  }

  begin(key: string): () => void {
    this.keys.add(key)
    this.notify()
    return () => {
      this.keys.delete(key)
      this.notify()
    }
  }

  private notify(): void {
    for (const listener of this.listeners) listener()
  }
}

export const TypingRowsContext = createContext<TypingRows>(new TypingRows())
