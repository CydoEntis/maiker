import { useEffect, useState } from 'react'
import { X } from 'lucide-react'
import { keptPicture, warmPicture } from '../keptPictures'
import { Dialog, DialogClose, DialogContent, DialogTitle, DialogTrigger } from '@/components/ui/dialog'

/**
 * A kept image as something an `<img>` can show: its address once the host has read it, null while
 * it is being read and when it cannot be (swept, or not an image).
 */
function useKeptPicture(path: string, wanted: boolean): string | null {
  const [, setRead] = useState(0)
  useEffect(() => {
    if (!wanted || keptPicture(path) !== null) return
    let current = true
    void warmPicture(path).then(() => { if (current) setRead((count) => count + 1) })
    return () => { current = false }
  }, [path, wanted])
  return wanted ? keptPicture(path) : null
}

const THUMB = 'size-8 shrink-0 rounded object-cover'

type Props = {
  name: string
  /** The kept file, read by the host when no `preview` is already held. */
  path: string
  /** An address the window already has for the picture (a pasted image's thumbnail). */
  preview?: string | null
  /** The picture's thumbnail when shown, or a stand-in while there is none. */
  fallback: React.ReactNode
  className?: string
  /** A label shown beside the thumbnail and part of what opens the picture, so the whole chip is one click. */
  children?: React.ReactNode
}

/** An image's thumbnail, with its label if given; clicking any of it opens the picture in a framed window over a scrim, and Escape, its ×, or a click outside closes it. */
export function ImageThumb({ name, path, preview = null, fallback, className = THUMB, children }: Props) {
  const kept = useKeptPicture(path, preview === null)
  const src = preview ?? kept
  if (src === null) return <>{fallback}{children}</>
  return (
    <Dialog>
      <DialogTrigger asChild>
        <button type="button" aria-label={`View ${name}`} title={`View ${name}`} className="flex min-w-0 flex-1 cursor-zoom-in items-center gap-2 overflow-hidden rounded text-left">
          <img src={src} alt="" className={className} />
          {children}
        </button>
      </DialogTrigger>
      <DialogContent unstyled overlayClassName="fixed inset-0 z-50 grid place-items-center bg-(--scrim) p-10" aria-describedby={undefined} className="flex max-h-full max-w-full flex-col overflow-hidden rounded-lg border border-line2 bg-card outline-none">
        {/* A frame with a title strip, so it reads as a window over the app and not as part of it (a screenshot of the app looks like the app). */}
        <div className="flex shrink-0 items-center gap-3 border-b border-line2 bg-card2 py-1.5 pr-1.5 pl-3">
          <DialogTitle className="min-w-0 flex-1 truncate text-sm font-medium text-fg">{name}</DialogTitle>
          <span className="shrink-0 text-xs text-fg2">Esc to close</span>
          <DialogClose aria-label="Close" className="inline-flex size-7 shrink-0 items-center justify-center rounded text-fg2 hover:text-fg">
            <X className="size-4" aria-hidden="true" />
          </DialogClose>
        </div>
        <div className="flex min-h-0 items-center justify-center bg-term p-3">
          <img src={src} alt={name} className="max-h-[calc(100vh-10rem)] max-w-[calc(100vw-7rem)] rounded object-contain" />
        </div>
      </DialogContent>
    </Dialog>
  )
}
