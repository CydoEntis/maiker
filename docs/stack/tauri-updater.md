# Tauri updater

> **Use for:** Letting the Maiker desktop GUI update itself from GitHub releases.
> **Requires:** Tauri 2
> **Fills:** SECURITY § supply chain, ENVIRONMENT § releases

## Rules
<!-- local: owner approved idle installs on 2026-11-04; the stack default was install on a click only -->

- Install an update only on a click, or when **Install updates when idle** is on (the default) and the
  app is idle: no agent working or waiting on an answer, no keyboard input for 5 minutes, and the window
  unfocused or minimized (`features/updates/idle.ts`). An install whose update the system asks permission for
  (`.deb`, `.rpm`, `.msi`) always waits for the click (`installsUnattended`): nobody is there to answer. The GUI checks on launch, hourly after that (never while an update is downloading or ready),
  and when asked in Settings › General › Updates; it offers the version and what changed, and the user chooses.
  When the service is newer than the app, the app cannot reconnect: the "Update Maiker to reconnect" card
  fetches the update itself, and idle installs stay on even though the service is unreachable.
  After the restart a toast and a What's new dialog say which version this is, and the local service is updated
  as part of the same update, once no agent is working, with no second question (UI › *Service a release behind*).
- Verify every update with the project's updater key. The public key is in `tauri.conf.json`; the
  private key lives only in the `TAURI_SIGNING_PRIVATE_KEY` repository secret and the owner's
  backup. Never commit it, print it, or put it in a fixture or log.
- An update replaces the GUI. After the restart the new GUI brings the shared daemon file up to its
  own release (ADR 0004) and leaves a running daemon alone: the old file is moved aside and goes on
  running with its sessions. A daemon that speaks another protocol is restarted only when the user
  says so on the "Restart Maiker to finish updating" card, or by itself when **Restart the service when
  idle** is on (the default, owner-approved 2026-11-24; a separate setting from the idle install; a store saved
  before the default changed reads as on) and the moment is quiet: the
  service counts no agent working or waiting, no visible session is working, needs the user or is
  starting, and nothing is starting from the window (`features/updates/serviceRestart.ts`). It runs the
  card's own restart, which restores the saved sessions, and retries every 10 seconds until quiet. Whether the
  service is behind is the real version mismatch, read on every launch and every minute, not the flag the app sets
  before its own restart, so any install route is covered. A service whose sessions are not saved is never restarted by
  itself. An update never ends an agent's turn.
- Settings › Updates & repair lets the person check, update or force-update the app, the service and each remote
  machine. The service's repair does not use the service's protocol: it replaces the shared daemon file, asks the old
  service to save and stop through the file's own `kill-server` (its process is ended only when that fails in 15 s),
  and starts the new one. Each restart says what it will do first; a forced one is an explicit confirm.
- A failed or offline check is quiet: no banner, only the line in Settings. A failed install says so
  and never claims the app is updated.
- Enable only the operations the GUI calls in its Tauri capability.

## Project-specific: updater

The GUI uses `@tauri-apps/plugin-updater` and `@tauri-apps/plugin-process` with
`tauri-plugin-updater` and `tauri-plugin-process` 2.x, desktop targets only. The capability allows
`updater:allow-check`, `updater:allow-download`, `updater:allow-install` and
`process:allow-restart`. The app downloads in the background and installs on restart (a click, or the idle rule above), which are two
commands, so the combined `updater:allow-download-and-install` does not cover it.

The app reads `https://github.com/CydoEntis/maiker/releases/latest/download/latest.json`. The release
workflow builds with `src-tauri/tauri.updater.conf.json` (which sets `createUpdaterArtifacts`) and
publishes the signed bundles and `latest.json` beside the installers:

| Platform | Update bundle |
| --- | --- |
| Windows x64 | `Maiker_<version>_x64-setup.exe` |
| Linux x64 | `Maiker_<version>_amd64.AppImage` |

An install made with the `.msi`, `.deb` or `.rpm` installer asks `latest.json` for its own kind first
(`windows-x86_64-msi`, `linux-x86_64-deb`, `linux-x86_64-rpm`) and updates with that installer. The
release adds each of those entries when the build signed that installer, and says so in its log when
one is missing; an install of that kind then has to be reinstalled to update.

Nothing is released for macOS, neither the desktop nor the terminal app: nobody used or tested it there,
and its build runners often never started, which held whole releases back. An older macOS
install gets no further updates.

While `apps/gui/RELEASE-HOLD` exists, a release leaves the desktop app out. The release workflow
builds no installers or update bundles and attaches the newest release's `latest.json` to the new
release unchanged. The app asks the newest release for that file, so desktop users go on being
offered the last version released with the desktop app, and the release notes say where its
installers are. The file says why the app is held; delete it to release the desktop app again.
Don't rebuild the release that manifest points at while the hold is on: its signatures are a copy,
and rebuilt bundles would no longer match them.

CI builds no installer: the release workflow does, and `test-build.yml` on demand, without `createUpdaterArtifacts` because it has no private key. On Windows
the installer runs in `passive` mode and closes the app while it installs.
