import { logProblem } from '@/api/diagnostics'
import { errorMessage } from '@/lib/error-message'
import { onProblem, problemLine, recordProblem } from '@/lib/problems'

/** The web view says this when a layout settles over two frames; nothing failed. */
const NOT_A_PROBLEM = /ResizeObserver loop/

/**
 * Writes each problem to the app's own log, and records what the code never caught. Such a failure shows nothing by
 * itself, so without this nobody would hear of it.
 */
export function watchProblems(): () => void {
  const stopLogging = onProblem((problem) => {
    logProblem(problemLine(problem)).catch((error: unknown) => {
      // Logging it as a problem would come straight back here.
      console.warn('The app log did not take a problem', error)
    })
  })
  const onError = (event: ErrorEvent) => {
    const said = errorMessage(event.error, event.message)
    if (!NOT_A_PROBLEM.test(said)) recordProblem({ title: 'Something failed inside the window', reason: said })
  }
  const onRejection = (event: PromiseRejectionEvent) => {
    recordProblem({ title: 'Something failed inside the window', reason: errorMessage(event.reason, 'No reason was given') })
  }
  window.addEventListener('error', onError)
  window.addEventListener('unhandledrejection', onRejection)
  return () => {
    stopLogging()
    window.removeEventListener('error', onError)
    window.removeEventListener('unhandledrejection', onRejection)
  }
}
