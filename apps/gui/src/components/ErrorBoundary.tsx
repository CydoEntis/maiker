import { Component, type ReactNode } from 'react'
import { TriangleAlert } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { ReportContents } from '@/features/problems/ReportContents'
import { readSettingsPreferences } from '@/features/settings/preferences'
import { withLook } from '@/features/workspace/theme/look'
import { activeThemeName, findTheme, themeStyle } from '@/features/workspace/theme/themes'
import { errorMessage } from '@/lib/error-message'
import { recordProblem, type Problem } from '@/lib/problems'
import './error-boundary.css'

type ErrorBoundaryProps = {
  children: ReactNode
}

type ErrorBoundaryState = {
  hasError: boolean
  /** What failed, once it is recorded. */
  problem: Problem | null
  reporting: boolean
}

/** The theme the window was drawn in. The window that held it is gone, so it is read from the saved choice. */
function savedTheme() {
  const systemDark = typeof window.matchMedia !== 'function' || window.matchMedia('(prefers-color-scheme: dark)').matches
  return withLook(findTheme(activeThemeName(readSettingsPreferences(), systemDark)))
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
    const theme = savedTheme()
    return (
      <main className="mx-app mx-crash" role="alert" style={themeStyle(theme)} data-theme-kind={theme.light ? 'light' : 'dark'}>
        <section className="mx-crash-card">
          <span className="mx-crash-mark" aria-hidden="true"><TriangleAlert size={20} /></span>
          <h1>Maiker hit a problem</h1>
          <p>Reload the app to try again. Your sessions keep running.</p>
          {problem !== null && <p className="mx-crash-code">Problem code: {problem.code}</p>}
          <div className="mx-crash-actions">
            {problem !== null && !reporting && <Button variant="ghost" size="xl" onClick={() => { this.setState({ reporting: true }) }}>Report problem</Button>}
            <Button size="xl" onClick={() => { window.location.reload() }}>Reload app</Button>
          </div>
          {problem !== null && reporting && <div className="mx-crash-report"><ReportContents problem={problem} /></div>}
        </section>
      </main>
    )
  }
}
