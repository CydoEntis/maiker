//! The fixed scripts the ssh lines run on another machine. They are constants: the destination
//! and the byte count reach the install script as positional arguments, never as part of its text.

/// Run on the far side as `sh -c <this> sh`.
pub const PLATFORM_SCRIPT: &str = "printf '%s\\n' maitty-platform; uname -sm";

/// Where the far side's login shell finds the app, for `doctor`: a fixed script, so nothing a
/// person or a machine supplies can reach the remote shell.
pub const WHERE_SCRIPT: &str = concat!("command -v ", env!("APP_COMMAND"));

/// Runs the app by its bare name with the folder `machine update` installs to
/// (`remote_install::DEFAULT_DESTINATION`) first on PATH. A shell ssh starts without a terminal
/// often has no `~/.local/bin` on its PATH, so a fresh install would not be found; first, so the
/// file just installed wins over an older copy elsewhere. Its arguments are the program and
/// what it is given.
pub const FIND_INSTALLED_SCRIPT: &str = r#"PATH="$HOME/.local/bin:$PATH"; export PATH; exec "$@""#;

/// `$1` is the destination (a leading `~/` is the far side's home), `$2` the byte count
/// expected on stdin. The new file is written beside the destination so the final `mv` is a
/// rename, and is made executable by its owner alone until it has run `--version`.
pub const INSTALL_SCRIPT: &str = concat!(
    "umask 077\n",
    "dest=$1\n",
    "want=$2\n",
    "case $dest in\n",
    "  \"~/\"*) dest=$HOME/$(printf '%s' \"$dest\" | cut -c3-) ;;\n",
    "esac\n",
    "[ ! -d \"$dest\" ] || exit 72\n",
    "dir=$(dirname -- \"$dest\")\n",
    "mkdir -p -- \"$dir\" || exit 72\n",
    "tmp=$(mktemp \"$dir/.",
    env!("APP_COMMAND"),
    "-new.XXXXXX\") || exit 72\n",
    "trap 'rm -f -- \"$tmp\"' EXIT\n",
    "trap 'exit 72' HUP INT TERM\n",
    "cat > \"$tmp\" || exit 72\n",
    "got=$(wc -c < \"$tmp\" | tr -d ' ')\n",
    "[ \"$got\" = \"$want\" ] || exit 70\n",
    "chmod 700 -- \"$tmp\" || exit 72\n",
    "case $(\"$tmp\" --version 2>/dev/null) in\n",
    "  \"",
    env!("APP_COMMAND"),
    " \"*) ;;\n",
    "  *) exit 71 ;;\n",
    "esac\n",
    "chmod 755 -- \"$tmp\" || exit 72\n",
    "mv -f -- \"$tmp\" \"$dest\" || exit 72\n",
    "echo OK\n",
);



/// Prints one regular file from the far side: `GET_MARKER`, its size in bytes, then exactly
/// that many bytes. `$1` is the path (a leading `~/` is the far side's home), `$2` the most
/// bytes it may have. It reads and signals nothing else, and writes nothing.
pub const GET_SCRIPT: &str = concat!(
    "path=$1\n",
    "max=$2\n",
    "case $path in\n",
    "  \"~/\"*) path=$HOME/$(printf '%s' \"$path\" | cut -c3-) ;;\n",
    "esac\n",
    "[ -e \"$path\" ] || exit 73\n",
    "[ -f \"$path\" ] || exit 74\n",
    "[ -r \"$path\" ] || exit 75\n",
    "size=$(wc -c < \"$path\" | tr -d ' ') || exit 75\n",
    "[ \"$size\" -le \"$max\" ] || exit 76\n",
    "printf '%s\\n%s\\n' '",
    env!("APP_COMMAND"),
    "-get' \"$size\"\n",
    "cat -- \"$path\" || exit 77\n",
);



