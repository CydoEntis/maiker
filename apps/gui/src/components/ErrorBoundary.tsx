import { Component, type ReactNode } from 'react'
import { ReportContents } from '@/features/problems/ReportContents'
import { errorMessage } from '@/lib/error-message'
import { recordProblem, type Problem } from '@/lib/problems'

type ErrorBoundaryProps = {
  children: ReactNode
}

type ErrorBoundaryState = {
  hasError: boolean
  /** What failed, once it is recorded. */
  problem: Problem | null
  reporting: boolean
}

export default class ErrorBoundary extends Component<ErrorBoundaryProps, ErrorBoundaryState> {
  override state: ErrorBoundaryState = { hasError: false, problem: null, reporting: false }

  static getDerivedStateFromError(): Partial<ErrorBoundaryState> {
    return { hasError: true }
  }

  override componentDidCatch(error: unknown): void {
    this.setState({ problem: recordProblem({ title: 'The window could not be drawn', reason: errorMessage(error, 'No reason was given') }) })
  }

  override render() {
    const { hasError, problem, reporting } = this.state
    if (!hasError) return this.props.children
    return (
      <main className="fatal-error" role="alert">
        <h1>Maiker hit a problem</h1>
        <p>Reload the app to try again. Your chats keep running.</p>
        {problem !== null && <p>Problem code: {problem.code}</p>}
        <button type="button" onClick={() => { window.location.reload() }}>Reload app</button>
        {problem !== null && !reporting && <button type="button" onClick={() => { this.setState({ reporting: true }) }}>Report problem</button>}
        {problem !== null && reporting && <ReportContents problem={problem} />}
      </main>
    )
  }
}
