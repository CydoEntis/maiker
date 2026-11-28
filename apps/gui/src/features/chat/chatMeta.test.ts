import { describe, expect, it } from 'vitest'
import { asksToSwitchModel, modelLabel } from './chatMeta'

describe('the mode and model in plain words', () => {

  it('names a model by family and version, with or without a date', () => {
    expect(modelLabel('claude-sonnet-5-5')).toBe('sonnet 5.5')
    expect(modelLabel('claude-opus-4-1-20250805')).toBe('opus 4.1')
  })

  it('keeps a model name it cannot read, minus the vendor prefix', () => {
    expect(modelLabel('claude-haiku-latest')).toBe('haiku-latest')
    expect(modelLabel('gpt-6-luna')).toBe('gpt-6-luna')
    expect(modelLabel(null)).toBeNull()
  })
})

describe('Claude Code asking to switch the model', () => {
  const ask = ['> /model opus', '', 'Switch model?', 'Your next response will be slower and use more tokens', '', '  1 Yes, switch to Opus 5.5', '  2 No, go back'].join('\n')

  it('is read from the last lines of the screen', () => {
    expect(asksToSwitchModel(ask)).toBe(true)
    expect(asksToSwitchModel(`${'older line\n'.repeat(40)}${ask}`)).toBe(true)
  })

  it('is not read from a screen where it has scrolled away, or one that only says the words', () => {
    expect(asksToSwitchModel(`${ask}\n${'later line\n'.repeat(40)}`)).toBe(false)
    expect(asksToSwitchModel('Set model to Haiku 5.5')).toBe(false)
    expect(asksToSwitchModel('Switch model? is a question Claude asks')).toBe(false)
  })
})
