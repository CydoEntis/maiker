import { describe, expect, it } from 'vitest'
import { CheckSchema } from '@/features/inspect/checks'
import { AnsweredApprovalSchema, ApprovalRequestSchema, HistoryEntrySchema } from '@/features/chat/historyInput'
import { CHECKED_SHAPES } from './daemon'
import { CHECKED_SHAPES as EXTENSIONS } from './extensions'
// Written by `the_desktop_apps_samples_are_the_shapes_of_today` (crates/maitty-shared/src/sample.rs), from the types Rust sends.
import samples from './wire-samples.json'

const shapes = {
  ...CHECKED_SHAPES,
  ...EXTENSIONS,
  CheckInfo: CheckSchema,
  HistoryEntry: HistoryEntrySchema,
  ApprovalRequest: ApprovalRequestSchema,
  AnsweredApproval: AnsweredApprovalSchema,
}

describe('what the daemon writes', () => {
  it('has a shape here for every sample', () => {
    expect(Object.keys(shapes).sort()).toEqual(Object.keys(samples).sort())
  })

  it.each(Object.keys(samples) as (keyof typeof samples)[])('%s is read in every form it takes', (name) => {
    const unread = (samples[name] as readonly unknown[]).flatMap((sample) => {
      const parsed = shapes[name].safeParse(sample)
      return parsed.success ? [] : [JSON.stringify(parsed.error.issues.map((issue) => `${issue.path.join('.')}: ${issue.message}`))]
    })

    expect([...new Set(unread)]).toEqual([])
  })
})
