import * as React from "react"
import { Bug } from "lucide-react"
import { ProblemMachineContext, problemCode, recordProblem, reportProblem } from "@/lib/problems"
import { Button } from "./button"

/** Records an error once it is on screen; the same one drawn again is not a new one. */
function useShownProblem(shown: boolean, title: string, reason: string): void {
  const machine = React.useContext(ProblemMachineContext)
  React.useEffect(() => {
    if (shown) recordProblem({ title, reason, machine })
  }, [shown, title, reason, machine])
}

/** Opens the report about one error: a bug mark and the word Report. The code is in the name and tooltip, and in Settings › Updates & help, never beside the button. */
function ReportButton({ title, reason, large = false }: { title: string; reason: string; large?: boolean }) {
  const machine = React.useContext(ProblemMachineContext)
  const code = problemCode(title, reason)
  return (
    <Button variant="ghost" size={large ? "md" : "sm"} aria-label={`Report problem ${code}`} title="See a report about this problem, to copy or save" onClick={() => { reportProblem({ title, reason, machine }) }}>
      <Bug size={13} aria-hidden="true" />
      Report
    </Button>
  )
}

export { ReportButton, useShownProblem }
