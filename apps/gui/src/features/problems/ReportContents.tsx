import { useEffect, useState } from 'react'
import { prepareDiagnostics, saveDiagnostics, type DiagnosticsPreview } from '@/api/diagnostics'
import { Button } from '@/components/ui/button'
import { copyText } from '@/lib/clipboard'
import { errorMessage } from '@/lib/error-message'
import { currentProblems, problemLine, type Problem } from '@/lib/problems'

/** How many of the problems before it a report holds. */
const LED_UP = 20

type Phase = { kind: 'reading' } | { kind: 'ready'; preview: DiagnosticsPreview } | { kind: 'failed'; why: string }

/**
 * A report about one problem: what it holds, part by part and as the exact text, then Copy or Save. It is read when this
 * is drawn and goes nowhere by itself. When the host cannot make one, the problem itself can still be copied.
 */
export function ReportContents({ problem, onClose }: { problem: Problem; onClose?: () => void }) {
  const [phase, setPhase] = useState<Phase>({ kind: 'reading' })
  const [said, setSaid] = useState<string | null>(null)

  useEffect(() => {
    let current = true
    const before = currentProblems().filter((held) => held.id !== problem.id && held.at <= problem.at).slice(0, LED_UP).map(problemLine).reverse()
    prepareDiagnostics({ problem: problemLine(problem), before, machine: problem.machine }).then(
      (preview) => { if (current) setPhase({ kind: 'ready', preview }) },
      (error: unknown) => { if (current) setPhase({ kind: 'failed', why: errorMessage(error, 'No reason was given') }) },
    )
    return () => { current = false }
  }, [problem])

  const text = phase.kind === 'ready' ? phase.preview.text : problemLine(problem)
  const copy = () => {
    copyText(text).then(() => { setSaid('Copied. Paste it where you want to send it.') }, (error: unknown) => { setSaid(`Could not copy it: ${errorMessage(error, 'no reason was given')}`) })
  }
  const save = () => {
    saveDiagnostics().then((place) => { if (place !== null) setSaid(`Saved as ${place}`) }, (error: unknown) => { setSaid(`Could not save it: ${errorMessage(error, 'no reason was given')}`) })
  }

  return (
    <div className="mx-preport">
      <p className="mx-preport-problem"><strong>{problem.title}</strong><span>{problem.reason}</span><code>{problem.code}</code></p>
      {phase.kind === 'reading' && <p role="status" className="mx-preport-note">Reading the logs…</p>}
      {phase.kind === 'failed' && <p role="status" className="mx-preport-note">The logs could not be read: {phase.why}. You can still copy the problem itself.</p>}
      {phase.kind === 'ready' && (
        <>
          <ul className="mx-export-parts" aria-label="What the report holds">
            {phase.preview.parts.map((part) => (
              <li key={part.title} data-included={part.included}>
                <span aria-hidden="true">{part.included ? '✓' : '–'}</span>
                <span>{part.title}</span>
                <span className="mx-export-note">{part.note}</span>
              </li>
            ))}
          </ul>
          <details className="mx-export-text">
            <summary>Show the exact text</summary>
            <pre tabIndex={0} aria-label="The exact text of the report">{phase.preview.text}</pre>
          </details>
        </>
      )}
      <div className="mx-preport-foot">
        <span role="status" className="mx-preport-note">{said}</span>
        {onClose !== undefined && <Button variant="ghost" size="lg" onClick={onClose}>Close</Button>}
        {phase.kind === 'ready' && <Button variant="ghost" size="lg" onClick={save}>Save</Button>}
        <Button variant="primary" size="lg" disabled={phase.kind === 'reading'} onClick={copy}>Copy report</Button>
      </div>
    </div>
  )
}
