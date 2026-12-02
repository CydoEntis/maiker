# Desktop GUI performance: audit and plan (2026-11-03)

Why the desktop app lags with a single session, what each cause costs, and what to change, in
order. Numbers come from running the real production build inside the same WebKitGTK engine the
Linux app uses (2.52.6), plus Chromium for function-level profiles. The harness is in
`apps/gui/scripts/perf/`; the raw tables are `results-*.txt` beside it.

## Summary

The daemon is nearly idle with one session (under 1% of a core). The web view's main thread is
not: a session that is merely marked *working*, with no output at all, costs **58%** of a core in
WebKitGTK, and a streaming session **94%**. Almost all of it is drawing, not logic:

| What the web view is doing | WebKitGTK main thread |
| --- | --- |
| 1 idle shell | 2% |
| 1 session *working*, silent | **58%** |
| same, with ~20 KB/s of agent-style output | **94%** (frame rate halves) |
| 4 sessions listed, 1 streaming | **97%** |

From the 58% baseline, switching one thing off at a time:

| Change | Main thread |
| --- | --- |
| all CSS animations off | 25% |
| only the *working* sweep off | 26% |
| only the 80 ms spinner clock off | 46% |
| all timers off | 43% |
| animations off + timers off | **1.7%** |
| stop the 1.5 s session poll | 64% (no change) |
| stop the 1 s clock | 62% (no change) |
| box-shadows off | 40% |
| gradients off | 48% |

So two things explain a quiet working session: always-on CSS animations, and a spinner that is
driven through React 12.5 times a second. Output rendering is the third, separate problem.

## Root causes, ranked by measured cost

### 1. Infinite CSS animations on working and waiting sessions (about 32 points per working session; stacks)

- `apps/gui/src/features/workspace/workspace.css:502-505`: `.mx-fx-working::after`, `.mx-fx-needs::after`, `.mx-fx-done::after` move a 250%-wide gradient layer forever (`v14sweep`, `v14breathe`).
- `workspace.css:244` `.mx-badge.is-needs` and `:754` `.mx-inbox-count.is-needs` animate `box-shadow` forever (`v7pulse`); `:1005` `.mx-upd-dot` too.
- `workspace.css:483` the Settings preview chip loops the sweep.

The sweep was rewritten earlier to animate `transform`/`opacity`, which is cheap in Chromium (1-2
points) but **not** here: this WebKitGTK paints in software, and every frame repaints a glass card
with shadows and a gradient. The animation runs on every working row and tab, so it grows with the
number of sessions.

**Change:** no infinite animation for a session that is just working or waiting. Show a one-shot
sweep when status *changes* (that is the signal that matters) and let it settle. Never animate
`box-shadow`; pulse with a `transform: scale` on a pseudo-element if a pulse is wanted, and only for
a few seconds. Keep the Settings › Motion switches, but their default on Glass should be "on
change", not "always". Expected: 58% to about 25%.

### 2. The spinner clock drives React 12.5 times a second (about 12-15 points)

- `apps/gui/src/lib/spinner-clock.ts:34`: `setInterval(tick, 80)`.
- `features/workspace/components/glyphs.tsx:11` and `components/StatusMark.tsx:17` read it through
  `useSyncExternalStore`, so every mounted spinner forces a synchronous React commit each tick.
  One working session mounts at least three (sidebar row, tab, pane badge; rail and tray too).
- Each tick swaps a braille glyph in `.mx-spin` inside a flex row, which re-lays-out the row and
  repaints the card.

**Change:** keep the frames but do not go through React. One shared clock updates a text node per
spinner by ref (`element.textContent = frame`), at 150-200 ms instead of 80 ms, and stops while the
window is not focused or the document is hidden. Give `.mx-spin` a fixed `inline-size` (`1ch` or
`2ch`) and `contain: strict` so a frame change cannot re-layout the row. Expected: a further 12-15
points.

Items 1 and 2 together take a quiet working session from 58% to low single digits in the
measurement (animations off + timers off = 1.7%).

### 3. Terminal output is rendered with xterm's DOM renderer (saturates WebKit while streaming)

- `apps/gui/package.json` has `@xterm/xterm`, `addon-fit` and `addon-search` only; `TerminalView.tsx:175-176` loads exactly those. xterm 6 has no canvas addon, so every changed row is rebuilt as `<span>`s.
- Hot functions (Chromium, streaming): `replaceChildren` 282 ms/20 s, GC 152, xterm `createRow` 138, `createElement` 40, `WidthCache.get` 32. 80 style recalcs and 33 layouts per second. All app code (React, zod, react-query) together: under 60 ms per 20 s.
- xterm's `scrollableElement.ts:583` resets a 500 ms scrollbar-hide timer **217 times a second** while output scrolls (once per line).
- The terminal paints over a translucent gradient with big shadows: `.mx-pane` (`workspace.css:341-349`) and `allowTransparency: true` with a transparent xterm background (`TerminalView.tsx:181`, `theme/themes.ts:209`), so each row repaint blends through the card.