/// Prints what is in one folder of the far side, and changes nothing. `$1` is the folder (empty
/// or `~` is the far side's home, a leading `~/` is below it), `$2` the most bytes it may print.
/// Output, at most `$2` bytes in all: `LIST_MARKER` and a line break, the folder's resolved path
/// and a NUL, each sub-folder's full path and a NUL, `LIST_FILES_MARKER` and a NUL, then every
/// other entry's full path and a NUL.
pub const LIST_SCRIPT: &str = concat!(
    "dir=$1\n",
    "max=$2\n",
    "case $dir in\n",
    "  '') dir=$HOME ;;\n",
    "  '~') dir=$HOME ;;\n",
    "  \"~/\"*) dir=$HOME/$(printf '%s' \"$dir\" | cut -c3-) ;;\n",
    "esac\n",
    "[ -e \"$dir\" ] || exit 73\n",
    "[ -d \"$dir\" ] || exit 74\n",
    "[ -r \"$dir\" ] || exit 75\n",
    "dir=$(cd -- \"$dir\" && pwd -P) || exit 75\n",
    "( printf '%s\\n' '",
    env!("APP_COMMAND"),
    "-list'\n",
    "  printf '%s\\0' \"$dir\"\n",
    "  find \"$dir\" -mindepth 1 -maxdepth 1 -type d -print0\n",
    "  printf '",
    env!("APP_COMMAND"),
    "-list-files\\0'\n",
    "  find \"$dir\" -mindepth 1 -maxdepth 1 ! -type d -print0 ) | head -c \"$max\"\n",
);




/// Prints the paths of the regular files below one folder of the far side, for a search, and
/// changes nothing. `$1` is the folder (empty or `~` is the far side's home, a leading `~/` is
/// below it), `$2` the most bytes it may print. Folders that are never worth searching (`.git`,
/// `node_modules`, build output, caches) are skipped, symlinks are not followed, and nothing
/// deeper than `INDEX_DEPTH` is listed. Output, at most `$2` bytes in all: `INDEX_MARKER` and a
/// line break, the folder's resolved path and a NUL, then each file's full path and a NUL.
pub const INDEX_SCRIPT: &str = concat!(
    "dir=$1\n",
    "max=$2\n",
    "case $dir in\n",
    "  '') dir=$HOME ;;\n",
    "  '~') dir=$HOME ;;\n",
    "  \"~/\"*) dir=$HOME/$(printf '%s' \"$dir\" | cut -c3-) ;;\n",
    "esac\n",
    "[ -e \"$dir\" ] || exit 73\n",
    "[ -d \"$dir\" ] || exit 74\n",
    "[ -r \"$dir\" ] || exit 75\n",
    "dir=$(cd -- \"$dir\" && pwd -P) || exit 75\n",
    "( printf '%s\\n' '",
    env!("APP_COMMAND"),
    "-index'\n",
    "  printf '%s\\0' \"$dir\"\n",
    "  find \"$dir\" -mindepth 1 -maxdepth 6 ",
    "\\( -name .git -o -name node_modules -o -name target -o -name dist -o -name build ",
    "-o -name .cache -o -name __pycache__ -o -name .venv \\) -prune -o -type f -print0 ",
    ") | head -c \"$max\"\n",
);



