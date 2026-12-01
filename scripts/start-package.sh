#!/usr/bin/env bash
# Starts the desktop app from a built .deb, .rpm or AppImage, without installing it, and checks that it starts and
# that the service shipped inside it runs. What it proves and what it does not: docs/TESTING.md.
#
#   scripts/start-package.sh <package.deb | package.rpm | package.AppImage>
#
# Needs xvfb-run and dbus-run-session, dpkg-deb for a .deb, rpm2cpio and cpio for an .rpm. Everything it starts and writes is its own (home,
# data, config, socket, installed command) and is gone when it ends, however it ends.
set -euo pipefail

# How long the app must still be running, and how long its service may take to start.
settle_seconds=15

package=$(realpath "${1:?usage: start-package.sh <package.deb | package.rpm | package.AppImage>}")
work=$(mktemp -d "${TMPDIR:-/tmp}/start-package.XXXXXX")
work=$(realpath "$work")
app_pid=

# The ids of the processes running a file of this check's own: the app, its web view and its service.
ours() {
  local link
  for link in /proc/[0-9]*/exe; do
    case "$(readlink "$link" 2>/dev/null || true)" in
      "$work"/*) basename "$(dirname "$link")" ;;
    esac
  done
}

clean_up() {
  local status=$?
  trap - EXIT
  if [ -n "$app_pid" ]; then kill -- "-$app_pid" 2>/dev/null || true; fi
  ours | xargs -r kill 2>/dev/null || true
  for _ in $(seq 50); do
    if [ -z "$(ours)" ]; then break; fi
    sleep 0.1
  done
  ours | xargs -r kill -9 2>/dev/null || true
  if [ -n "$app_pid" ]; then kill -9 -- "-$app_pid" 2>/dev/null || true; fi
  if [ "$status" -ne 0 ]; then
    echo "--- what the app said:" >&2
    tail -n 40 "$work/app.log" >&2 2>/dev/null || true
    echo "--- its logs:" >&2
    find "$work/data" -name '*.log*' -type f -exec tail -n 40 {} + >&2 2>/dev/null || true
  fi
  rm -rf "${work:?}"
  exit "$status"
}
trap clean_up EXIT
trap 'exit 130' INT TERM

fail() {
  echo "$1" >&2
  exit 1
}

mkdir -p "$work"/{package,home,data,bin,runtime,tmp}
chmod 700 "$work/runtime"
case "$package" in
  *.deb) dpkg-deb -x "$package" "$work/package" ;;
  *.rpm)
    # Ubuntu 24.04's rpm2cpio ends in 1 after writing all of it; cpio refuses half of one.
    rpm2cpio "$package" > "$work/package.cpio" || true
    (cd "$work/package" && cpio --extract --make-directories --quiet < "$work/package.cpio")
    ;;
  *.AppImage)
    cp "$package" "$work/app.AppImage"
    chmod +x "$work/app.AppImage"
    # Only to read what it holds: it is started as the one file a person downloads.
    (cd "$work/tmp" && "$work/app.AppImage" --appimage-extract > /dev/null)
    mv "$work/tmp/squashfs-root/usr" "$work/package/usr"
    rm -rf "$work/tmp/squashfs-root"
    ;;
  *) fail "Not a package this check knows: $package" ;;
esac
# The launcher says which program the package starts.
launcher=$(find "$work/package/usr/share/applications" -name '*.desktop' | head -n 1)
[ -n "$launcher" ] || fail "The package has no launcher."
program=$(sed -n 's/^Exec=\([^ ]*\).*/\1/p' "$launcher" | head -n 1)
app="$work/package/usr/bin/$(basename "$program")"
[ -x "$app" ] || fail "The launcher starts $program, which is not in the package."

start=$app
# No FUSE needed: it unpacks itself under TMPDIR, which is this check's own.
if [ -f "$work/app.AppImage" ]; then start="$work/app.AppImage"; fi

# A process group of its own, so ending it ends everything the app started that did not leave it.
setsid env -u WAYLAND_DISPLAY -u AGENT_PANE_TOKEN \
  HOME="$work/home" \
  XDG_CONFIG_HOME="$work/home/.config" \
  XDG_DATA_HOME="$work/home/.local/share" \
  XDG_CACHE_HOME="$work/home/.cache" \
  XDG_STATE_HOME="$work/home/.local/state" \
  XDG_RUNTIME_DIR="$work/runtime" \
  AGENT_DATA_DIR="$work/data" \
  AGENT_CONFIG="$work/config.toml" \
  AGENT_SOCKET="start-package-$$" \
  AGENT_INSTALL_DIR="$work/bin" \
  APPIMAGE_EXTRACT_AND_RUN=1 \
  TMPDIR="$work/tmp" \
  GDK_BACKEND=x11 \
  dbus-run-session -- xvfb-run --auto-servernum "$start" > "$work/app.log" 2>&1 < /dev/null &
app_pid=$!

sleep "$settle_seconds"

app_runs=
for pid in $(ours); do
  # An AppImage runs the copy it unpacked.
  case "$(readlink "/proc/$pid/exe")" in
    "$app" | "$work/tmp/"*"/usr/bin/$(basename "$app")") app_runs=$pid ;;
  esac
done
[ -n "$app_runs" ] || fail "The app was not running after $settle_seconds seconds."

pid_file=$(find "$work/data" -name '*.pid' -type f | head -n 1)
[ -n "$pid_file" ] || fail "The app started no service: there is no pid file."
service_pid=$(cat "$pid_file")
case "$(readlink "/proc/$service_pid/exe" 2>/dev/null || true)" in
  "$work/bin/"*) ;;
  *) fail "The pid file names $service_pid, which is not the service this package installs." ;;
esac

echo "The app ran for $settle_seconds seconds (process $app_runs) with its own service (process $service_pid)."
