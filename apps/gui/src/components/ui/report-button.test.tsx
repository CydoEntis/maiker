import { render, screen } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { problemCode } from '@/lib/problems'
import { ReportButton } from './report-button'

describe('the Report button', () => {
  it('shows a bug mark and the word Report, with the code only in its name', () => {
    const code = problemCode('Claude stopped', 'It crashed')
    render(<ReportButton title="Claude stopped" reason="It crashed" />)

    const button = screen.getByRole('button', { name: `Report problem ${code}` })
    expect(button).toHaveTextContent(/^Report$/)
    expect(button.querySelector('svg')).not.toBeNull()
    expect(screen.queryByText(code)).toBeNull()
  })
})
