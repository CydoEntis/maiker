import * as React from "react"
import { RadioGroup as RadioGroupPrimitive } from "radix-ui"
import { cn } from "@/lib/utils"
import "./segmented.css"
import "./menu-row.css"

/** One choice out of several. Radix gives it the arrow keys, Tab as one stop, and the radio roles; what it looks like is the className. */
function RadioGroup({ className, ...props }: React.ComponentProps<typeof RadioGroupPrimitive.Root>) {
  return <RadioGroupPrimitive.Root data-slot="radio-group" className={className} {...props} />
}

function RadioGroupItem({ className, ...props }: React.ComponentProps<typeof RadioGroupPrimitive.Item>) {
  return <RadioGroupPrimitive.Item data-slot="radio-group-item" className={className} {...props} />
}

/**
 * The segmented control: a row of choices, one picked. It is the only one in the app, so every instance has the same
 * frame, room and picked look (components/ui/segmented.css); a caller decides only the choices and, with `full`, that
 * the row fills the width it is given.
 */
function Segmented({ className, full = false, ...props }: Omit<React.ComponentProps<typeof RadioGroupPrimitive.Root>, "ref"> & { full?: boolean }) {
  return <RadioGroupPrimitive.Root ref={followPicked} data-slot="segmented" orientation="horizontal" className={cn("mx-segmented", full && "is-full", className)} {...props} />
}

/**
 * Keeps the thumb under the picked choice: its place and width go to the stylesheet, again whenever the pick, the
 * choices or their sizes change.
 */
function followPicked(root: HTMLDivElement | null) {
  if (root === null) return undefined
  let frame = 0
  const place = () => {
    const picked = root.querySelector<HTMLElement>(':scope > [aria-checked="true"]')
    root.style.setProperty("--thumb-x", `${String(picked?.offsetLeft ?? 0)}px`)
    root.style.setProperty("--thumb-w", `${String(picked?.offsetWidth ?? 0)}px`)
    if (frame === 0 && (picked?.offsetWidth ?? 0) > 0) frame = requestAnimationFrame(() => { root.dataset.thumb = "ready" })
  }
  const sizes = typeof ResizeObserver === "undefined" ? null : new ResizeObserver(place)
  const watchSizes = () => {
    sizes?.observe(root)
    for (const child of Array.from(root.children)) sizes?.observe(child)
  }
  const picks = new MutationObserver(() => { watchSizes(); place() })
  picks.observe(root, { subtree: true, childList: true, attributes: true, attributeFilter: ["aria-checked"] })
  watchSizes()
  place()
  return () => { cancelAnimationFrame(frame); picks.disconnect(); sizes?.disconnect() }
}

type SegmentedItemProps = React.ComponentProps<typeof RadioGroupPrimitive.Item> & {
  /** A mark before the word. Given alone (no children) the choice is the mark only and needs an `aria-label`. */
  icon?: React.ReactNode
  /** While not picked the choice shows its mark alone, so a row of several still fits; its `title` still names it. */
  compact?: boolean
}

function SegmentedItem({ className, icon, compact = false, children, ...props }: SegmentedItemProps) {
  const iconOnly = icon !== undefined && children === undefined
  return (
    <RadioGroupPrimitive.Item data-slot="segmented-item" data-compact={compact ? "" : undefined} data-icon-only={iconOnly ? "" : undefined} className={className} {...props}>
      {icon !== undefined && <span className="mx-seg-mark">{icon}</span>}
      {children !== undefined && <span className="mx-seg-word">{children}</span>}
    </RadioGroupPrimitive.Item>
  )
}

export { RadioGroup, RadioGroupItem, Segmented, SegmentedItem }
