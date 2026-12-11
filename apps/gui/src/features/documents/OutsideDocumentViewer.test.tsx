import { act, render, screen } from '@testing-library/react'
import { describe, expect, it, vi } from 'vitest'
import { readMarkdownFile } from '@/api/markdownFile'
import { OutsideDocumentViewer } from './OutsideDocumentViewer'
import { closeOutsideDocument, showOutsideDocument } from './outsideDocument'

vi.mock('@/api/markdownFile', () => ({
  readMarkdownFile: vi.fn((path: string) => Promise.resolve({ path, text: '# The plan' })),
  watchOpenedDocuments: vi.fn(() => () => undefined),
}))

describe('a Markdown file outside any project', () => {
  it('is drawn over the window when asked for, and goes when closed', async () => {
    render(<OutsideDocumentViewer wrap={{ on: false, toggle: () => undefined }} onCopyPath={() => undefined} />)
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
    expect(readMarkdownFile).not.toHaveBeenCalled()

    act(() => { showOutsideDocument('/tmp/plan.md') })
    expect(await screen.findByRole('heading', { name: 'The plan' })).toBeInTheDocument()
    expect(readMarkdownFile).toHaveBeenCalledWith('/tmp/plan.md')

    act(() => { closeOutsideDocument() })
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument()
  })
})
