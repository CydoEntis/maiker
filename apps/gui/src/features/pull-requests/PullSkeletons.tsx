import { Bone, BoneRows } from '@/components/ui/bones'

/** Placeholders the size and shape of what is on its way, so the pane is full while GitHub answers. */
const PARAGRAPH = ['96%', '88%', '92%', '64%']
const CHECKS = ['34%', '28%', '40%', '24%', '31%']
const FILES = ['52%', '64%', '44%', '58%', '48%', '60%']

export function PullListSkeleton() {
  return <BoneRows label="Reading pull requests" />
}

export function PullPageSkeleton() {
  return (
    <div className="mx-pr-page-bones" role="status" aria-label="Reading the pull request">
      <div><Bone width="78%" tall /><Bone width="42%" /><Bone width="55%" /></div>
      <div><Bone width="110px" tall />{PARAGRAPH.map((width) => <Bone key={width} width={width} />)}</div>
      <div><Bone width="90px" tall />{CHECKS.map((width) => <Bone key={width} width={width} />)}</div>
      <div><Bone width="120px" tall />{FILES.map((width) => <span key={width} className="mx-pr-bone-file"><Bone width={width} /></span>)}</div>
    </div>
  )
}
