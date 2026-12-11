import { useState } from 'react'
import type { ImportableChat } from '@/api/daemon'
import { useImportableSessions } from '../model/importSessions'
import { nowSeconds } from '../model/newChatHost'
import { ImportSessionsDialog } from './ImportSessionsDialog'

/** Bring in sessions, reading the list once as it opens. */
export function ImportSessions({ home, locked, onImport, onCancel }: { home: string; locked: boolean; onImport: (sessions: readonly ImportableChat[]) => void; onCancel: () => void }) {
  const read = useImportableSessions()
  const [now] = useState(nowSeconds)
  return <ImportSessionsDialog read={read} now={now} home={home} locked={locked} onImport={onImport} onCancel={onCancel} />
}