/// Prints one folder of the far side as an uncompressed tar archive, and changes nothing. `$1` is
/// the folder (a leading `~/` is the far side's home). Output: `FOLDER_MARKER` and a line break,
/// then the archive, whose one top-level entry is the folder's own name. `tar -h` follows
/// symlinks, and GNU tar's `--hard-dereference` keeps a link to a file that is also in the folder
/// from becoming a hard link entry, which the receiver refuses, so the archive holds only files and
/// folders. The size is not known first: the
/// receiver enforces its cap on the bytes that arrive. The root folder is refused.
pub const FOLDER_SCRIPT: &str = concat!(
    "dir=$1\n",
    "case $dir in\n",
    "  \"~/\"*) dir=$HOME/$(printf '%s' \"$dir\" | cut -c3-) ;;\n",
    "esac\n",
    "[ -e \"$dir\" ] || exit 73\n",
    "[ -d \"$dir\" ] || exit 74\n",
    "[ -r \"$dir\" ] || exit 75\n",
    "[ -x \"$dir\" ] || exit 75\n",
    "dir=$(cd -- \"$dir\" && pwd -P) || exit 75\n",
    "[ \"$dir\" != / ] || exit 74\n",
    "parent=$(dirname -- \"$dir\")\n",
    "name=$(basename -- \"$dir\")\n",
    "printf '%s\\n' '",
    env!("APP_COMMAND"),
    "-folder'\n",
    "opts=\n",
    "tar --help 2>/dev/null | grep -q -e --hard-dereference && opts=--hard-dereference\n",
    "exec tar -chf - $opts -C \"$parent\" -- \"$name\"\n",
);

/// The line the paste script prints before the path, so text a login shell prints first (a
/// banner, a message of the day) is never taken for it.
pub const PASTE_MARKER: &str = concat!(env!("APP_COMMAND"), "-paste");

/// Keeps a pasted image or a sent file (ADR 0007, 0055) on the far side. `$1` is the file's name (letters, digits, `.`, `_`
/// and `-`, not starting with a dot), `$2` the byte count expected on stdin. The file goes in
/// the app's folder in the far side's cache, which must belong to the user running the script
/// (a folder someone else owns is refused), readable by its owner alone, and is written beside
/// its place and renamed into it so a half-sent file is never there. Pastes older than a week
/// are cleared out, and so are half-sent files a killed upload left behind (older than a day). It
/// prints `PASTE_MARKER` and then the file's absolute path.
pub const PASTE_SCRIPT: &str = concat!(
    "umask 077\n",
    "name=$1\n",
    "want=$2\n",
    "case $name in\n",
    "  ''|.*|*[!A-Za-z0-9._-]*) exit 72 ;;\n",
    "esac\n",
    "case ${XDG_CACHE_HOME:-} in\n",
    "  /*) base=$XDG_CACHE_HOME ;;\n",
    "  *) base=${HOME:-}/.cache ;;\n",
    "esac\n",
    "case $base in\n",
    "  /*) ;;\n",
    "  *) exit 72 ;;\n",
    "esac\n",
    "dir=$base/",
    env!("APP_COMMAND"),
    "/pastes\n",
    "mkdir -p -- \"$dir\" || exit 72\n",
    "[ -O \"$dir\" ] || exit 72\n",
    "find \"$dir\" -type f -name 'paste-*' -mtime +7 -exec rm -f {} + 2>/dev/null\n",
    "find \"$dir\" -type f -name '.new.*' -mtime +1 -exec rm -f {} + 2>/dev/null\n",
    "tmp=$(mktemp \"$dir/.new.XXXXXX\") || exit 72\n",
    "trap 'rm -f -- \"$tmp\"' EXIT\n",
    "trap 'exit 72' HUP INT TERM\n",
    "cat > \"$tmp\" || exit 72\n",
    "got=$(wc -c < \"$tmp\" | tr -d ' ')\n",
    "[ \"$got\" = \"$want\" ] || exit 70\n",
    "mv -f -- \"$tmp\" \"$dir/$name\" || exit 72\n",
    "printf '%s\\n%s\\n' '",
    env!("APP_COMMAND"),
    "-paste' \"$dir/$name\"\n",
);

