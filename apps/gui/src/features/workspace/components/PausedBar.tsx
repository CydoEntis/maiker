import { PauseMark } from './PauseMark'

/** Floats over the bottom of a paused session's last output: bring this one back, or open the list when there are more. */
export function PausedBar({ onResume, all }: { onResume: () => void; all?: { count: number; show: () => void } | undefined }) {
  return (
    <div className="mx-paused-bar">
      <PauseMark />
      <span>Paused</span>
      {all !== undefined && all.count > 1 && <button type="button" className="mx-paused-all" onClick={all.show}>{`See all ${String(all.count)}`}</button>}
      <button type="button" className="mx-paused-go" onClick={onResume}>Resume</button>
    </div>
  )
}
