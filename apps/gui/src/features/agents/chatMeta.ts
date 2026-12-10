
/** The modes Claude cycles through with Shift+Tab, in the order the dropdown lists them. Bypass is there only when Claude was started allowing it. */
export const PICKABLE_MODES: readonly string[] = ['default', 'acceptEdits', 'plan', 'auto', 'bypassPermissions']

/** A mode that asks about nothing: the header marks it, so it is never a quiet default. */
export const BYPASS_MODE = 'bypassPermissions'

/** The Codex mode with no sandbox and no questions. */
export const CODEX_FULL_MODE = 'codexFullAccess'

/** The modes a Codex chat can start in. Codex has no key that cycles them, so they are picked before it starts. */
export const CODEX_START_MODES: readonly string[] = ['codexReadOnly', 'codexAuto', CODEX_FULL_MODE]

// "claude-sonnet-5-5" and "claude-opus-4-1-20250805" are named by family and version.
const VERSIONED_MODEL = /^(?:claude-)?([a-z]+)-(\d+)-(\d+)(?:-\d{8})?$/
const CLAUDE_PREFIX = /^claude-/

export function modelLabel(model: string | null): string | null {
  if (model === null) return null
  const parts = VERSIONED_MODEL.exec(model)
  return parts === null ? model.replace(CLAUDE_PREFIX, '') : `${parts[1] ?? ''} ${parts[2] ?? ''}.${parts[3] ?? ''}`
}