/// Keeps a folder sent from this computer (ADR 0007), as a tar archive on stdin. `$1` is the name
/// the folder is kept under (letters, digits, `.`, `_` and `-`, not starting with a dot), `$2` the
/// byte count expected on stdin. Like `PASTE_SCRIPT` it works in the app's private cache folder,
/// which must belong to the user running it: the archive is saved, its size checked, unpacked
/// into a fresh private folder (never with the sender's owners), which must then hold exactly one
/// folder, and that folder is renamed into its place so a half-sent folder is never there. Old
/// sent folders are cleared out after a week. It prints `PASTE_MARKER` and the folder's path.
pub const PUT_FOLDER_SCRIPT: &str = concat!(
    "umask 077\n",
    "name=$1\n",
    "want=$2\n",
    "case $name in\n",
    "  ''|.*|*[!A-Za-z0-9._-]*) exit 72 ;;\n",
    "esac\n",
    "case ${XDG_CACHE_HOME:-} in\n",
    "  /*) base=$XDG_CACHE_HOME ;;\n",
    "  *) base=${HOME:-}/.cache ;;\n",
    "esac\n",
    "case $base in\n",
    "  /*) ;;\n",
    "  *) exit 72 ;;\n",
    "esac\n",
    "dir=$base/",
    env!("APP_COMMAND"),
    "/pastes\n",
    "mkdir -p -- \"$dir\" || exit 72\n",
    "[ -O \"$dir\" ] || exit 72\n",
    "find \"$dir\" -mindepth 1 -maxdepth 1 -type d -name 'paste-*' -mtime +7 -exec rm -rf {} + 2>/dev/null\n",
    "find \"$dir\" -mindepth 1 -maxdepth 1 -name '.new.*' -mtime +1 -exec rm -rf {} + 2>/dev/null\n",
    "[ ! -e \"$dir/$name\" ] || exit 72\n",
    "tmp=$(mktemp \"$dir/.new.XXXXXX\") || exit 72\n",
    "work=$(mktemp -d \"$dir/.new.XXXXXX\") || exit 72\n",
    "trap 'rm -rf -- \"$tmp\" \"$work\"' EXIT\n",
    "trap 'exit 72' HUP INT TERM\n",
    "cat > \"$tmp\" || exit 72\n",
    "got=$(wc -c < \"$tmp\" | tr -d ' ')\n",
    "[ \"$got\" = \"$want\" ] || exit 70\n",
    "tar -xf \"$tmp\" -C \"$work\" --no-same-owner || exit 73\n",
    "count=0\n",
    "for entry in \"$work\"/* \"$work\"/.[!.]* \"$work\"/..?*; do\n",
    "  [ -e \"$entry\" ] || [ -L \"$entry\" ] || continue\n",
    "  count=$((count + 1))\n",
    "  only=$entry\n",
    "done\n",
    "[ \"$count\" = 1 ] || exit 73\n",
    "[ -d \"$only\" ] || exit 73\n",
    "mv -- \"$only\" \"$dir/$name\" || exit 72\n",
    "printf '%s\\n%s\\n' '",
    env!("APP_COMMAND"),
    "-paste' \"$dir/$name\"\n",
);

#[cfg(test)]
mod script_text_tests {
    use super::*;


    #[test]
    fn the_script_checks_the_count_then_unpacks_into_a_private_folder_and_signals_nothing() {
        for word in ["kill", "pkill", "killall", "pgrep", "systemctl"] {
            assert!(!PUT_FOLDER_SCRIPT.contains(word), "{word}");
        }
        assert!(PUT_FOLDER_SCRIPT.contains("name=$1") && PUT_FOLDER_SCRIPT.contains("want=$2"));
        let counted = PUT_FOLDER_SCRIPT.find("wc -c").unwrap();
        let unpacked = PUT_FOLDER_SCRIPT.find("tar -xf").unwrap();
        let moved = PUT_FOLDER_SCRIPT.find("mv -- \"$only\"").unwrap();
        assert!(counted < unpacked && unpacked < moved, "check the size, unpack, then move into place");
        assert!(PUT_FOLDER_SCRIPT.contains("--no-same-owner"), "the sender's owners are never applied");
        assert!(PUT_FOLDER_SCRIPT.contains("umask 077"));
        assert!(PUT_FOLDER_SCRIPT.contains("[ -O \"$dir\" ] || exit 72"), "a cache folder someone else owns is refused");
    }
}
