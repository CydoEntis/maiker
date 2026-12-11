import { useState } from 'react'
import { ChevronRight } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { TypeTag } from '@/components/ui/tag'
import { fileTag } from '@/features/inspect/fileTag'
import type { PullFile, PullRequestDetail } from '@/api/pullRequests'
import { changeKind } from '@/features/inspect/changeKind'
import { PatchView } from '@/features/inspect/PatchView'
import '@/features/inspect/inspect.css'

/** The most lines of one file's diff drawn before the rest is asked for: each line is its own colouring. */
export const DIFF_LINES_FIRST = 600

const NO_DIFF: Readonly<Record<Exclude<PullFile['shown'], 'shown'>, string>> = {
  binary: 'Binary file; no diff to show.',
  'no-lines': 'No lines changed: the file was renamed or its mode changed.',
  'too-large': 'This diff is too large to show here. It is on GitHub.',
  missing: 'No diff was sent for this file. It is on GitHub.',
  unknown: 'This diff can’t be shown here. It is on GitHub.',
}

function FileDiff({ file }: { file: PullFile }) {
  const [whole, setWhole] = useState(false)
  if (file.shown !== 'shown') return <p className="mx-prv-quiet">{NO_DIFF[file.shown]}</p>
  const lines = file.patch.split('\n')
  const cut = !whole && lines.length > DIFF_LINES_FIRST
  return (
    <div className="mx-prv-diff">
      <PatchView patch={cut ? lines.slice(0, DIFF_LINES_FIRST).join('\n') : file.patch} path={file.path} />
      {cut && <Button type="button" variant="ghost" size="sm" onClick={() => { setWhole(true) }}>Show all {lines.length} lines</Button>}
    </div>
  )
}

/** One changed file: a row that opens its diff. Nothing of the diff is drawn until it is opened. */
function FileRow({ file }: { file: PullFile }) {
  const [open, setOpen] = useState(false)
  const kind = file.patch === '' ? null : changeKind(file.patch)
  const tag = fileTag(file.path)
  return (
    <li className="mx-prv-file">
      <button type="button" className="mx-prv-file-head" aria-expanded={open} onClick={() => { setOpen((current) => !current) }}>
        <ChevronRight className="mx-prv-caret" aria-hidden="true" />
        <span className="mx-files-tag" aria-hidden="true">{tag !== null && <TypeTag tag={tag} bare />}</span>
        <span className="mx-prv-file-path">{file.path}</span>
        {kind !== null && kind.letter !== 'M' && <span className="mx-prv-file-kind">{kind.word}</span>}
        <span className="mx-prv-add">+{file.additions}</span>
        <span className="mx-prv-del">−{file.deletions}</span>
      </button>
      {open && <FileDiff file={file} />}
    </li>
  )
}

/** The changed files of a pull request, each closed until it is picked, so a very large one costs nothing to open. */
export function PullFiles({ pull }: { pull: PullRequestDetail }) {
  const left = pull.filesTotal - pull.files.length
  return (
    <section className="mx-prv-section" aria-label="Changed files">
      <h3>Changed files <span>{pull.filesTotal}</span><span className="mx-prv-add">+{pull.additions}</span><span className="mx-prv-del">−{pull.deletions}</span></h3>
      {pull.diffProblem !== null && <p className="mx-prv-quiet" role="status">{pull.diffProblem}.</p>}
      <ul className="mx-prv-files">
        {pull.files.map((file) => <FileRow key={file.path} file={file} />)}
      </ul>
      {left > 0 && <p className="mx-prv-quiet">{left} more {left === 1 ? 'file is' : 'files are'} on GitHub.</p>}
    </section>
  )
}
