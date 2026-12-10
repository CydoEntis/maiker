import { clearProblems, reportProblem, useProblems } from '@/lib/problems'
import { useMinute } from '@/lib/clock'
import { Card } from '@/features/settings/components/DesktopSettings'
import { ExportLogsCard } from '@/features/settings/components/ExportLogsCard'
import { agoWords } from '@/features/agents/problem'

/** Settings › Updates & help, last: the errors this window showed, newest first, each with its report, and the logs on their own. */
export function ProblemsPage() {
  const problems = useProblems()
  const now = useMinute()
  return (
    <>
      <Card title="Recent problems" meta={problems.length === 0 ? undefined : <button type="button" className="mx-scard-button" onClick={clearProblems}>Clear</button>}>
        {problems.length === 0
          ? <p className="mx-problems-none">Nothing has gone wrong lately.</p>
          : (
            <ul className="mx-problems" aria-label="Recent problems">
              {problems.map((problem) => (
                <li key={problem.id}>
                  <span className="mx-problems-words">
                    <strong>{problem.title}{problem.count > 1 && ` ×${String(problem.count)}`}</strong>
                    {problem.reason !== '' && <span>{problem.reason}</span>}
                    <span className="mx-problems-when"><code>{problem.code}</code> {agoWords(problem.at, now)} ago</span>
                  </span>
                  <button type="button" className="mx-scard-button" aria-label={`Report problem ${problem.code}`} onClick={() => { reportProblem(problem) }}>Report</button>
                </li>
              ))}
            </ul>
          )}
      </Card>
      <ExportLogsCard />
    </>
  )
}
