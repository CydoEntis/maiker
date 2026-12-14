/** What the host says when the window has no line to the service: while it is still dialling, and while the service is away. */
const NOT_CONNECTED = 'not connected to the daemon'

/** Whether a failure's only reason is that the window has no line to the service. */
export function saysNotConnected(message: string): boolean {
  return message.includes(NOT_CONNECTED)
}

/** What the service answers for a pane it no longer holds: a restart ended it, or it was closed from another window. */
const PANE_GONE = 'that terminal is not running'

/** Whether a failure's only reason is that the pane it asked for is gone, which the session's own "ended" notice already says. */
export function saysPaneGone(message: string): boolean {
  return message.toLowerCase().includes(PANE_GONE)
}
