import { cleanup, render, screen } from '@testing-library/react'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { ChatPane } from './ChatPane'

vi.mock('./ChatSession', () => ({
  ChatSession: ({ agent }: { agent: string }) => <p>chat with {agent}</p>,
}))

afterEach(cleanup)

describe('the chat of a session', () => {
  it('is drawn for any agent the daemon runs, one over ACP included', () => {
    render(<ChatPane agent="opencode" link={{ conversation: 44, generation: 1, acp: true }} online />)
    expect(screen.getByText('chat with opencode')).toBeInTheDocument()
  })
})
