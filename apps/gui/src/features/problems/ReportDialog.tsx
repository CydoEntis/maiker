import { Dialog, DialogContent, DialogDescription, DialogHeader, DialogTitle } from '@/components/ui/dialog'
import { closeReport, useReporting } from '@/lib/problems'
import { ReportContents } from './ReportContents'

/** The report any error's Report opens. Drawn once, by the window. */
export function ReportDialog() {
  const problem = useReporting()
  if (problem === null) return null
  return (
    <Dialog open onOpenChange={(next) => { if (!next) closeReport() }}>
      <DialogContent className="sm:max-w-[560px]">
        <DialogHeader>
          <DialogTitle>Report problem</DialogTitle>
          <DialogDescription>Nothing is sent. Your sessions, files and passwords are left out; look it over, then copy or save it to send yourself.</DialogDescription>
        </DialogHeader>
        <ReportContents key={problem.id} problem={problem} onClose={closeReport} />
      </DialogContent>
    </Dialog>
  )
}
