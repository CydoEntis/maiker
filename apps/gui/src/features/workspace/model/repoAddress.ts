

/** An address with a user name or password in it (`https://user:token@host/…`): it is never sent, the person is told. */
export function carriesCredentials(input: string): boolean {
  return /^[a-z][a-z0-9+.-]*:\/\/[^/\s]*@/i.test(input.trim())
}

export type CloneProblem = {
  kind: 'exists' | 'auth' | 'bad-address' | 'unreachable' | 'no-folder' | 'other'
  /** A plain sentence for the person. */
  message: string
  /** For `exists`: the folder that is already there, as the daemon named it. */
  folder?: string
}

const EXISTS = /^(.+) is already there$/s
const AUTH = /authentication failed|could not read (?:username|password)|terminal prompts disabled|permission denied \(publickey\)|could not read from remote repository|returned error: (?:401|403|404)|repository .*not found|invalid username or password/i
const UNREACHABLE = /could not resolve host|unable to access|network is unreachable|connection (?:timed out|refused)|timed out|stopped after/i
const BAD_ADDRESS = /not a git repository|does not appear to be a git repository|use an https|does not end in a repository name|no spaces or line breaks|does not start with a dash|give the address|too long to clone|unable to find remote helper/i
const NO_FOLDER = /^there is no folder/i

/**
 * What git or the daemon said when a clone failed, as a sentence for a person and what can be done. Their own words are
 * matched, not shown raw; a reason nothing here knows is shown as it came.
 */
export function explainCloneFailure(raw: string): CloneProblem {
  const said = raw.trim()
  const exists = EXISTS.exec(said)
  if (exists?.[1] !== undefined) {
    const folder = exists[1]
    const base = folder.split(/[\\/]/).filter(Boolean).at(-1) ?? folder
    return { kind: 'exists', message: `There is already a folder called ${base} there. Use it, or pick another folder.`, folder }
  }
  if (NO_FOLDER.test(said)) return { kind: 'no-folder', message: 'That folder does not exist. Pick another folder to clone into.' }
  if (BAD_ADDRESS.test(said)) return { kind: 'bad-address', message: 'That does not look like a repository link. Paste a github.com link, owner/name, or an https:// or ssh:// address.' }
  if (AUTH.test(said)) return { kind: 'auth', message: 'The repository was not found, or it is private and git on that machine has no sign-in for it. Sign in to GitHub in Open a project, or check the link.' }
  if (UNREACHABLE.test(said)) return { kind: 'unreachable', message: 'Could not reach the server. Check the connection and the link, then try again.' }
  return { kind: 'other', message: said === '' ? 'The repository was not cloned.' : said }
}
