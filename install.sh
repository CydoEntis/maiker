#!/bin/sh
# Install the app on macOS or Linux (any distro, Omarchy / Arch included).
#
#   Public repo:   curl -fsSL https://raw.githubusercontent.com/<REPO>/main/install.sh | sh
#   Private repo:  gh api -H "Accept: application/vnd.github.raw" repos/<REPO>/contents/install.sh | sh
#   With the desktop app too (x86-64 Linux):  curl -fsSL <the same address> | sh -s -- --desktop
#
# Settings (environment variables; the prefix is generic, not the app's name, ADR 0012):
#   AGENT_VERSION      a tag such as v0.1.0 (default: the latest release)
#   AGENT_INSTALL_DIR  where the binary goes (default: ~/.local/bin)
#   AGENT_NO_INTEGRATE set to 1 to leave your agents' config alone (no `<app> integrate`)
#   AGENT_DESKTOP      set to 1 (or pass --desktop) to install the desktop app too, with an entry in
#                      the application launcher: Linux x86-64 only
#   AGENT_APP_DIR      where the desktop app's file goes (default: ~/Applications)
#   AGENT_FROM         a folder holding a release's files, used in place of downloading them (the
#                      release workflow tries a release this way before publishing it)
# The old prefix (MAITTY_) still works when the new name is not set.
set -eu

# The app's command and where it is released: the only place this script names it (ADR 0008).
APP="maiker"
REPO="CydoEntis/maiker"
# The desktop app's name as its release files and launcher entry spell it.
PRODUCT="Maiker"

# The prefix of the app's environment variables, and the one it had before (still read).
ENV_PREFIX="AGENT"
OLD_ENV_PREFIX="MAITTY"
# setting NAME: the value of <ENV_PREFIX>_NAME, else of <OLD_ENV_PREFIX>_NAME, else empty.
setting() { eval "printf '%s' \"\${${ENV_PREFIX}_$1:-\${${OLD_ENV_PREFIX}_$1:-}}\""; }
VERSION="$(setting VERSION)"
DIR="$(setting INSTALL_DIR)"
DIR="${DIR:-$HOME/.local/bin}"
NO_INTEGRATE="$(setting NO_INTEGRATE)"
FROM="$(setting FROM)"
DESKTOP="$(setting DESKTOP)"
APP_DIR="$(setting APP_DIR)"
APP_DIR="${APP_DIR:-$HOME/Applications}"

say() { printf '%s\n' "$*"; }
fail() { say "$APP install: $*" >&2; exit 1; }

for arg in "$@"; do
  case "$arg" in
    --desktop) DESKTOP=1 ;;
    *) fail "unknown option $arg (the only one is --desktop)" ;;
  esac
done

case "$(uname -s)" in
  Linux) os=unknown-linux-musl ;;
  Darwin) os=apple-darwin ;;
  *) fail "this script is for macOS and Linux; on Windows use install.ps1" ;;
esac
case "$(uname -m)" in
  x86_64 | amd64) arch=x86_64 ;;
  aarch64 | arm64) arch=aarch64 ;;
  *) fail "no build for $(uname -m) yet; build from source with: cargo install --git https://github.com/$REPO maiker" ;;
esac
target="$arch-$os"
asset="$APP-$target.tar.gz"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT

# A private repo needs the GitHub CLI (signed in); a public one downloads directly. A gh call
# that fails (an expired sign-in, one that cannot see this repo) falls back to the direct download.
fetch() {
  if [ -n "$FROM" ]; then
    cp "$FROM/$1" "$tmp/$1" || fail "no $1 in $FROM"
    return 0
  fi
  if command -v gh >/dev/null 2>&1 && gh auth status >/dev/null 2>&1; then
    if [ -n "$VERSION" ]; then
      gh release download "$VERSION" -R "$REPO" -p "$1" -D "$tmp" --clobber && return 0
    else
      gh release download -R "$REPO" -p "$1" -D "$tmp" --clobber && return 0
    fi
    say "gh couldn't download $1; trying the direct download..."
  fi
  if [ -n "$VERSION" ]; then
    url="https://github.com/$REPO/releases/download/$VERSION/$1"
  else
    url="https://github.com/$REPO/releases/latest/download/$1"
  fi
  curl -fsSL "$url" -o "$tmp/$1" || fail "couldn't download $1 (a private repo needs the GitHub CLI: gh auth login)"
}

say "Downloading $APP for ${target}..."
fetch "$asset"
fetch sha256sums.txt

# verify NAME: the downloaded file NAME is the one sha256sums.txt lists.
verify() {
  expected="$(grep " $1\$" "$tmp/sha256sums.txt" | cut -d' ' -f1)"
  [ -n "$expected" ] || fail "no checksum for $1"
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$tmp/$1" | cut -d' ' -f1)"
  else
    actual="$(shasum -a 256 "$tmp/$1" | cut -d' ' -f1)"
  fi
  [ "$expected" = "$actual" ] || fail "checksum mismatch for $1"
}
verify "$asset"

