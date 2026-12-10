import { beforeEach, describe, expect, it } from 'vitest'
import { startChoiceFor } from './lastWho'

describe('the model and effort a start without the draft uses', () => {
  beforeEach(() => { window.localStorage.clear() })

  it('is the agent default, which adds nothing to the command line, until something was picked', () => {
    expect(startChoiceFor('claude')).toEqual({ model: 'default', reasoning: 'default' })
  })
})
