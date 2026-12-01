import * as React from "react"
import { namesItsCode, ProblemMachineContext, problemCode, recordProblem, reportProblem } from "@/lib/problems"
import { Button } from "./button"

/** Records an error once it is on screen; the same one drawn again is not a new one. */
function useShownProblem(shown: boolean, title: string, reason: string): void {
  const machine = React.useContext(ProblemMachineContext)
  React.useEffect(() => {
    if (shown) recordProblem({ title, reason, machine })
  }, [shown, title, reason, machine])
}

/** Opens the report about one error, and shows the error's code where its words do not. */
function ReportButton({ title, reason, large = false }: { title: string; reason: string; large?: boolean }) {
  const machine = React.useContext(ProblemMachineContext)
  const code = problemCode(title, reason)
  return (
    <Button variant="ghost" size={large ? "md" : "sm"} aria-label={`Report problem ${code}`} title="See a report about this problem, to copy or save" onClick={() => { reportProblem({ title, reason, machine }) }}>
      Report{!namesItsCode(`${title} ${reason}`) && <span className="mx-fb-code" aria-hidden="true">{code}</span>}
    </Button>
  )
}

export { ReportButton, useShownProblem }