**Change:** add `@xterm/addon-webgl`, load it after `open()`, fall back to the DOM renderer on
`onContextLoss` or when `getContext('webgl2')` is null. Whether WebGL works on the Linux
WebKitGTK build has to be tried on a real machine; if it does not, coalesce writes to at most 30
flushes a second (the rAF batch in `TerminalView.tsx:148-169` flushes at 60) and make the xterm
background opaque (`--term`), `allowTransparency: false`, with the card's shadow on a wrapper that
never repaints. Turn off the scrollbar-hide timer (xterm's `scrollbar` option) or hide the
scrollbar while output streams.

### 4. Cursor blink keeps an idle pane awake (idle 2.4% instead of 0.2%)

- xterm's blink animates colour at 60 Hz and causes 60 style recalcs a second even when nothing happens. It already blinks only on the focused pane (`TerminalView.tsx:182,391`).

**Change:** blink only while the window has focus (`document.hasFocus()`), and stop when the
document is hidden.

### 5. Not the cause of the lag, but real waste (do after 1-4)

Measured as negligible on the web view (all together under 3 ms per second): the 1.5 s
`list_sessions` poll and its zod parse, the 1 s clock, the React re-render of the whole tree on
every poll, IPC parsing. They still deserve cleaning up, mostly for battery and for the daemon:

- **Daemon writes and fsyncs the session file every 2 s with identical bytes.** `crates/maitty-core/src/daemon/restore.rs` `schedule_session_save` serialises and spawns the write without comparing to `last_saved`; only the shutdown path (`restore.rs:151`) compares. Fix: compare before dispatching.
- **Daemon builds its full snapshot twice a second even when nothing changed.** `daemon/mod.rs:1448-1455`: the process scan sets `dirty` whenever the second ticked; `mod.rs:1014-1023` then builds `snapshot_for` for both surfaces whether or not a client of that surface is attached. Fix: only mark dirty when something other than the clock changed; build only for attached surfaces.
- **The GUI polls the same data again every 1.5 s on a brand-new socket connection** (`crates/maitty-desktop-client/src/lib.rs:1189-1195`, `ipc.rs:146-164`), while the open stream already receives `ServerMsg::State` and discards it (`apps/gui/src-tauri/src/terminal_stream.rs:112-117`). Fix: forward `State` from the stream as a `sessions-changed` event and drop the poll, or keep one connection.
- **One IPC event per PTY read, no batching, about seven copies per chunk.** `daemon/term.rs:733-751` → `mod.rs:1423-1426` → `terminal_stream.rs:125,151` base64 + `app.emit` per read; every pane's listener (`apps/gui/src/api/terminalStream.ts:23-25`) zod-parses and `atob`s each one before checking `term`. Fix: buffer per pane in the Tauri host and flush every 8-16 ms or at 64 KiB; check `term` before parsing.
- **Replays travel as JSON number arrays.** `apps/gui/src-tauri/src/lib.rs:133-176` return `Vec<u8>` (about 3.5 bytes of JSON per byte; a 2 MiB replay is about 7 MB to parse), and `terminal_history` base64-encodes up to 8 MiB while holding the mutex that live output needs. Fix: base64 or raw `tauri::ipc::Response`, trim to the last N KiB plus the formatted screen, encode outside the lock, replay only the pane being viewed.
- **React tree re-renders twice per poll.** `DesktopApp.tsx` reads `sessionsQuery.dataUpdatedAt` in render (changes every fetch) and `setTracks(new Map)` unconditionally; nothing under `DesktopApp` is memoised. Fix: key the reconcile on `data` identity in an effect, set tracks only when a track changed, `React.memo` Sidebar/TabBar/PaneCard/StatusBar with stable callbacks.
- `matchMedia` is created and re-subscribed on every render (`DesktopApp.tsx:141,156`); the palette's 30+ items are rebuilt while closed; a full `git diff` runs on every window focus (`main.tsx:15` `refetchOnWindowFocus: true` plus the diff-stat query); `HoverTips` walks the terminal DOM on every pointer move; the browser preview app is bundled into the desktop startup (`App.tsx:214`).

## Plan

Done on 2026-11-03 on Windows (gate: build, tests, clippy, cross-checks). The WebKit harness
needs a Linux machine with WebKitGTK, so the before/after numbers below are still owed: run
scenario `b` (silent working session) and `b` with the stream, and put them in the next commit
that touches this area.

Tier 1 (small changes, measured gain):

1. [x] Status effects play once when a status appears and then rest: the working sweep is one pass, the needs-you glow breathes three times, the Inbox count and update dot pulse with a `transform` ring on a pseudo-element and rest, the idle dot is still. Nothing animates `box-shadow`. One thing loops, by the owner's decision: the needs-you badge's ring (11px, `transform` and `opacity` only, paused while the window is not in front). Re-measure on WebKitGTK before adding another. `workspace.css`, `App.css`, Settings › Motion copy.
2. [x] No text spinner: the working mark is the status icon (`components/ui/status-icon.tsx`), which CSS turns and which holds while the window is hidden or not focused. `.mx-spin` has a fixed `inline-size` and `contain: layout`.
3. [x] Cursor blink only while the pane is focused and the window is in front (`TerminalView.tsx`, `useWindowActive`).

Tier 2 (needs a real machine to verify):

4. [x] `@xterm/addon-webgl` is loaded after `open()` when the web view has WebGL 2, with the DOM renderer as the fallback (no WebGL 2, the addon failing to start, or a lost context). With the DOM renderer the terminal background is the theme's opaque `term` colour and writes are flushed at most every 32 ms; with WebGL the canvas stays see-through over the card. Not done: xterm 6 has no option for the scrollbar's hide timer (`vertical: Auto` is hard-coded in its scrollable element), so that 500 ms timer still resets per scrolled line while the DOM renderer draws. On Linux, WebKitGTK 2.52 gives the AppImage WebGL 2 through the NVIDIA EGL libraries on an RTX 4060 under Wayland (seen 2026-11-04); the see-through canvas then answers a program's colour query with the theme's colours itself (see *Measuring in the app*).

Tier 3 (waste; not felt as lag with one session):

5. [x] Daemon: the periodic save compares the serialised session with `last_saved` and skips the write (a barrier save still goes out); the process scan marks the state dirty for the clock only when `why_process_at` enters a new minute, which is the resolution the TUI's why popover shows it at; a surface's snapshot is built only when a client of that surface is attached.
6. [x] Tauri host: output is gathered per pane for up to 12 ms or 64 KiB and sent as one raw frame over a `tauri::ipc::Channel` the webview opens once (`watch_terminal_output`), so nothing is base64-encoded, JSON-parsed or decoded per chunk, and each view sees only its pane's frames; replays and `terminal_history` are raw bytes (`tauri::ipc::Response`; the history reply is the sequence number as 8 big-endian bytes, then the output; empty means dropped); `ServerMsg::State` goes out as `sessions-changed` (the `Snapshot`, or `null` when the stream dropped) and the GUI sets the query data from it. The 1.5 s poll is now a 15 s safety net. Replays are trimmed and asked for per pane since item 11.
7. [x] React: the reconcile is keyed on `data` identity, tracks are set only when one changed (`tracksEqual`), `TabBar` and `StatusBar` are memoised with stable callbacks, `matchMedia` is created once, the palette's items are built only while it is open, the diff stat does not refetch on window focus, and the desktop window loads no browser screens: the galleries are lazy chunks (`Root.tsx`). Not memoised: `Sidebar` and `PaneCard`, whose props are rebuilt by the parent on every real change anyway; `HoverTips` was measured as negligible and is unchanged.

Follow-ups done on the same day, after a second look:

8. [x] The one-second clock is a shared store only the text showing a time subscribes to (`lib/clock.ts`; `components/times.tsx`: `ElapsedSince`), so a working session ticks a few small spans, not the window; terminal output goes over one raw `tauri::ipc::Channel` instead of base64 events.
9. [x] Resting shadows, card gradients and popup blur, the three things the audit measured at 18, 10 and more points on software WebKitGTK, are gone: the desktop has one flat finish. A web view without WebGL 2 (`data-gpu="software"`, set by `lib/gpu.ts`) also draws a popup's shadow as a hairline (`--sh-pop`); colours, radii and layout stay.
10. [x] State deltas: when only panes changed, the daemon sends `ServerMsg::TermsChanged` (compared as encoded bytes against what that surface's clients last got) and nothing at all when nothing visible changed; `PROTOCOL_VERSION` 69. The TUI and the desktop host merge deltas into the snapshot they hold.
11. [x] Replays only for viewed panes: the desktop stream attaches with `Hello.replays: false` and asks `WantReplay` per pane when a view opens; a desktop replay is the last 1 MiB of the ring plus the screen; the host keeps no history for a pane until its replay arrived.
12. [x] The process scan runs every 5 s instead of every second while no client is attached.

Verification for every step: run the WebKit harness scenario `b` (silent working session) and
`b` with the stream before and after, and put the two numbers in the commit message. The target is
a quiet working session under 5% and a streaming one under 40% on software-rendered WebKitGTK.

## Measured again on Linux (2026-11-04)

The same harness on the user's Linux machine (WebKitGTK 2.52.6, NVIDIA RTX 4060, Wayland), 15 s
samples, web process CPU as a share of one core. "Software" is the offscreen run the audit used;
"GPU" is a visible window with `WEBKIT_DISABLE_DMABUF_RENDERER=1`, which gets WebGL 2 and keeps
the Glass finish, as the AppImage does on that machine. The harness mock now feeds output over the
`watch_terminal_output` channel like the host (it had kept sending the old `terminal-chunk` events,
so the streaming scenario measured nothing until it was fixed).

| Scenario | Software | GPU | Nov 3 |
| --- | --- | --- | --- |
| 1 idle shell | 1.2% | 1.3% | 1.8% |
| 1 working session, silent | 1.4% | 11.5% → **1.8%** | 66% |
| same with ~20 KB/s output | 24.4% | 25.7% | 91% |

- The silent working session's 11.5% on the GPU path was the spinner: swapping its glyph every
  160 ms repainted the whole sidebar card, whose gradient (`ns_nogradient`: 1.5%) and shadow
  (`ns_noshadow`: 7.5%) are repainted at full cost under GPU compositing; with the Flat finish
  (1.6%), without the sidebar (1.6%) or with the 160 ms timer stopped (1.9%) it went away.
  Fix: `.mx-spin` has `contain: layout style paint` and `will-change: transform`, so it paints
  in its own layer and a frame change touches nothing else. 1.8% after.
- Streaming at 25% is the terminal path itself: hiding the chrome (32.9%, the pane grows),
  stopping animations (24.9%) or the cursor blink (25.1%) changes nothing, and the mock's own
  generator costs under 1% (`genonly`). A Chromium profile shows almost no script time: the cost
  is compositing the redrawn terminal, once per write. The mock sends 20 writes a second; the
  host sends one every 12 ms under a steady stream, and with `--tick 12` the pane drew 37 times
  a second and busy time doubled. Fix: writes now land at most every 32 ms on both renderers
  (`FLUSH_GAP_MS`, waited out with a timer rather than polled frames), which held the draw rate
  at 30 a second and took the 12 ms stream from 91% to 63% busy in Chromium's software-WebGL
  profile. A key's echo waits at most 32 ms, and only while output is already streaming.
  Still open: xterm 6's scrollbar-hide timer is reset per scrolled line (about 230 `setTimeout`
  calls a second under the stream), and the WebGL addon asks for its own animation frames.
- The AppImage with one idle pane was seen at about 13% of a core on the same machine before the
  spinner fix, against 1.3% for the harness's idle shell; the difference is the real daemon's
  traffic and whatever the user's panes were doing, which Settings › Performance now shows.

## Measuring in the app

The app has no Performance page and no overlay: Settings shows no figures, and no setting changes
how a terminal draws (every pane uses WebGL where the web view has WebGL 2, xterm's DOM renderer
where it has not). What is left is the instrumentation, with no screen of its own: the window's
counters and once-a-second sample (`apps/gui/src/lib/perf-meter.ts`, read through `usePerfSample`;
nothing is sampled while nothing reads one) and the host's `performance_sample` command
(`performance.rs`). To measure, use the harness above, or mount a reader of `usePerfSample` in a
local build. Where a dated entry below names Settings › Performance, its overlay or **Draw
terminals without the GPU**, it means the page and switches that read these figures then.

What the numbers are:

- **Frames**: animation frames per second, how many took over 50 ms (a hitch you feel), and the
  worst one. The web view's main thread is busy when this drops while the window is idle.
- **Drawing**: whether the web view has WebGL 2 (`data-gpu`) and how many open panes draw with
  WebGL against xterm's DOM renderer. A DOM pane is cause 3 above.
- **Animations running**: `document.getAnimations().length`. Each one repaints its card every
  frame (cause 1), so an idle window should show 0. Also the element count of the DOM.
- **Terminal output**: bytes and frames per second received over the host's channel, xterm
  writes per second, and how long a write waited until xterm had parsed it.
- **Processes**: CPU (percent of one core) and resident memory of the host, of the web view's
  processes (the host's children: WebKit's web and network processes on Linux, WebView2 on
  Windows; on macOS the content process is not a child, so the row says so) and of every daemon
  of this product on the machine, found by its fixed `daemon` argument. Several daemons usually
  means stale ones from other checkouts are still running. The first sample of a process reads 0;
  the figure is the work since the previous sample, from `sysinfo`.

Two things seen on the user's Linux machine that look like app bugs and are not:

- **Another window shows faintly through Maiker.** Omarchy gives every window 98.5% opacity when
  focused and 96% otherwise (`/usr/share/omarchy/default/hypr/windows.lua`, tag
  `default-opacity`). Bright terminal text behind a dark window reads as a ghost. The fix is a
  window rule for `maitty-gui` in the user's Hyprland config, not a change here.
- **Black bars under Claude Code's prompt and status line.** With WebGL the terminal's theme
  background is `rgba(0,0,0,0)`, and xterm answers a program's OSC 11 background query from that
  colour with the alpha dropped: pure black. Claude Code asks (`ESC ] 11 ; ? ST`) and paints a few
  cells in the colour it was told. `TerminalView.tsx` now answers OSC 10 and 11 queries with the
  theme's own foreground and background and leaves everything else to xterm. The boxes that
  remained were ANSI black backgrounds (SGR 40), which Claude Code paints under its prompt and
  status line: the palette's black is now the terminal ground and the pane is always opaque.

## What the measurement did not cover

- WebKitGTK ran offscreen without GL (`WEBKIT_DISABLE_COMPOSITING_MODE=1`). A real window may have accelerated compositing, which would make cause 1 cheaper than measured; the app's observed behaviour on the user's machine (web process at 70-85% while idle, no GPU use) suggests it does not.
- The daemon and Tauri's real IPC were mocked (IPC cost emulated with `JSON.stringify`/`parse`). Keyboard focus, real resize and DPI scaling were not exercised in WebKit.
- Output rate (20 KB/s) is a guess at what Claude Code produces; cost scales roughly linearly with it.
- Single 15-20 s samples; WebKit numbers are ±4 points, Chromium ±3.

## Linux measurement, 2026-11-04 (after the plan, on v0.64.0 + plumbing)

WebKitGTK 2.52.6, software compositing (`WEBKIT_DISABLE_COMPOSITING_MODE=1`), the
harness's scenarios `a` and `b`, 20 s measured after 5 s warm:

| Scenario | 2026-11-03 | 2026-11-04 |
| --- | --- | --- |
| `a` one idle shell | 1.5% | 1.1% |
| `b` one working session, silent | 58% | 1.6% |

The sweep plays once and finishes (`v14sweep:finished`); no 80 ms timer fires;
the only intervals are the 15 s and 30 s ones. The silent-working target (under 5%)
is met.

**The streaming number** is in *Measured again on Linux* above: the mock now feeds the
`watch_terminal_output` channel with the host's frame header (machine, pane, sequence, replay).
Still owed: the hub's state messages, so that scenario `e` lists its four panes instead of one.

## Status effects and adaptive animations (2026-11-04)

Record only: Waves, Sweep, the Animations setting and the frame-time checks that stepped them down were
removed with the flat-list redesign, and status marks play once or not at all. The numbers below stay as the
measurement they were.

Waves (Settings › Appearance › Motion) are the one deliberate loop: a 200%-wide SVG layer per band
translating -50% with `transform` only, in a clipped child of the row or tab. Auto starts at Waves
with WebGL 2 and at Sweep without it, samples frame times (3 s, 2 s after launch and again when Waves
begin to run) and steps down one level on slow frames; Full, Light and Off fix the level
([DESIGN](DESIGN.md), Status effects).

Harness, cage headless with pixman and `WEBKIT_DISABLE_COMPOSITING_MODE=1` (WebKitGTK 2.52.6; the page
still reports `data-gpu="webgl"` there), web process CPU as a share of one core, 15 s after 5 s warm,
base `a9b0828` against this branch, runs alternated. The machine was shared and the same build
swung between two modes, about 18-24% and about 46% on `b` and `w`, whatever the configuration, so
only same-mode runs compare:

| Scenario | Base | This branch (Waves) | Sweep (Light) | Off |
| --- | --- | --- | --- | --- |
| `a` quiet | 1.3-1.5% | 1.4% (3.7-3.9% in a loaded run) | | |
| `b` streaming | 16.5-33% / 46% | 16.6-18% / 46-48% | | |
| `w` six working rows, three tabs, Waves on 7 layers | 18-20% / 46% | 18.5-19% / 47% | 47% (loaded) | 32-44% |

Waves added nothing measurable over the base in either mode, so there is no Waves-only overrun to
hide. The streaming runs in the 46% mode are over the 30% budget for the base build too, so that is
the harness environment and the terminal path (cause 3 above), not the effects.

### Paper, scenario `b`: the occasional 37% (unexplained)

Seventeen finished Paper runs of `b` (settings `themeMode: light`, `lightTheme: Paper`, 15 s after 5 s
warm, cage headless with pixman): sixteen read 14.1-18.9% of one core on the main thread (17.8-21.0% for
the whole web process, where recorded), one read 37.7% (45.1% whole process), and an eighth run of the last
batch never finished. In that batch a fixed Python loop run before each run took 0.33-0.40 s in the fast
CPU mode and 0.80-0.96 s in the slow one.

Ruled out, by reading the page's own state at the end of every run:

- **Machine mode, partly.** The one slow-mode run that finished read 16.5%, so the slow mode alone does
  not make 37%. The 37.7% run had no control loop beside it, so its mode is not known.
- **Effects and animations.** Every run that printed it (the six of the second batch, the 37.7% one among them), had the same Animation list (four paused
  `mx-fx-drift` layers and the finished focus ring) and the same two Waves layers, so no animation
  started or stopped.
- **Compositing mode and renderer.** `data-gpu` was `webgl` and the page drew 61-62 frames a second in
  the bad run as in the good ones.
- **Hidden page.** `document.hidden` was false in all of them (`hasFocus` was false in all of them too).

What the bad run does differ in is the other threads: 7 points beyond the main thread against 2 in
the good runs, so extra work sat outside the page's script. It was the first run of a batch, which
might point at the harness (a cold web process, cage's Xwayland starting lazily) rather than the app,
but one sample cannot show that. If it appears in the app, compare `webProcessCpuPct` against
`webProcessMainThreadCpuPct` first.

## Input latency: v0.65.0 runs one step behind (2026-11-05)

The v0.65.0 desktop app is withdrawn (the update manifest on the release names v0.64.0 and the
release page warns against its desktop installers) until this is fixed. This section holds how it is to be found.

### What was seen

On the owner's Linux machine (Hyprland, NVIDIA RTX 4060, WebKitGTK), in every pane:

- A typed letter shows after a pause, or when the next key is pressed.
- A menu in Claude Code shows the row from before the last arrow key, so Enter acts on a row the
  screen did not show.
- Clicking away from the window and back brings the pane up to date.
- Meanwhile the overlay reads 63 fps, 0% CPU, WebGL on every pane, and output arriving (121 B/s).

### What that rules out

- **The causes above.** They were CPU and paint cost; here the main thread is idle and frames are on
  time.
- **How frames reach the driver.** `WEBKIT_DISABLE_DMABUF_RENDERER=1` changed nothing.
- **A library.** `Cargo.lock` and `apps/gui/package.json` are the same in v0.64.0 and v0.65.0 apart
  from the new workspace crates.

What is left is the path a pane's bytes take, which v0.65.0 rewrote for several machines:
`hub.rs` and `streams.rs` are new, and `terminal_stream.rs`, `TerminalView.tsx` and `api/daemon.ts`
were rebuilt around them.

### What was measured on 2026-11-05 (afternoon), on the owner's machine

Two measurements, both repeatable without a person at the keyboard.

**1. The daemon, the hub and the host's batching are not the cause.** A test in
`apps/gui/src-tauri/src/hub/tests/end_to_end.rs` (not kept; write it again as a kept test) typed
eight keys, 400 ms apart, into a pane of a real daemon through `Wire::command`, and timed each echo
arriving as a `Reaction::Frame`: **13 ms, eight times out of eight**. That is `FLUSH_EVERY` plus one.
Nothing is a step behind up to the point where the host calls `channel.send`.

**2. In the real window, output does not arrive while nobody touches it.** With the v0.65.0
AppImage open on a second monitor and another window focused:

- `maiker send -p <pane> --no-enter x` (the terminal app's CLI, on the same daemon) typed a key
  into a shell pane the window shows. `maiker read <pane>` had the key at once.
- A screenshot of the window every half second (`grim -g "<x>,<y> <w>x<h>"`) showed **no change for
  25 s, three times out of three**, and again for 8 s four times after the window had been given
  focus for a moment and lost it. Single keys, so frames far under 1,024 bytes.
- The overlay in those screenshots read 62 to 63 fps and **0 B/s** throughout. `countOutput` runs
  in the channel's `onmessage` (`api/terminalStream.ts`), so the frames were not reaching the
  window's script at all.
- When the window was next focused, the pane showed everything.

So the wait is between `channel.send` in the host and `onmessage` in the window, and it ends when
the window gets an event. With the window focused, each key press is such an event, which is why
the pane runs exactly one step behind.

**Read but not the cause, as far as reading goes:** `tao` 0.37.2's `EventLoopProxy::send_event` on
Linux pushes the event and calls `MainContext::default().wakeup()`, and its loop takes user events
before it blocks, so the host's main loop should be woken for each `eval`.

**Not yet known:** whether the host's `eval` reaches the web process and is not run, or is not
sent. Counting bytes in `/proc/<pid>/io` was too noisy to say (the overlay's own sampling reads
`/proc` every second).

**A second bug found while measuring.** After the window opened, the shell's input line held
`11;rgb:0505/0d0d/1515` and `1;2c` several times over: the answers to an OSC 11 colour query and a
device-attributes query, typed into the pane as if the person had typed them. A view that writes a
pane's history or replay into xterm answers every query in it again, and the answer goes out
through `onData` as input. In a shell it is junk on the prompt; in a program with a menu it is
keys nobody pressed. Ticket 40.

### The fix, in order

1. **Find the side first (half an hour).** Count in the host each frame handed to `channel.send`
   (a counter read by `performance_sample`), next to `countOutput` in the window. Run measurement 2.
   If the host's count rises while the window's stays at 0, the frames are lost between the two,
   and step 2 is the fix. If the host's count does not rise, the host is not sending while the
   window is idle: follow that in `terminal_stream.rs` before anything else.
2. **Carry terminal output on a socket the web view reads itself**, not on a Tauri channel. **Built, not yet
   measured in a real window** ([ADR 0004](adr/0004-client-split-and-desktop-host.md)); run
   *How to run measurement 2 again* on a build from the branch before calling it fixed. The
   host listens on `127.0.0.1` on a port it picks, the window connects with a one-time token the
   host hands it through a command, and frames keep the header they have now. A WebSocket is read
   by the web process's own network stack and does not wait for the host's main loop or for
   `eval`. T3 Code carries its terminal the same way. This needs an ADR (a new local listener,
   the token, `connect-src` in the CSP) and the security checklist.
3. **Stop answering queries in replayed output** (ticket 40): while a view writes history or a
   replay, what xterm sends through `onData` is dropped; only live output may be answered. Live
   output's colour, cursor, status and device-attribute queries are not xterm's to answer either: the
   daemon answers them at once (`process_answering_queries`), and the window's late second answer
   landed on the shell prompt as `11;rgb:…` (`lib/daemonAnswers.ts`).
4. **Then the probe and the budgets below**, so the next release is measured.

**Keys no longer wait for replies (2026-11-06).** With step 2 built, a release build on the owner's
machine received 420 of 421 output frames over the local socket, at 62 fps and 0% CPU, and typing was
still a step behind. The input path was the other half: `TerminalView` sent each key only after the
previous key's `invoke` had been answered, and an answer is delivered by the same host-to-window
path that stalled output. A letter therefore waited for the next event. Keys now go out at once;
`terminal_input` is a plain (non-`async`) Tauri command, which runs on the main thread in arrival
order, so nothing is reordered. Settings › Performance reports **key replies from the host** (median
and worst of the last 100 keys): a large worst figure with typing now fast confirms the cause, and a
small one with typing still late points elsewhere (xterm's render or the web view presenting it).

**Cause found for the late letters and the cursor over the last one (2026-11-06).** A report from the
owner's machine (Hyprland, NVIDIA RTX 4060, WebKitGTK 2.52) with the keys already going out at once
read: key replies median 1 ms and worst 40 ms, 63 fps, no slow frames, 124 of 125 output frames over
the local socket. Typing was still late. Switching the terminals to xterm's DOM renderer
(Settings › Performance › **Draw terminals without the GPU**) fixed it, in a shell and in a Claude
session. So the delay was in the WebGL renderer presenting its canvas on this web view, not in the
keys, the daemon, the host or the output socket. The real cause was one level down: the page was
drawn on the CPU (see *The page was drawn on the CPU* below), and with that fixed WebGL shows
letters on time. Every platform now draws with WebGL, and there is no setting for it.

### How to run measurement 2 again

```sh
# The window: open, on a monitor, not focused. Its geometry:
hyprctl clients -j | jq -r '.[] | select(.class=="maitty-gui") | "\(.at[0]),\(.at[1]) \(.size[0])x\(.size[1])"'
# A shell pane it shows (find its number with `maiker read <n>`), then for each key:
AGENT_SOCKET=default maiker send -p <pane> --no-enter x
grim -g "<geometry>" shot.png     # every half second; compare with the shot before the key
```

### The gap in what we measure

Everything in *Measuring in the app* is about drawing: frames, slow frames, animations, CPU. None
of it times a key. A pane can be one step behind with every one of those figures perfect, which is
what happened. **The time from a key to its echo on screen has to be a measured figure**, in the
app and in the harness, before anything is fixed.

### How it will be found

Measure first, change second. No fix goes in on a theory.

1. **Reproduce away from the owner's window.** A dev build on a nested socket
   (`AGENT_SOCKET=<name>`), on the same machine. Also start the v0.64.0 AppImage on that machine
   and note whether it is one step behind: that says whether the cause arrived in v0.65.0.
2. **Add the probe.** Stamp one key at each hop and log the six times:
   xterm `onData` → the `terminal_input` command received by the host → `Output` from the daemon
   received by the hub → `Streams::flush` → the channel message received in the window →
   `emulator.write` done. Keep it in `perf-meter.ts` as **Key to echo** (median, 95th
   percentile, worst), so the next report has it.
3. **Read the six times.** The hop where the time goes is the bug. If the times are all small and
   the screen is still late, the wait is after `emulator.write`: xterm's own render, or the web
   view presenting the canvas.
4. **If the hop is not obvious, bisect.** v0.64.0 to v0.65.0 is the stack `pr/01` to `pr/35`; each
   `pr/NN` branch is a point to build and try, so the search is about five builds.
5. **Things to check first**, cheapest first, each by the probe and not by reading:
   - A frame of 1,024 bytes or more goes to the window through Tauri's channel fetch and smaller ones
     by direct eval, and the window hands channel messages over in order: one slow fetch holds every
     later frame.
   - `flushOnFrame` waits out `FLUSH_GAP_MS` with a timer and then an animation frame; a frame that
     does not come leaves the write queued.
   - The host loop's `timeout_at` around `hub.next()`: output held in `Streams` is sent only when
     the wait ends.
   - The input queue in `TerminalView.tsx` sends a key only after the key before it was answered.
6. **Fix at that hop, with a test that fails without the fix.**

### Budgets

A change to this area passes when all of these hold on Linux with WebKitGTK:

| Figure | Budget |
| --- | --- |
| Key to echo in an idle shell, 95th percentile | under 30 ms |
| A menu redraw after an arrow key | shows without another key or a refocus |
| One working session, silent | under 5% of a core (unchanged) |
| One session streaming about 20 KB/s | under 40% of a core (unchanged) |

### Keeping it fixed

- A host test with a real daemon: send a key through `terminal_input`, and fail if no frame for it
  reaches the channel within the budget with nothing else happening.
- A harness scenario that types twenty keys a second apart and fails if any echo waits for the
  next key.
- CI cannot feel lag, and it passed v0.65.0. Until the harness scenario runs in CI, a release of
  the desktop app needs the **Key to echo** figure from a real Linux window in its pull request.

### How two other apps do it (read 2026-11-05)

From a read of both repositories on that date: T3 Code (`pingdotgg/t3code` at `b18434e`) and
PandaCode (`aicodeking/pandacode` at `78f77a0`). Neither app was run, and the links were not
re-checked after the read.

| | Maiker desktop | T3 Code | PandaCode |
| --- | --- | --- | --- |
| Shell | Tauri 2 | Electron 44 | Tauri 2 |
| Engine on Linux | WebKitGTK | Chromium | WebKitGTK 4.1; Linux builds are "previews", the AppImage forces X11 |
| What an agent is on screen | its terminal first, a chat view second | a structured chat built from the agent's event stream | a structured chat; the agent's own TUI is an optional panel |
| Terminal | xterm.js with the WebGL addon | not xterm.js since [#4860](https://github.com/pingdotgg/t3code/pull/4860): `libghostty-vt` as WASM, drawn on Canvas 2D, dirty rows only | xterm.js 6 with no renderer addon |
| Output on its way to the window | held up to 12 ms in the host, then a Tauri channel | WebSocket; an ack window of 8 chunks or 64 KiB, no fixed timer found | a Tauri event for each read, no batching |
| Chat text | not coalesced | coalesced at 50 ms; the list is virtualized and history is paged | coalesced at 33 ms or 8 KiB; 100 messages a page |
| Who owns the agents | a daemon that outlives the window | a server; outlives the window only when installed as a service | the app; closing the window quits on Linux |

What each has said about lag:

- **T3 Code.** Its one diagnosed typing lag
  ([#12689](https://github.com/pingdotgg/t3code/issues/12689), Windows) was the shell's own IPC:
  the browser UI on the same server was smooth. A request to move to Tauri was declined
  ([#4152](https://github.com/pingdotgg/t3code/issues/4152)). No Linux lag issue was found.
- **PandaCode.** [#333](https://github.com/aicodeking/pandacode/issues/333), opened the same day
  by a user on Arch and Hyprland, reports the WebKit main thread at 98 to 100% of a core while
  streaming, with typing lag, and blames a layout forced on every key and an unfiltered
  `MutationObserver`. One user's figures, no maintainer reply yet.

**What to try here, each one judged by the Key to echo probe and not by feel:**

1. **No fixed hold on the first bytes.** Neither app waits on a timer before sending output. Send
   a pane's first chunk at once and batch only while more keeps coming.
2. **The terminal without the WebGL addon** on WebKitGTK. Neither app uses xterm's WebGL renderer.
3. **Channel and command time against a local WebSocket** to the daemon. T3's window talks to its
   server over WebSocket, and its typing lag was shell IPC.
4. **`GDK_BACKEND=x11`**, which PandaCode forces. It may change nothing about latency.
5. **The chat view**: coalesce deltas, virtualize the list, page the history. Both apps do.

**A decision for the owner, after the probe has named the hop.** Both apps lead with a structured
chat and treat the terminal as secondary, and the one on Chromium has no Linux lag on record while
the one on WebKitGTK calls its Linux build a preview. If the hop turns out to be the web view or
Tauri's IPC and not this app's code, the choice is between working around WebKitGTK and moving the
desktop app to Chromium (Electron, or a Chromium web view). That is an ADR, not a ticket.

## The page was drawn on the CPU (2026-11-10)

On the owner's machine (Hyprland, NVIDIA RTX 4060, driver 615.78, 2556x1380 window on a 120 Hz
monitor) the AppImage ran at 4 to 16 frames a second with every frame slow, on either terminal
renderer. The cause was not in this app's code.

**Cause.** The AppImage carries its own WebKitGTK, whatever the build machine has (2.52.6 on that
day; the system's was 2.54.1). Before 2.54, WebKitGTK leaves hardware acceleration off under
NVIDIA's driver unless `WEBKIT_FORCE_DMABUF_RENDERER=1` is set: `webkit://gpu` reads *Policy:
never* and the web process has no `ThreadedCompositor` thread. The whole window is then painted by
the web process's main thread, a WebGL canvas is read back for every frame, and the cost grows with
the window's area. 2.54 has no such variable and reads *Policy: always* on the same machine.

**Measured** (the production build with the harness's mock daemon streaming 20 KB/s, a 1880x1000
window on a 60 Hz monitor, 12 s after 7 s warm; frames a second, frames over 50 ms, main thread of
the web process as a share of one core):

| WebKitGTK | Terminal renderer | Frames/s | Slow frames | Main thread |
| --- | --- | --- | --- | --- |
| 2.52.6 from the AppImage, as shipped | DOM | 27 | 157 | 92% |
| 2.52.6 from the AppImage, as shipped | WebGL | 61 | 2 | 60% |
| 2.52.6 with the renderer forced | WebGL | 62 | 0 | 5-7% |
| 2.52.6 with the renderer forced | DOM | 61 | 0-1 | about 42% |
| 2.54.1 from the system | WebGL | 62 | 0 | 5% |
| 2.54.1 from the system | DOM | 61-62 | 0-1 | about 36% |

In the owner's own window the AppImage went from 4 to 16 frames a second to 62 to 63 with no slow
frame, and the late letters and the cursor over the last letter (above) went away with WebGL on.

**Explicit sync.** The GPU renderer and NVIDIA's explicit sync do not work together on that
machine: without `__NV_DISABLE_EXPLICIT_SYNC=1` the app exits at start with `Error 71 (Protocol
error) dispatching to Wayland display`, three times out of three on 2.52.6 with the renderer forced
and once out of once on 2.54.1. Omarchy sets the variable for the whole session.

**Fix.** On Linux the host sets both variables before the web view starts, only for NVIDIA under
Wayland (`apps/gui/src-tauri/src/linux_gpu.rs`). It adds nothing when the person set a WebKit
drawing variable themselves, set explicit sync to stay on, or opted out with
`AGENT_NO_GPU_FORCE=1` ([ENVIRONMENT](ENVIRONMENT.md#project-specific-variables)).

**The report read 0% CPU throughout.** `performance.rs` refreshed the process table twice a
sample, and `sysinfo` moves a process's CPU mark on every refresh, so the share was always the work
of the last few microseconds. One refresh a sample now. The web process was at 30 to 45% of a core
while its report said 0.

**To check a machine:** a GPU-drawn page has a thread named `ThreadedCompositor` in the web process
(`cat /proc/<pid>/task/*/comm`, cut to its last 15 letters), and `webkit://gpu` in any WebKitGTK
view names the policy and the renderer.

**Not covered:** X11 sessions with NVIDIA (the 2.52.6 page is CPU-drawn there too, and forcing it
was not tried); other graphics cards; the owner's window size and 120 Hz in the harness; long use
with the renderer forced, a mode WebKitGTK kept off for NVIDIA in that version. One forced run of
twelve drew no frames while its timers ran; it did not repeat, and three unforced runs showed the
same pause, so it is not pinned on the forcing. The AppImage's web process also crashes when the
app closes, forced or not; not investigated.

## Starting a chat (2026-11-08)

A new chat used to wait on five steps one after another: start a shell, list the sessions, run
`maiker integrate <agent>` (a process), type the agent's name into the shell once it was ready, then
wait for the agent's first report. Now the agent is the new session's first command
(`start_agent_session`, which accepts only a known agent and plain flag words), the status hooks are
connected once per run of the window and ahead of time (when the New session draft opens), and an open
chat that is working asks the daemon for news every 300 ms (`ACTIVE_POLL_MS`), not every second.
The daemon also says when a conversation changed (`ServerMsg::ConversationChanged`), so the chat
reads then and, once told, polls only every second (`TOLD_ACTIVE_POLL_MS`); its reads go out on a
connection kept open between them (`IDLE_CONNECTIONS` in `maitty-desktop-client`). Each chat is read on a line of its own (`take_kept`): the daemon follows one chat on a line and starts over for another. A kept line unused for 30 s
is closed rather than tried (`KEPT_FOR`), and one that has not answered within 8 s is given up and the question asked
on a new line (`KEPT_ANSWER_WITHIN`) (only a question that changes nothing goes out on a kept line, `safe_to_ask_twice`: a
commit, push or pull request asked again could act twice): a line to another machine that died quietly (sleep, a network change) otherwise
held a chat's reads until ssh's own check ended it, 45 s later.
What is left is the shell's own startup and the agent's own startup, which Maiker does not control.
Measure it on Windows with a screen recording at 30 fps: count frames from Enter to the first
"thinking" line.

## A reply being typed out in chat (2026-11-09)

The chat reads snapshots, at least 100 ms apart, so the daemon's news never arrives faster than
that. Text is drawn as each read brings it: there is no reveal timer (a typing timer, then a sentence-every-120 ms reveal,
`useRevealedText`, were removed on 2026-11-18), so a message at rest wakes nothing and a streaming reply costs one render
per read. Each read re-runs `buildRows` over the whole history, but only the rows whose events changed draw again
(`ChatItem` is memoised on them), and within the growing reply only the blocks whose parse changed (`BlockView` in
`Markdown.tsx`; on a 2.2 KB reply of 40 blocks this took a step from 1.27 ms to 0.48 ms).

Measured on 2026-11-18 in the test renderer (jsdom, devbox): a 243-event history (60 earlier turns) whose last reply grows
to 4.9 KB over 119 reads, each read drawn through `buildRows` and `VirtualList`: 3.9 to 4.1 ms per read on average,
median 3.1 ms, p95 8 to 9 ms; `buildRows` alone 0.18 ms. To re-measure, render `VirtualList` with `ChatItem` rows from
`buildRows` of a history whose last message (status `running`) grows a slice at a time, and time each rerender.

## Coloured command output (2026-12-01)

A command that prints one file or a diff is drawn in syntax colours (`outputView.ts`), a span for each word. Measured in
the test renderer (jsdom, devbox), opening a step that printed 2,000 dense lines of TypeScript: 550 to 680 ms with every
line coloured, 10 ms by tone. Only the first `COLOURED_LINES` (300) are coloured and the rest is one plain text: 20,000
lines then open in 120 to 165 ms (by tone, 17 to 22 ms). The output is worked out once per output (`useMemo`, and
`OutputText` is memoised). To re-measure, render `CommandStep` with a `cat big.ts` output and time the click that opens it.

## The Changes tab with many new files (2026-11-09)

The Changes tab asks the daemon for `Diff`, which listed the untracked files and then ran one
`git diff --no-index` process for each of them. One git process costs about 33 ms on Windows
(`git rev-parse`, 3 runs), so the wait grew with the number of new files. Measured on the daemon's
`conversation_diff` in a scratch repository (debug build, Windows), new files only:

| New files | One process per file | Batched |
| --- | --- | --- |
| 3 | 110 ms | 137 ms (the per-file path is still used below 4 files) |
| 60 | 1127 ms | 110 ms |
| 263 | 4362 ms | 164 ms |

From 4 new files, `git add --intent-to-add` marks them in a scratch copy of the index
(`GIT_INDEX_FILE`, deleted afterwards, the person's own index never touched) and one `git diff HEAD`
shows them as added files (`daemon/git.rs`, `UNTRACKED_BATCH_FROM`). The Files tab was not measured
slow: a folder listing is one `git rev-parse` plus a directory read, about 35 ms. Still open: each
query also runs its own `git rev-parse --show-toplevel`, and `conversation_diff` runs it a second
time.

## What the daemon sends: size budgets (2026-11-13)

The two largest messages the daemon sends routinely have a size budget, held by tests in
`crates/maitty-core/src/daemon/wire_size_tests.rs`. Each test builds the message with fixed values,
encodes it as the daemon sends it (`protocol::encode`, named MessagePack, the whole `ServerMsg`) and
fails above its budget: the size measured on 2026-11-13 plus 20%.

| Message | Measured | Budget |
| --- | --- | --- |
| A full chat history page in `Reply::ConversationRead`: 128 entries (`MAX_READ_ENTRIES`), 16 finished turns of a prompt, replies, a file read, a test run, an edit with its diff and a plan; no checks or approvals beside it | 106,173 bytes | 127,408 bytes |
| The session list in `ServerMsg::State`, at its worst case: 50 agent sessions across five projects, every one also a desktop chat, every pane with a full 60-event timeline, two checks, usage and a helper | 352,302 bytes | 422,763 bytes |

The page caps (`MAX_READ_ENTRIES`, and `MAX_READ_BYTES` = 256 KiB of JSON) are unchanged by the
budgets. When a budget fails, find what grew; if the growth is meant, re-measure with
`cargo test -p maitty-core wire_size -- --nocapture`, set the budget to the new size plus 20% and
update this table.

## Hover, popovers and every animation on WebKitGTK (2026-11-17)

The sidebar stuttered when the pointer moved over sessions and their hover cards, on a software-painting WebKitGTK.
What was changed, and how sure we are that it matters:

| Change | Where | Basis |
| --- | --- | --- |
| Hover lives outside React state: `HoverController` (`model/hoverController.ts`) holds the card, the delay timer (`HOVER_CARD_DELAY_MS`) and the warm window; `RowHoverHost` is the only component that follows it. A hover no longer draws the sidebar's rows. | `Sidebar.tsx`, `RowHoverHost.tsx`, `useHoverController.ts` | Read in code: the old state sat in `Expanded`, so each show and hide re-ran every row and `useFlip`'s layout reads. Cost not measured. |
| The card is placed from the row's box alone (`placeHoverCard`: `top` for a row in the upper half, `bottom` for the lower half, `max-height: calc(100vh - 16px)`), once, in the timer callback. It no longer renders hidden, measures itself and moves. | `hoverCard.ts`, `RowHoverCard.tsx` | Read in code. |
| One card stays mounted while warm: leaving a row hides it (`data-open="false"`), and entering another within `HOVER_CARD_WARM_MS` (250ms) shows it there at once, no wait and no fade. The first card still waits `HOVER_CARD_DELAY_MS`. This is a small behaviour change. | `hoverController.ts` | By design. |
| The card fades in by opacity only (`mx-hover-in`, 120ms) and has a 1px ring (`--pop-sh-flat`) in place of the blurred shadow, so its clip-path bleed is 4px instead of 48px (`--float-bleed`). Tips take the same ring. | `sidebar.css`, `material.css` | Shadow and clip costs are in the 2026-11-03 tables above; the card's share is a guess. |
| Software painting (`data-gpu="software"`): popovers fade and slide 4px (`mx-grow-flat`) instead of scaling; dialogs fade without their scale; full-window scrims appear at once; floats' clip bleed is 4px. | `material.css`, `workspace.css` | Guess from the same tables. |
| `data-gpu` is also set by a probe: 1.5s after start, on the Linux web view, 6 frames are timed while a 1px element moves by transform, and at least half over 24ms flips `data-gpu` to `software` (`lib/gpu.ts`). WebKitGTK reports WebGL 2 on CPU-painting machines, so the WebGL test alone never fired. | `lib/gpu.ts` | The probe's threshold is a guess; it has not been run on a slow machine. |
| Loops: the working spinner turns by `transform` alone (`mxStatusSpin`), so no step repaints the mark; the skeleton shimmer is a transform-moved highlight over a still base; the M loader's fill colour is computed once; the working spinner, badge pulse, dock breath, M loader, shimmer, update bar and machine spinner pause while the window is hidden (`data-window="inactive"`). | `status-icon.css`, `workspace.css`, `chat.css`, `session-dialogs.css`, `frame.css`, `dock.css` | 2026-11-03: all infinite animations cost 33 of 58 points. |
| The reduced-motion rules no longer use `:root:has(.mx-app[data-motion="reduced"])`; they read `:root[data-reduced-motion="true"]`. | `sidebar.css`, `workspace.css` | Read in code: `:has` over the whole app is re-evaluated on every DOM change. |
| The terminal fits its grid at most every 90ms while its pane keeps changing size (a sliding sidebar or drawer) and once at the end (`throttleTrailing`, `FIT_WHILE_ANIMATING_MS`). A fold's grid rows are `contain: layout style`. | `TerminalView.tsx`, `lib/throttle.ts`, `sidebar.css` | Read in code: a resize observer fired the fit at every frame. |
| The offline banners and `ElapsedSince` read the shared second clock (`lib/clock.ts`), which stops while the window is hidden, instead of one interval each. | `times.tsx`, `ServiceStatus.tsx` | Read in code. |

### What was measured, and what could not be

The harness (WebKitGTK 2.5x under `cage` with the pixman renderer, a scripted hover sequence over five rows, frame times from
`requestAnimationFrame`) runs every frame at the display's 60 Hz on the development machine, before and after (p95 17-18ms,
no frame over 24ms in either, with a hover sequence, three idle seconds, or rapid row-to-row moves, with and without the
WebGL 2 context). It is capped by the display, so it **could not show** the stutter or its removal; a slow machine is needed for
that. The before and after screenshots of the page with the card open, in software and GPU mode, match except for the card's
removed blurred shadow. Not done, and why:

- The folded cut's `clip-path` on nearly every control (`material.css`) is unchanged beyond the float bleed: a plain panel polygon or corner pseudo-elements risk the border and stripe results the shell fixed, and the gain is unmeasured.
- The chat's jump-to-latest glide still sets the scroll position through React each frame (`VirtualList.tsx`): the rows in view are chosen from it, and throttling it would leave blank rows.
- `HelpersDock` and `useChatProblem` keep their own timers.
- The sidebar's width transition is kept (the look is the same); only the terminal's fits are throttled.
- The `:is()` lists and the universal `border-radius: 0 !important` in `material.css` are unchanged.

## A Claude chat's next message (2026-11-18, one process per chat since 2026-11-27)

A structured Claude chat used to run one `claude -p --input-format stream-json …` process per
message, so every message waited on Claude Code's whole start-up (node, settings, MCP servers, the
resumed transcript) before the model was even asked. A process started ahead for the next message
took that wait off the message; now the chat keeps the process that ran its last turn (`claude.rs`,
`Kept`) and writes the next message to it, as Claude Code's stream-json input takes any number of
messages (checked against 2.1.332: a second message on the same input got its own `init`, replay
and result, and the transcript was complete at each `result`). Only a chat's first message, or one
the kept process cannot take, pays the start-up. A new process is started for a message when:

- the message needs other arguments (another model or effort; permission changes restart the runtime);
- the process exited, or the message could not be written to it (nothing was sent, so the message
  goes to the new one instead of failing);
- the session's transcript (`<CLAUDE_CONFIG_DIR>/projects/<folder>/<session>.jsonl`) grew since the
  process ended its last turn by a `user` or `assistant` row, by a row that cannot be read, or by
  more than 4 MiB: Claude Code reads it once at start-up (checked against 2.1.327: a turn added by
  another process was not seen), so the session was resumed elsewhere. Rows of its own housekeeping
  (`data-flow-records`, `tools-used`, …) that the process writes after a turn do not count: it
  does write them (seen 2026-12-02), and replacing the process for them ended its helpers;
- no transcript is found to check.

The process is closed after `IDLE_LIMIT` (1 hour) with no turn, so idle chats do not each hold a
Claude Code process for good; one still running background tasks waits `BACKGROUND_TIME_LIMIT`
(2 hours), see the stack doc's *Background tasks outlive their turn*. Between turns only Claude
Code's own frames are read: a task's end, the turn it starts to read it, nothing from the person, so
it changes status only through those turns (ADR 0003). A process that goes is stopped like any
other Claude process: its input is closed, then its tree is ended. Stopping the conversation stops
it too.

Closing a process's input used to do nothing: shutting down a child's stdin through tokio is a no-op
on Unix, so a finished turn's `claude` kept waiting for input until `PROCESS_EXIT_TIMEOUT` (2 s) ran
out and its group was killed, and the conversation's next (queued) message waited those 2 s too.
`Client::stop` now drops the pipe, so Claude Code sees the end of its input and exits on its own.

Measured on Linux against Claude Code 2.1.327 with a direct script (the daemon refuses that
unverified version), `--model haiku`, a small project with no MCP servers, one run each:

| Second message | Spawn to init answered | Message to first token | Total |
| --- | --- | --- | --- |
| Started on send | 0.71 s | 1.29 s | 2.0 s |
| Process already running | (already done) | 1.05 s | 1.05 s |

About 0.95 s saved per message here; more with MCP servers, plugins or a slow disk, since that is
the start-up being skipped. The running process was one started ahead when this was measured; the
kept process skips the same start-up. To re-measure, time from writing the user message to the
first `text_delta` on a new process and on one that already answered a message.

## Switching between chats (2026-11-18)

A click on another session shows a chat that was built from nothing: three keys (`PaneErrorBoundary` and `TerminalView` by
session id in `WorkspacePane.tsx`, `ChatSession` by conversation in `ChatPane.tsx`) throw the old tree away. A side-by-side
test of v0.79.0 and v0.80.0 found no single cause: v0.80 does 15 to 36 percent more component renders per switch, spread
over the redesign, so the likely cost is paint or animation, which a headless test cannot see.

Done: the pane's 200 ms entrance fade is gone (`pane.css`); the chat paints from the feed cache with no loading frame
(`useChatFeed`, `CACHE_LIMIT`); a pointer on a sidebar row reads its feed ahead (`warmChatFeed`); the focused id is not in
the sidebar's slide key (`orderPlacement`). **Step A:** a tab kept out of sight (`KEPT_TABS`) keeps its chat mounted as well as its terminal, with the feed
paused (`useChatFeed` `paused`: no reads and no listening, and one read at once when it shows again), so going back to
one of the last two tabs shows its chat, scroll position, draft and open trays as they were. Cost is memory: two more chats.
Not measured on screen yet; record one session click in the built app (F12, Performance) before taking Step B.

Open: **Step B**, one `ChatPane` per slot that swaps content (the keys removed), needs an audit of every piece of state in
`ChatSession` (reset on switch, or remembered per conversation), per-conversation scroll restored in a layout effect, an
error boundary with `resetKeys`, and tests that fail if a draft, queue, question or handler of session A is visible or
usable in session B (rapid A to B to A, a switch mid-stream). **Step C**, a content-keyed cache of rendered markdown for
finished messages.

Step B audit (2026-11-18): removing the two keys would let about twenty pieces of state of the chat just left reach the next
one. The dangerous ones are `useEditFromHere` (a pending restore of the wrong checkout), the mode, model and effort loops
in `ChatSession` and the `RESUBMIT_AFTER_MS` timer in `useChatComposer` (keys typed into the wrong agent's terminal), the
echo, held-mode and approval-answer state, `QuestionTray` request ids (numeric, so two conversations collide), and
`PaneErrorBoundary`'s fault. Per-conversation stores (`composerStore`, `agentChoice`, the feed cache) are already safe. The
state body of `ChatSession` is cheap to rebuild from the feed cache; what costs is re-measuring rows and scroll in
`VirtualList`. So the plan is not to remove the keys: keep `VirtualList`'s shell mounted and reset it explicitly when the
conversation changes (heights, follow, scroll), and keep the stateful body keyed by `conversation:generation`. Do that only
if the measurement in MAITTY-432, with Step A in, still shows a delay the rebuild explains.