tar -xzf "$tmp/$asset" -C "$tmp"
mkdir -p "$DIR"
# A running copy keeps working: the new file replaces the old one in one step.
# The service and command-line tools ($APP), and the terminal UI ($APP-tui) beside it. An archive
# from before the terminal UI was its own program has only the first.
for program in "$APP" "$APP-tui"; do
  [ -f "$tmp/$APP-$target/$program" ] || continue
  cp "$tmp/$APP-$target/$program" "$DIR/.$program.new"
  chmod 755 "$DIR/.$program.new"
  mv -f "$DIR/.$program.new" "$DIR/$program"
  if [ "$(uname -s)" = Darwin ]; then
    xattr -d com.apple.quarantine "$DIR/$program" 2>/dev/null || true
  fi
done
say "Installed $("$DIR/$APP" --version) to $DIR/$APP"
[ -f "$DIR/$APP-tui" ] && say "and its terminal UI to $DIR/$APP-tui"

# The desktop app as an AppImage, which a browser would save without the right to run, and an entry in the
# launcher so it opens from a search. A failure ends the install: it was asked for.
install_desktop() {
  if [ "$(uname -s)" != Linux ] || [ "$arch" != x86_64 ]; then
    say "The desktop app is built for x86-64 Linux only; left it out."
    return 0
  fi
  version="$("$DIR/$APP" --version | awk '{print $NF}')"
  image="${PRODUCT}_${version}_amd64.AppImage"
  say ""
  say "Downloading the desktop app..."
  fetch "$image"
  verify "$image"
  mkdir -p "$APP_DIR"
  chmod 755 "$tmp/$image"
  # A running copy keeps working: the new file replaces the old one in one step.
  cp "$tmp/$image" "$APP_DIR/.$PRODUCT.new"
  mv -f "$APP_DIR/.$PRODUCT.new" "$APP_DIR/$PRODUCT.AppImage"

  data="${XDG_DATA_HOME:-$HOME/.local/share}"
  mkdir -p "$data/applications" "$data/icons/hicolor/256x256/apps"
  # The icon is inside the AppImage; reading it needs no FUSE. Without one the entry still works.
  (cd "$tmp" && "$APP_DIR/$PRODUCT.AppImage" --appimage-extract '*.png' >/dev/null 2>&1 \
    && cp "$(ls squashfs-root/*.png | head -n 1)" "$data/icons/hicolor/256x256/apps/$APP.png") || true
  cat >"$data/applications/$APP.desktop" <<EOF
[Desktop Entry]
Type=Application
Name=$PRODUCT
Comment=Run and watch many coding agents
Exec="$APP_DIR/$PRODUCT.AppImage"
Icon=$APP
Terminal=false
Categories=Development;
EOF
  update-desktop-database "$data/applications" >/dev/null 2>&1 || true
  say "Installed the desktop app to $APP_DIR/$PRODUCT.AppImage: search for $PRODUCT in your launcher."
  say "If it does not open, it needs FUSE 2 (Arch: pacman -S fuse2; Debian, Ubuntu: apt install libfuse2)."
}
if [ "$DESKTOP" = 1 ]; then install_desktop; fi

# Status hooks and MCP for every agent installed here; a failure must not fail the install.
say ""
if [ "$NO_INTEGRATE" = 1 ]; then
  say "Left your agents alone (${ENV_PREFIX}_NO_INTEGRATE=1); run '$APP integrate' to connect them."
else
  say "Connecting your agents (set ${ENV_PREFIX}_NO_INTEGRATE=1 to skip)..."
  # Its own stdin: under `curl | sh` the shell's is the rest of this script.
  "$DIR/$APP" integrate </dev/null || say "Warning: some agents weren't connected; run '$APP integrate' to retry."
fi

# What is connected and what is not, so a problem shows now and not at first launch. It only
# reports; a failing check must not fail the install.
say ""
say "Checking your setup ('$APP doctor')..."
"$DIR/$APP" doctor </dev/null || true

# Another program of the same name found first on PATH?
found="$(command -v "$APP" 2>/dev/null || true)"
if [ -n "$found" ] && [ "$found" != "$DIR/$APP" ]; then
  say ""
  say "Note: '$found' comes first on your PATH, a different program."
  say "Give this one its own name, e.g. add to your shell's rc file:"
  say "  alias ${APP}2='$DIR/$APP'"
fi

case ":$PATH:" in
  *":$DIR:"*) ;;
  *)
    say ""
    say "$DIR isn't on your PATH yet. Add this to ~/.bashrc, ~/.zshrc or your shell's rc:"
    say "  export PATH=\"$DIR:\$PATH\""
    ;;
esac

say ""
say "Next: run '$APP-tui' for the terminal UI. Agents that were already running load the hooks when restarted: '$APP reload-agents' does it for the idle ones. '$APP doctor' checks your setup."
say "If $APP was already running, just run $APP-tui: it restarts the service onto the new version (agents resume)."
