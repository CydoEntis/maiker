# Shortcuts

Every default shortcut of the terminal app, then the keys each screen has of its own. You can change any of them
in Settings › Keys or under `[keys.prefix]` in your config. The desktop app's keys are in
[The desktop app](#the-desktop-app).

## Default shortcuts

**Inside a pane only these keys are taken; everything else goes to the program**, including
`Ctrl+C`, `Ctrl+D`, `Ctrl+Z`, `Ctrl+L`, `Ctrl+R`, the arrows, `Tab` and `Esc`.

| Key | Action |
|---|---|
| `Ctrl+Space` | Key mode: the keys below until `Esc` (configurable as `prefix`) |
| `Ctrl+T` | New shell where you are, at once (the prefix then `t` where the terminal cannot send it) |
| `Ctrl+Tab` / `Ctrl+Shift+Tab` | Next / previous session of the sidebar |
| `Ctrl+K` | Search commands |
| `Ctrl+J` | Inbox |
| `Ctrl+Shift+F` | Find in the pane |
| `Alt+Down` / `Alt+Up` | Next / previous session |
| `F2` | Rename the selected session |
| `Alt+1`-`9` | Go to that session of the sidebar |

**`Ctrl+A` still opens key mode for one release**, so a muscle memory or a script keeps working.
It stops working when the prefix is set to another key on purpose or `Ctrl+A` is bound to something
else under `[keys.global]`. The keys follow the TUI redesign: `n` and `t` both start a shell at
once, `j` / `k` step through the sessions (`n` / `p` stepped through tabs, and there are no
tabs), `s` / `S` split right and down (they were `|` and `-`), `z` zooms the pane (undo close is
`Ctrl+Z`), `/` filters the sidebar (find in the pane is `Ctrl+Shift+F`), `u` is usage and cost
(Updates is in the release chip's menu), `k` (stop the agent) is `Ctrl+C`.

Press the prefix for key mode, then the key. Only `?`, `S` and `_` need Shift, and each key does one thing.

### Sessions

| Key | Action |
|---|---|
| `n` | New session: a shell where you are, at once (the same as `t`, `Alt+N` and `Ctrl+T`) |
| `t` | New shell where you are, at once |
| `j` / `k` | Next / previous session; key mode stays, so `j` `j` walks the list |
| `1`–`9` | Open that session of the sidebar |
| `r` | Rename the session |
| `/` | Filter the sidebar |
| `i` | Inbox: what needs you, then every session |
| `Enter` | Message the agent |
| `Ctrl+C` | Stop the agent |
| `Ctrl+Z` | Undo the last close (six seconds) |

### Panes

| Key | Action |
|---|---|
| `s` / `S` | Split right / down |
| `_` `\` | Split up / left (the new pane goes before the focused one) |
| `Tab` | Focus the next pane |
| `←` `↓` `↑` `→` | Move to the pane that way (left past the edge: the sidebar) |
| `z` | Zoom the pane: it fills the view until pressed again |
| `Ctrl+F` | Focus mode: zoom the pane and collapse the sidebar in one step; again puts both back as they were |
| `x` | Close what has the keys: the side panel (Files, Changes, Branch, a check) when it has them, else the focused pane, with an undo (a running agent asks for the same press again) |
| `m` | Move the pane: trade places with the next one of the view |
| `Ctrl`+arrows | Resize the pane |
| `Alt`+arrows | Swap the pane with the one that way |
| `PgUp` / `PgDn` | Scroll half a pane |
| `a` | Broadcast: what you type into the focused pane goes to every pane of the tab (the mode bar reads `BROADCAST · N PANES` in red); again stops it |

### Sidebar

| Key | Action |
|---|---|
| `b` | Hide the sidebar (again brings it back; so does its `»` chip) |
| `[` / `]` | Narrow / widen the sidebar |

### Tools

| Key | Action |
|---|---|
| `f` | Files |
| `c` | Changes |
| `g` | Branches (in the side panel; its first row switches branch) |
| `h` | History: what happened |
| `e` | References (in the side panel) |
| `Ctrl+P` | Pull requests: the project's open ones, in the side panel |
| `Ctrl+S` | Skills: the project's and your own, in the side panel |
| `o` | Find a file |
| `l` | Worktrees: new, clean up, all worktrees, merge, delete (a second step) |
| `y` | Copy mode: select text in the pane |

### Maiker

| Key | Action |
|---|---|
| `Space` | Search commands |
| `.` | Menu |
| `u` | Usage and cost: what each agent reported using, and the plan limits |
| `,` | Settings |
| `?` | Keys help |
| `w` | Machines: the computers reached over ssh; add one, or on one of yours `r` reconnect, `u` install or update maiker there, `e` edit, `x` remove |
| `Ctrl+V` | Paste the clipboard's image |
| `d` | In a pane on another machine: send a file from this computer (type or drop its path; again while it sends stops it) |
| `q` | Step away (agents keep running) |
| `Ctrl+R` | Reload the config |

**Search only** (`Ctrl+K`, then type): new tab, Updates, find in the pane, previous / next
command in history, send the prefix itself to the program, Status log, Recent
sessions…, Reset pane widths.

## The desktop app

The desktop app has one set of window keys, and they work with the keyboard in a terminal pane. On Windows and Linux it takes only Ctrl+Shift with a letter, Alt with an
arrow or a digit, Alt+Shift with `=` or `-`, F6, and Ctrl with `,` `.` `/` `=` `-` `` ` `` or Tab. It never takes a plain
Ctrl+letter, an Alt+letter, a Ctrl+Alt key or a key with Shift alone, so every key a shell or an agent reads reaches
it. On macOS the window uses ⌘. The table is `BINDINGS` in `apps/gui/src/features/workspace/model/shortcuts.ts`; the
shortcut sheet (`Ctrl+/`) and Settings › Hotkeys show it as it is on your computer.

| Action | Windows and Linux | macOS |
| --- | --- | --- |
| **Go to** | | |
| Command palette | `Ctrl+Shift+P` | `⌘K` |
| Next session | `Alt+↓` | `⌘⌥↓` |
| Previous session | `Alt+↑` | `⌘⌥↑` |
| Session 1 to 9 | `Alt+1` … `Alt+9` | `⌘1` … `⌘9` |
| Next session that needs you | `Ctrl+Shift+J` | `⌘J` |
| Focus the sidebar | `Ctrl+Shift+S` | `⌘⇧S` |
| Find in the pane or every session | `Ctrl+Shift+F` | `⌘F` |
| **Sessions** | | |
| New worktree | `Ctrl+Shift+N` | `⌘⇧N` |
| New terminal | `Ctrl+Shift+T` or ``Ctrl+Shift+` `` | `⌘T` or `⌘⇧T` |
| Close the session, or the focused split | `Ctrl+Shift+W` | `⌘W` |
| **Side panel** | | |
| Show or hide the side panel | `Ctrl+Shift+B` | `⌘B` |
| Show or hide the sidebar | `Ctrl+Shift+\` | `⌘\` |
| Show or hide the terminal | `` Ctrl+` `` | `` ⌃` `` |
| Files | `Ctrl+Shift+E` | `⌘⇧E` |
| Changes | `Ctrl+Shift+G` | `⌘⇧G` |
| Next side panel tab | `Ctrl+Tab` | `⌃Tab` |
| Previous side panel tab | `Ctrl+Shift+Tab` | `⌃⇧Tab` |
| **Terminal panes** | | |
| Split right | `Alt+Shift+=` | `⌘D` |
| Split down | `Alt+Shift+-` | `⌘⇧D` |
| Next pane | `F6` | `⌘]` |
| Previous pane | `Shift+F6` | `⌘[` |
| **App** | | |
| Settings | `Ctrl+,` | `⌘,` |
| Keyboard shortcuts | `Ctrl+/` | `⌘/` |
| Add a remote machine | `Ctrl+Shift+M` | `⌘⇧M` |
| Usage and cost | `Ctrl+Shift+U` | `⌘⇧U` |
| Focus mode | `Ctrl+.` | `⌘.` |
| Larger text | `Ctrl+=` | `⌘=` |
| Smaller text | `Ctrl+-` | `⌘-` |

Broadcast has no key; it is in the command palette. Fetch the repository has no key until you give it one in Settings.

The session keys follow the sidebar's rows in the order they are drawn. A symbol or a digit is read by where its key
sits, so on a layout that is not US the key to press is the one in the US position (the key left of `1` for `` ` ``),
and a numpad digit does not count. A letter is the letter your layout types.

**Where the keys stand down.** During onboarding, under a confirm dialog, in the Open a project palette and in
Settings no window key works (in Settings the Find key goes to its search). With the command palette or the shortcut
sheet open only that one's own key works.

**Keys that belong to one place** are not in the table and cannot be changed: `Esc` closes the topmost layer; `F2`
(rename) and `Shift+F10` (menu) on a focused sidebar row.

**Changing a key.** Settings › Hotkeys: **Change** on a row, then press the new keys (Esc cancels). **Reset** puts one
back, and **Reset all** puts them all back. A key another action already has is refused, and so is a reserved key, with
the reason:

- on Windows and Linux: a plain Ctrl+letter, an Alt+letter, any Ctrl+Alt key, a key with Shift alone or with no
  modifier (function keys apart), `Ctrl+Shift+C` and `V` (copy and paste in a terminal), `Ctrl+Shift+Z` (redo),
  `Ctrl+Shift+R`, `Q` and `I`, Ctrl+Shift with an arrow or an editing key, `F2`, `F5`, `F11`, `F12`, `Shift+F10`,
  and a numpad key;
- on macOS: a key without ⌘ (`` ⌃` `` and `⌃Tab` apart), a ⌃⌘ key, and `⌘C`, `V`, `X`, `A`, `Z`, `Q`, `H`, `⌘⇧Z`.

A key saved earlier that is reserved now, or that another action has, is dropped when the app starts, and its action
goes back to the key in the table.

## While you were away

| Keys | Action |
| --- | --- |
| 1–9 | Go to that agent's session |
| ↑ ↓, Enter | Pick a row, go to it |
| Esc, q | Close |

## Status log

The status log lists every status change with what set it and the reports Maiker ignored, newest first. It scrolls
with `↑` `↓` and `PgUp` `PgDn`; `Esc` closes it.

## How key mode works

The prefix is `Ctrl+Space`. Press it and you are in **key mode**: each key runs its action, and the
mode stays for the next, so a run of actions is one key each. `Esc`, the prefix again or a click go
back to the pane, where keys type into the program. So does an action that starts a pane for you to
type into: `t` and `n` a shell, `s` / `S` a split; the next key goes
to the new pane. An action that opens a popup or panel hands it the keys, and closing it returns to key
mode; `Enter` (message the agent) is one of those. The status bar along the bottom always says which
mode you are in: ` PANE ` (accent), the session and its folder, then `^space keys  alt+↓/alt+↑ sessions  ^space ? help` (a key that needs the leader is shown with it, since the bare key would be typed into the pane; the session keys need none);
in key mode ` KEYS ` (yellow) and `n new  s split  x close  tab pane  ? help  esc back`, each a click
that presses it, and a click on ` PANE ` starts key mode. While something other than the panes has the
keys (the sidebar, a popup, Files, …) the chip names it and its keys sit at the right with the way
out last, such as ` SIDEBAR ` … `↑↓ move  enter open  n new  esc back`, adding `shortcut mode waits`
when key mode comes back after. In key mode the focused pane's border is sky blue, and a key that does
nothing shows "Shortcut mode — Esc to type".
To send `Ctrl+Space` itself to the pane, search commands for "Send the leader key" or bind
`send-prefix` to a key. One overlay holds every key reference; it is not a second palette:

- **Key map** (the prefix, then a pause, with Settings › General › **Leader waits for next
  key** on; it is off by default): the keys by group, built from your real bindings. Pressing a key
  runs it.
- **Search commands** (`Ctrl+K`, `Space` after the prefix, `Tab` from the map, or typing a letter
  that is not a key): every command, including ones with no key, and your sessions. Matching is
  an in-order subsequence (`spld` finds Split down). With nothing typed it lists the commands you ran last.
  From three characters it also lists, under IN SESSIONS, a line each session printed that holds
  them; Enter goes to that line in copy mode.
- **Keys help** (`?` after the prefix, or the sidebar's menu → Keys): three columns, sessions, panes
  and window, each key as it is bound now; under them "Keys only work in key mode (Ctrl+Space).
  Everything else goes to the pane." `esc close` on its top border closes it.

Keys are drawn as keycaps in the key map and dialogs; the status bar and the keys help spell them
short (`^space`, `tab`, `esc`). On Windows, Caps Lock does not change shortcut meaning, and no default
but `?`, `S` and `_` needs Shift. The [README](../README.md#shortcuts) lists the defaults.

Mouse entry: the sidebar's ` menu ` chip; with the sidebar hidden, its ` » ` chip brings it back. Click
a row to run it; the wheel moves the selection. Close buttons dismiss overlays.

Keys below act inside the named screen, without the leader. Ordinary typing edits the
focused text field; Backspace removes a character. Keys sent to Claude, Codex, your shell
or another program follow that program's own help.

## Key overlay

| Keys | Action |
| --- | --- |
| A bound key (key map) | Run its command and close |
| Tab | Switch between the key map and the search |
| Any unbound letter (key map or keys help) | Start a search with it |
| Type, Backspace, Ctrl+U (search) | Edit the words; Backspace on an empty box returns to the map |
| Up, Down, Ctrl+P, Ctrl+N, PgUp, PgDn (search) | Choose a result |
| Enter (search) | Run the selected command |
| Esc | Close; no command runs while reading |

Every key is a leader key: there is no letter that acts by itself in the sidebar. `Ctrl+V` pastes an
image, `d` sends a file to the pane's machine, `Ctrl`+arrows resize, `Alt`+arrows swap panes. Your own
`[keys.prefix]` entries still load.

## Menu

| Keys | Action |
| --- | --- |
| The key shown beside a row | Run it (the same leader key works anywhere) |
| Up, Down, Enter | Choose and run a row |
| Esc | Close the Menu |

"Shell here" starts a shell at once where you are (the same as `t` and `n`). Start an agent by typing `claude` (or any other) in the shell: it starts in its own worktree
in a git project. Section headers (NEW, TOOLS, FIND, SIDEBAR) are not rows: the arrows skip them.

## Worktrees second step

| Keys | Action |
| --- | --- |
| n, s, m, d | New worktree, switch via Inbox, open Changes to merge, remove worktree |
| c, a | Clean up this project's worktrees; the Worktrees view of every machine (below) |
| Backspace, Esc | Return to the key map, or close |

## Worktrees view

Key mode `l` then `a`, or Search commands' **All worktrees, every machine…**. Every worktree each machine keeps in its
worktrees folder, by repository, open here or not.

| Keys | Action |
| --- | --- |
| Up / k, Down / j | Choose a worktree |
| Enter, c | Clean up its repository (the cleanup keys below); Esc there comes back here |
| m | Merge it into the branch its main checkout has out (asks first; this computer only) |
| r | Make its deleted folder again (this computer only) |
| Esc | Close |

## Sidebar keyboard focus

The sidebar takes navigation and `/`. No other letter acts from it: every action is the prefix
(`Ctrl+Space`) and its key, such as `t` new shell, `n` new session, `x` close, `.` Menu, `Enter`
message the agent. Any other key leaves the sidebar and types into the pane. The row's right-click
menu runs its items by letter while it is open.

| Keys | Action |
| --- | --- |
| Up / k, Down / j, Home, End | Browse the sessions, first, last; the active session stays selected |
| Right | Enter the selected session |
| `1`–`9` | Open that session |
| `d` | Show the selected session's details beside it (name, state, what it is doing, who started it, folder, branch, machine, agent and model, last active, why, helpers, context); it follows the cursor, `d` or Esc hides it |
| `h` | While the details are shown: open that session's status log |
| Space | Fold the helpers under the selected session, or bring them back; on a helper, fold the ones it sits among |
| `p` | The selected session's project menu: New terminal, New worktree, Open worktree…, Copy path, Rename project…, Colour…, Close project… |
| `g` | Group by project, by status, by machine, and round again |
| `s` | The next sort: by project, opened last first, A to Z, by machine; by status or machine, newest first, oldest first, A to Z |
| `/` | Filter the list: type to narrow it by name, project, process, machine or branch; Enter opens the match under the cursor, Esc clears the filter |
| Enter | Open the selected session; opening a sleeping session wakes it. On a session whose check failed, could not run, was overridden, went stale or is never run for its repo, open its evidence sheet instead; on one whose repo command waits for approval, open the approval |
| Menu key (`.` after the prefix), right-click | The session's menu |
| `+` on a machine heading | A shell on that machine at once |
| Click, `+`, right-click a project heading | Fold it; a shell in its folder at once; its project menu |
| `install` / `update` on a machine heading | Shown instead of `+` while the machine needs maiker installed or updated: runs it in a popup that asks first |
| Right-click a machine heading | Install or Update Maiker (when it needs it), New shell here, Open a folder…, Clone a repository…, Details…, Colour… (another machine), Reconnect, Machines… |
| Enter on a row of an agent a restart stopped | Types its resume command, then opens the session |
| Esc | Return keyboard focus to the active pane |

## Resume sessions

After a restart stopped agents mid-turn, one window lists every one of them, by project, all picked. It is
answered, never put off.

| Keys | Action |
| --- | --- |
| Up / k, Down / j, Home, End | Move between projects and sessions |
| Space | Tick or untick the session; on a project, all of it or none |
| Left / h, Right / l | Fold the project, or open it |
| `a` | Select all, or none |
| `w` | Always resume after a restart (`restore.resume_without_asking`) |
| Enter | Resume the picked ones; the rest close and wait in Recent sessions |
| Esc | Start fresh: every one closes and waits in Recent sessions |

## Bring in sessions

Search commands › *Bring in sessions…* (`bring-in-sessions`; no default key).

| Keys | Action |
| --- | --- |
| Up / k, Down / j, Home, End, Space, Left / h, Right / l, `a` | As in Resume sessions; Space on *Show older* shows the rest |
| Enter | Bring in the picked ones; with one running elsewhere, first asks whether to stop it there |
| Enter, in that question | Stop them there and bring them in |
| Esc | Not now (in the question: back to the list) |

## Machines dialog

Leader `w`, or a click on a remote machine's heading in the sidebar. These keys act inside the dialog, without the leader.

| Keys | Action |
| --- | --- |
| Type, Backspace | The machine to add, like `user@host` (the host list below it is `~/.ssh/config`); Enter connects |
| Up, Down | Walk from the input onto your machines, and back |
| `r` or Enter | On one of your machines: reconnect |
| `u` | Install or update maiker there (the bar says which) |
| `n`, `s` | Turn that machine's toasts, then its alert sounds, on or off. Both are off until you turn them on; the line under the chosen machine says where they stand |
| `c` | Turn copying to your clipboard from that machine off, or on (asked first: Enter allows, Esc keeps it off) |
| `i` | That machine's details (below) |
| `e` | Edit where it is |
| `x` or Delete | Remove it (Enter confirms, Esc keeps it) |
| Esc | Close |

## Machine details

`i` on a machine in Machines, or Details… on a machine heading's right-click menu.

| Keys | Action |
| --- | --- |
| `g` | Start GitHub's sign-in (`gh auth login`) in a new session on that machine |
| `a` | Add a folder rule: Tab between Folder, Name, Email and GitHub account (Left, Right pick the account); Enter previews the lines it writes, Enter again writes them, Esc goes back |
| Up, Down | Choose a folder rule |
| `x` or Delete | Remove the chosen rule Maiker wrote (Enter confirms, Esc keeps it) |
| `o`, `s`, `y` | This computer only: open the service log, save a copy of its end in Downloads (`maiker-log.txt`), copy its path |
| `r` | Read it all again |
| Esc | Close |

## Report problem

Search commands' **Report problem** (`report-problem`; no default key) reports the newest problem; Enter on a row of
Settings › Problems reports that one. The report is saved in Downloads as soon as it is built.

| Keys | Action |
| --- | --- |
| `c` | Copy the report's text |
| `o` | Open the saved file outside Maiker |
| Esc, Enter, `q` | Close |

## Usage and cost

| Keys | Action |
| --- | --- |
| Tab, Shift+Tab, Left, Right | Step through `now`, `today`, `7 days`, `30 days` |
| Up, Down | Choose a session |
| Enter | Go to the chosen session while it is open |
| `b` | On `30 days`: set the monthly budget (Settings › Agents, its amount ready to type) |
| Esc, `u`, `q` | Close |

## Text prompts and worktree picker

| Keys | Action |
| --- | --- |
| Type, Backspace | Edit text |
| Up / Shift+Tab / Ctrl+P, Down / Tab / Ctrl+N | Move through worktree-picker results (worktrees, then branches with none, offered as "add a worktree on …", then each branch a worktree has, offered as "new worktree off …": a new branch cut from it) |
| Ctrl+U in text prompts | Clear prompt text |
| Enter, Esc | Open the selected result / submit prompt, or cancel |
| y / Y / Enter in close-group or remove-worktree prompt | Confirm; f / F forces worktree removal when offered; other keys cancel |

## Clone a repository

Search commands' **Clone a repository…**, the Menu's NEW section, or a machine heading's right-click menu (that machine). The address has the keys first.

| Keys | Action |
| --- | --- |
| Type, paste, Backspace | Edit the line that has the keys (one line of a paste) |
| Tab, Shift+Tab, Down, Up | The next or previous line: address, your GitHub repositories, the folder it goes in |
| Up, Down in the repositories | Choose one |
| Enter in the repositories | Use its address, then go to the folder |
| Ctrl+O in the repositories | The next owner (your account, then its organisations) |
| Enter in the address or the folder | Clone |
| Esc, Enter or the Cancel button while it clones | Cancel the clone: its machine stops it and removes the folder it began, and the address stays to try again; a service too old to cancel (this computer's, or another machine's that has not stopped it after 20 s) is said in words and the clone goes on |
| Esc | Close; once a cancel was asked, a clone still running goes on and ends in a toast |

## Open a folder on another machine

Search commands' **Open a folder on a machine…** (a menu of this computer and each connected machine), or a machine heading's right-click **Open a folder…**. The keys are the folder picker's; paths are written with `/`.

## Specialist agents

Search commands' **Specialist agents…**, or the pane's right-click Project… menu.

| Keys | Action |
| --- | --- |
| Up / k, Down / j | Choose a file |
| Enter, Right | Read it |
| Up, Down, PgUp, PgDn, Space while reading | Scroll |
| Esc, Backspace, Left while reading | Back to the list |
| Esc, q | Close |

## New session

There is no dialog. Leader `n`, leader `t`, `Alt+N`, `Ctrl+T`, the ` n new session ` chip of an empty workspace and a machine's ` + ` chip all start a shell at once where you are (a machine's chip on that machine). Start an agent by typing `claude` (or any other) in the shell.

The desktop app's draft has its own keys: see [The desktop app](#the-desktop-app).

## A session wants to start helpers

Enter on its sidebar row (or a click on the `wants to start N helpers` line) opens the question.
No bare key answers from the sidebar.

| Keys | Action |
| --- | --- |
| 1 | Allow |
| 2 | Always in this project |
| 3 | No, do it alone |
| Esc | Later: the row keeps asking |

## Side panel

The panel on the right. The checks dock beside the panes; Files, Changes, Branches and
References open from a pane's ` files ` and ` changes ` chips (or their leader keys) as a panel that slides in from the pane's right edge
inside its box; the panes are not narrowed by it, and ` » ` or Esc closes it. The Inbox is a panel 62 columns wide
over the workspace from the sidebar's side; it has a fixed width.

| Keys | Action |
| --- | --- |
| [ , ] | Narrow or widen it by 4 columns (not for the Inbox, which is fixed; in Files, not while filtering or editing) |
| = | Back to its default width |
| Drag its left edge | Resize it (not the Inbox) |
| Click a pane | Type into that pane; the view stays open, unlit |
| Click the panel | Give the view the keys again |
| Tab, Shift+Tab | Files, Changes, Branch, References, Pull requests, Skills: the next or previous tab, for the same checkout (not while Files filters or edits, or Pull requests searches) |
| Click a tab | Switch to it |

## Pull requests

Leader `Ctrl+P`, the Menu's TOOLS, a pane's Project menu, or Search commands. The project's open pull requests, as
the pane's own machine reads them with `gh`; what needs you comes first.

| Keys | Action |
| --- | --- |
| Up / k, Down / j, PgUp, PgDn, Home, End | Choose one |
| `/` | Search by number, title, author or branch: type, Enter keeps the words, Esc clears them |
| Enter, Right, double-click | Read it: where it stands, checks, description, comments and reviews, then the diffs |
| `r` | Ask GitHub again |
| `o`, `y` | Open it on GitHub, copy its address |
| Esc | Close |

While reading one: Up, Down, PgUp, PgDn, Space, Home, End scroll; `f` goes to the changed files; `o` and `y` as in the
list; `r` reads it again; Esc, Backspace or Left goes back to the list.

## Skills

Leader `Ctrl+S`, a pane's Project menu, Tab from another side panel tab, or Search commands (the Menu has no room for it at 80×24). The Claude Code and Codex skills of
the project, then your own; this computer's sessions only.

| Keys | Action |
| --- | --- |
| Up / k, Down / j, PgUp, PgDn, Home, End | Choose one |
| Enter, Right, double-click | Read its `SKILL.md` (Up, Down, PgUp, PgDn, Space scroll; Esc, Backspace or Left goes back) |
| `d`, Delete | Remove it: asks first, where `d` removes and Enter or Esc keeps it |
| `r` | Read the list again |
| Esc | Close |

## Inbox

| Keys | Action |
| --- | --- |
| Type, Backspace | Filter by project or session (the search row shows once you type) |
| Up, Down, PgUp, PgDn | Choose a row |
| Enter | The selected item's first button: Reply (a question), Read the command (a check waiting for approval), Output (a failed or could-not-run check), Re-run (a stale pass); an item with no buttons opens its session, as does a search result |
| o | Open the selected item's session; empty search |
| 1–9 | Answer selected agent question when search is empty |
| y, a, n | On a question: yes once, yes for the session, no, sent to that session's terminal as typed; empty search |
| c | Clear the finished and exited cards (each session stays); empty search |
| m | Follow-up to selected asking/finished agent when search is empty; on a failed check, the message with the failure written in (sent only on Enter) |
| d, M, x | Finished worktree: the turn it finished (its changes, between its snapshots), ask to merge, ask to discard; empty search |
| d, m, k | Shared-file warning: diff, message its agent, dismiss; empty search |
| r, O, u, , | The selected item's check: run it again, override it (asks first), undo an override, its settings; only where they apply, else typed; empty search |
| Click a button | The key it shows |
| Delete | Mark selected finished session, exited session or unrun check, seen |
| Enter, Esc in confirmation | Confirm action, or cancel |
| Esc | Close Inbox |

## Follow-up and status evidence

| Keys | Action |
| --- | --- |
| Enter | Send follow-up, or queue while working; on an empty box it only closes |
| Ctrl+Enter | Send immediately, including while agent is working |
| Shift+Enter, Alt+Enter | Insert a newline |
| Ctrl+U | Clear the message |
| Esc | Close the box and keep the draft for that session until it is sent or cleared |
| i, Esc in evidence | Close status explanation; other keys close it and perform their normal action |
| Enter, r, O in a check's evidence | Open its evidence sheet, run it again, override it (asks first); only the keys the popover shows act |

## Files tree and preview

| Keys | Action |
| --- | --- |
| Up / k, Down / j, Home, End | Choose file |
| Right / l, Left / h, Enter on directory | Expand, collapse / parent, toggle directory |
| Enter on file | Insert quoted path into agent prompt and close Files |
| r, / | Toggle recent/tree, filter paths; Enter ends filtering, Esc clears filter |
| e, i, o, y | External editor, edit in preview, open outside, copy path |
| m on a markdown file | Show it as text or drawn (drawn is the default) |
| PgUp, PgDn, Shift+Up, Shift+Down | Scroll preview pages or individual lines |
| Right / l on file | Focus preview; arrows / j / k scroll, Space pages down, g / G or Home / End go to ends |
| Left / h / Esc in preview, or click ‹ | Return to tree (on a narrow panel the file takes the whole panel) |
| Paste (terminal) | While filtering: its first line into the filter; otherwise kept from the pane (Esc closes Files, or click a pane to paste there) |
| Drag or double-click over the file, then Ctrl+C | Select its text (a word on double-click) and copy it; `y` still copies the path |
| Click the selected file, or double-click a file, on a narrow panel | Open it in the panel |
| f, Esc in tree | Close Files |

For a pane on another machine, that machine lists each folder as you open it and reads and saves its Markdown documents (the editor's keys are the same); any other file shows only its name and path, Enter still puts its path in the prompt, and `e`, `o` and `r` say they are this computer's.

## Built-in file editor

| Keys | Action |
| --- | --- |
| Arrows, Home, End, PgUp, PgDn | Move cursor or page |
| Shift + those keys, Ctrl+A | Select as the cursor moves; select the whole file |
| Drag, click, double-click | Select with the mouse; move the cursor (Shift+click extends); select a word |
| Enter, Tab, Delete, Backspace | Newline, four spaces, delete forward, delete backward; typing or deleting replaces a selection |
| Ctrl+C, Ctrl+X | Copy, cut the selection (with nothing selected: the cursor's line) |
| Ctrl+V, the terminal's own paste | Paste text at the cursor, replacing a selection; never an image, never into the pane |
| Ctrl+Z, Ctrl+Y | Undo (a run of typing or deleting is one step), redo |
| Click Save, Copy, Paste, Undo, Done | The action row's buttons while editing: Ctrl+S, Ctrl+C, Ctrl+V, Ctrl+Z, Esc |
| Ctrl+S | Save; repeat to overwrite a file that changed on disk after warning |
| Esc | Exit editor; repeat to discard unsaved changes after warning |

## Find file and search code

| Keys | Action |
| --- | --- |
| Type, Backspace, Tab, Shift+Tab | Edit search; switch Files / Search code tab |
| Up, Down, PgUp, PgDn | Choose result |
| Enter, Ctrl+E, Ctrl+Y | Put path/line into prompt, open in editor, copy path |
| Esc | Close search |

## Find in every session

Search commands → **Find in every session**.

| Keys | Action |
| --- | --- |
| Type, Backspace, Ctrl+U | Edit the words (three or more search) |
| Up, Down, PgUp, PgDn | Choose a line |
| Enter | Go to the session, in copy mode at that line (`n` / `N` next and previous match) |
| Esc | Close |

## Changes and shared-file diffs

| Keys | Action |
| --- | --- |
| Up / k, Down / j | Previous or next changed file |
| PgUp, PgDn, Space | Read diff; Space pages down |
| v | Draw the diff old beside new, or unified again; kept for next time (a panel under 70 columns stays unified: `]` widens it) |
| a | Show only what the agent's last finished turn changed (between the snapshots around it; nothing is ticked, committed or discarded there), or all changes again |
| R | While that turn shows: rewind the checkout to before it. It lists the files that change back and asks first (Enter says yes); the agent is told its files were rewound, and **Snapshots…** has what was there, to take it back. Refused while an agent works in the checkout |
| x, e, r | Mark reviewed, open editor, return to agent |
| t | Tick the file for the next commit (none ticked: the commit takes every change) |
| g | Tick every file in the chosen file's folder, or untick them all when all are ticked (or click the folder's box) |
| z | Ask to discard the chosen file's changes: an edited or deleted file goes back to the last commit, a new one is deleted (y or Enter says yes) |
| c | Write the commit message (Enter commits the ticked files, or all; Esc cancels) |
| p | Ask to push and open a pull request (y or Enter says yes) |
| f, u, P | Fetch, pull (fast-forward only), push |
| l or → | The diff takes the keys: ↑↓ / j k move the line cursor, Enter comments on the line, h, ← or Esc back to the files |
| s | Hand the comments to the agent's message box (Enter there sends them) |
| M | Ask to squash-merge the branch's pull request with `gh` (queued to merge when its checks pass; now if the repository doesn't allow that) |
| m, d | Linked worktree: ask to merge, ask to discard |
| Enter / y in confirmation | Confirm the requested action; other keys cancel |
| Up, Down, PgUp, PgDn in shared-file diffs | Scroll both checkout diffs together |
| m, M, k in shared-file diffs | Message first agent, message second agent, dismiss warning |
| Esc | Close Changes or shared-file diffs |

On a pane of another machine Changes reads and commits through that machine: c, t, g, z, v, a, R, p, f, u, P, x,
l and s work as here; m, M, d and e are local-only.

## Check evidence sheet

| Keys | Action |
| --- | --- |
| Up, Down, PgUp, PgDn | Scroll the output; the first press leaves the tail that fits |
| f | Show all the output, or return to the tail |
| r | Run the check again (queued while the agent is working) |
| O | Override a failed check: opens a confirm with an optional reason |
| u | Undo an override: the check reads as failed again |
| m | A failed check: the agent's message box with its command, exit code and last 40 lines written in; sent only on Enter |
| o | Go to the session |
| i | Why it reads as it does (the evidence popover) |
| , | The project's check (`PROJECT · <name>`) |
| Tab, Shift+Tab | Several checkpoints: the next or previous one |
| Esc | Close the sheet |

## Check modals

| Keys | Action |
| --- | --- |
| Type, paste, Backspace, Ctrl+U in Override | Write the reason, delete, clear it |
| Enter in Override | Override; O also overrides while no reason is typed (after that it is a letter) |
| Esc in Override | Cancel |
| 1 in the approval | Run the repo's command once; it asks again next turn |
| 2, then 2 again, in the approval | Always for this exact command; the first 2 (or click) only arms it |
| 3 in the approval | Never for this repo; the evidence sheet opens |
| Esc in the approval | Not now: the item stays in the Inbox |
| Enter, y, Space in the approval | Nothing: a toast says to choose 1, 2 or 3 |
| Up, Down in `PROJECT · <name>` | Choose the Command, Timeout or CHECKPOINTS row |
| Enter or typing on Command | Edit the command (your checkpoints only); Enter ends editing |
| Left, Right on Timeout or CHECKPOINTS | Step the timeout; switch checkpoint |
| Ctrl+S | Save the shown checkpoint |
| r | Run it now (queued while the agent is working) |
| Delete | Remove your checkpoint; forget your choice for a repo's |
| Esc | Close and drop the draft |

## Branch view

Leader + `g` opens it for the session you're on; the branch switcher is its first row. In
`[keys.prefix]` its action is `branch` (`switch-branch` still loads). It has the keys while open; closing it returns to shortcut mode.

| Keys | Action |
| --- | --- |
| Up / k, Down / j | Choose a row: Switch branch…, or a snapshot |
| Enter on Switch branch… | Open the branch switcher |
| Enter on a snapshot | Restore it (asks first; refused while the agent works) |
| f | Fetch from the remote (`git fetch --prune`) |
| p | Pull, only when it is a fast-forward (`git pull --ff-only`); otherwise git's refusal is shown |
| P | Push the branch; the first push sets its upstream on `origin` |
| g, Esc | Close it |

Fetch, pull and push run for a checkout on this computer only, and never ask for a password on the terminal: a remote that needs one reports the error.

## References view

Leader + `e` opens the project's references (`.maiker/references/` at the repo's main checkout).
In `[keys.prefix]` its action is `references`. It has the keys while open.

| Keys | Action |
| --- | --- |
| Up / k, Down / j, PgUp, PgDn, Home, End | Choose a reference |
| Enter, o | Open it in the system viewer |
| p, Ctrl+V | Add the clipboard image as a screenshot |
| Drop a file on the terminal | Add it (the terminal pastes its path) |
| n | Add a file: type or paste its path, then Enter |
| d, Delete | Remove it (asks first) |
| y | Copy its absolute path |
| e, Esc | Close it |

## Branches and worktree cleanup

| Keys | Action |
| --- | --- |
| Type, Backspace, Up, Down, PgUp, PgDn, Enter | Branches: filter, choose branch/create option, continue |
| Ctrl+D | Delete the local branch under the cursor (only if git calls it merged) |
| Ctrl+R | Rename the branch under the cursor to what is typed in the filter |
| `#123` in the filter | Check out pull request 123's branch with `gh pr checkout` (needs the GitHub CLI) |
| Up, Down, 1–4, Enter | Choose how branch switching handles uncommitted changes |
| y in discard confirmation | Confirm discarding changes; other keys go back |
| Enter in commit text | Commit changes and switch branch |
| Up / k, Down / j, Space | Cleanup: choose row, toggle removal |
| a, n, Enter in cleanup | Select safe unused worktrees, clear selection, review removal confirmation |
| Esc | Go back from branch step, or close branches/cleanup |

## Settings and themes

| Keys | Action |
| --- | --- |
| Tab, Shift+Tab, Up / k, Down / j | Change settings category; choose row |
| Left / h, Right / l, Enter, Space | Change value; Enter edits text or captures binding; theme opens browser |
| o | Open configuration file outside Maiker |
| / | Search every page; type to filter the rows, Enter or Down goes into the results, Esc empties the search |
| u | Check for updates now |
| R | Restart the daemon after an update (when the Restart now button shows) |
| Enter on an Agents › ACCOUNTS row | Install (shows the command; Enter again runs it), sign in, or sign out (Enter again confirms); Esc takes a question back |
| Enter, c, y, Esc while an agent signs in | Open the sign-in link, copy the code, copy the link, cancel the sign-in |
| Enter, x on the Problems page | Report the chosen problem; clear the list |
| Keys on the Check page | As in `PROJECT · <name>` (see Check modals); Tab, Esc and o stay Settings' |
| Enter, Esc when editing | Save field / cancel; when capturing press the new key or Esc |
| Type, Backspace, Ctrl+U in themes | Filter themes, clear filter |
| Up, Down, PgUp, PgDn, Home, End in themes | Preview themes |
| Enter, Esc in themes | Save theme, or return without saving |
| Up, Down, wheel, Home / PgUp, End / PgDn in working spinners | Preview styles; go to first/last choice |
| Enter, Esc in working spinners | Apply preset / edit Custom; return without applying |
| Left, Right, Home, End, Backspace, Delete, Ctrl+U in custom frames | Edit cursor position, delete, or clear |
| Paste, Enter, Esc in custom frames | Insert frames, save, or cancel editing |
| Esc in settings | Close Settings |

## Copy mode

Leader + `y` (or search commands, leader then `Space`, as **Select text**) opens it.

| Keys | Action |
| --- | --- |
| Arrows / h j k l, w, b | Move cursor, next word, previous word |
| Home / 0, ^, End / $ | Line start, first nonblank character, line end |
| g, G, H, M, L | History start, history end, viewport top, middle, bottom |
| Ctrl+U / Ctrl+D, Ctrl+B / Ctrl+F, PgUp / PgDn | Half-page or full-page scroll |
| Ctrl+Y, Ctrl+E | Scroll one line up or down |
| v / Space, V | Toggle character selection, toggle line selection |
| y / Enter with selection | Copy selection and leave |
| y / Y without selection | Copy current line; Enter without selection leaves without copying |
| /, ?, n, N | Search forward, backward, next match, previous match |
| Enter, Esc in search | Apply search, or cancel search entry |
| Tab, Shift+Tab | Keep selection and move to next/previous split pane; y copies collected selections |
| Esc, q, Ctrl+C | Esc clears selection first, then exits; q or Ctrl+C exits |

## Terminal scrolling and mouse

Scrolled up, a pane shows **↓ Back to bottom** at its bottom right (with how many lines up,
in Maiker's own history); a click goes back to the newest output. An agent that scrolls itself
(a full-screen one, which the wheel pages) shows it too, and the click pages it back down as
far as the wheel paged it up; typing to the agent clears it, since the agent scrolls to its
prompt itself.

Under 110 columns the sessions collapse by themselves into a 10-column column of status glyphs
and initials (click a row to focus it, `»` or the `…` row to expand); with the column focused,
`↑` `↓`, `←` `→` and `1`-`9` switch sessions. Leader `b` hides the sessions completely and brings
them back ("Collapse sidebar" in the Menu; "Hide sidebar" in search commands does the same).
Leader `z` is Zoom, not a sidebar key.

| Keys | Action |
| --- | --- |
| PageUp, PageDown at a prompt | Scroll history; full-screen programs keep these keys |
| Shift+PageUp, Shift+PageDown, Ctrl+Shift+Up, Ctrl+Shift+Down | Scroll half-pages or individual lines outside full-screen mode |
| Shift with mouse | Keep selection/scrolling in Maiker when program captures the mouse |
| Ctrl+click | Open a path or link |
| Shift+right-click | Maiker menu even when program handles right-click |
| Double-click, drag | Copy word/path/link, select and copy text |
| Drag a pane's title onto another pane | Swap the two (Esc, or letting go outside the panes, cancels) |

## Menus, history, splash and confirmations

| Keys | Action |
| --- | --- |
| Up / k, Down / j, Enter, shown letters | Choose or run a context-menu item; Delete asks to close where offered |
| 1–9 in numbered menu | Choose numbered option, such as an agent or snapshot |
| Up, Down, Enter, c, Esc in history | Choose event, go to its session, clear events, close history |
| Up / Left / k / Shift+Tab, Down / Right / j / Tab in splash | Choose splash action |
| r, n, o, comma, ? in splash | Resume if available, new session, open a project, Settings, All keys |
| Enter / y / shown confirm key | Confirm action; closing panes also accepts x or Delete |
| Esc / n / q in standard confirmation | Cancel action |
| Tab in folder picker | Complete current directory; arrows choose; Enter opens; Esc goes back; a typed name no folder has is the last row, and Enter on it makes that folder and goes into it |
