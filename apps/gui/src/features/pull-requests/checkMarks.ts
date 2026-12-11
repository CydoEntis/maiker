import { CircleCheck, CircleDashed, CircleDot, CircleX } from 'lucide-react'
import type { PullTone } from './model'

/** The mark beside a check, by how it stands. */
export const CHECK_MARKS: Readonly<Record<PullTone, typeof CircleCheck>> = { failed: CircleX, running: CircleDot, passed: CircleCheck, none: CircleDashed }
