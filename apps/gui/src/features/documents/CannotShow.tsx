/** What the daemon says for a file it will not hand over (`daemon/git.rs`), and what the window says for it. */
const REFUSALS = [
  { said: 'too large to preview', title: 'This file is too big to show', why: 'Maiker shows files up to 2 MB.' },
  { said: 'not UTF-8 text', title: 'This file isn’t text', why: 'Maiker can only show text files.' },
]

type Props = { error: string; onRetry: () => void; /** Absent for a file on another machine. */ onReveal?: (() => void) | undefined; onCopyPath?: (() => void) | undefined }

/** Fills the viewer when a file cannot be shown: what is wrong, and what can be done with the file instead. */
export function CannotShow({ error, onRetry, onReveal, onCopyPath }: Props) {
  // Reading a refused file again gets the same refusal, so only another failure offers Retry.
  const refusal = REFUSALS.find((one) => error.includes(one.said))
  return (
    <div className="mx-docview-cannot" role="alert">
      <strong>{refusal?.title ?? 'Couldn’t open this file'}</strong>
      <p>{refusal?.why ?? error}</p>
      <div>
        {refusal === undefined && <button type="button" className="mx-text-button" onClick={onRetry}>Retry</button>}
        {onReveal !== undefined && <button type="button" className="mx-text-button" onClick={onReveal}>Show in file manager</button>}
        {onCopyPath !== undefined && <button type="button" className="mx-text-button" onClick={onCopyPath}>Copy path</button>}
      </div>
    </div>
  )
}
