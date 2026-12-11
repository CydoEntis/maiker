import './bones.css'

/** One bar of a placeholder, swept by the same light as every other. */
export function Bone({ width, tall = false }: { width: string; tall?: boolean }) {
  return <span className={`mx-bone${tall ? ' is-tall' : ''}`} style={{ width }} />
}

/** Titles of differing lengths, so a column of rows reads as a list and not as stripes. */
const TITLES = ['82%', '64%', '74%', '52%', '88%', '68%', '58%', '78%']
/** More rows than the tallest window shows; the column cuts off the rest. */
const ROW_COUNT = 24
const ROWS = Array.from({ length: ROW_COUNT }, (_, index) => ({ id: index, width: TITLES[index % TITLES.length] ?? '70%' }))

/** A side panel list on its way: rows the size and shape of the real ones (a title, a line under it), filling the column. */
export function BoneRows({ label }: { label: string }) {
  return (
    <div className="mx-bones" role="status" aria-label={label}>
      {ROWS.map(({ id, width }) => (
        <div key={id} className="mx-bone-row">
          <span className="mx-bone-line"><Bone width={width} tall /><Bone width="44px" tall /></span>
          <Bone width="46%" />
        </div>
      ))}
    </div>
  )
}
