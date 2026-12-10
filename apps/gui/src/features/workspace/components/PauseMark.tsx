import { Pause } from 'lucide-react'
import './paused.css'

/** Two solid bars: what a paused session wears. */
export function PauseMark() {
  return <Pause className="mx-pause-mark" fill="currentColor" strokeWidth={0} aria-hidden="true" />
}
