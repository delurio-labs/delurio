#!/usr/bin/env bash
# Installs a built app into a home of its own, has it run there once, removes it, and says what is left: the settings
# and the journal, and nothing else.
#   ci/install-local.sh <the built delurio-desktop>
set -euo pipefail
binary=$(realpath -e -- "$1")
cd "$(dirname "$0")/.."

home=$(mktemp -d)
trap 'rm -rf -- "$home"' EXIT
# a name that the entry has to quote
person="$home/a \$b 100%"
runtime=$home/run
mkdir -p "$person" "$runtime"
# cargo and rustup are the runner's, whoever's home it is
export CARGO_HOME=${CARGO_HOME:-$HOME/.cargo} RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup}
as_person() {
  env -u XDG_DATA_HOME -u XDG_STATE_HOME -u XDG_CONFIG_HOME -u XDG_CACHE_HOME -u DISPLAY -u WAYLAND_DISPLAY \
    HOME="$person" XDG_RUNTIME_DIR="$runtime" "$@"
}
files() { (cd "$home" && find . -type f -o -type s | LC_ALL=C sort); }
expect() {
  diff <(printf '%s\n' "${@:2}") <(files) || { echo "install-local: not the files that $1 leaves" >&2; exit 1; }
}

as_person ./install-local --binary "$binary"
installed=(
  "./a \$b 100%/.local/bin/delurio-desktop"
  "./a \$b 100%/.local/share/applications/io.delur.desktop.desktop"
  "./a \$b 100%/.local/share/doc/delurio-desktop/licences.html"
  "./a \$b 100%/.local/share/icons/hicolor/scalable/apps/io.delur.desktop.svg"
)
expect "an install" "${installed[@]}"
entry="$person/.local/share/applications/io.delur.desktop.desktop"
desktop-file-validate "$entry"
grep -qxF "Exec=\"$home/a \\\\\$b 100%%/.local/bin/delurio-desktop\"" "$entry"

# with no display it says why it ends, and has begun its log by then
if as_person "$person/.local/bin/delurio-desktop"; then
  echo "install-local: the app ran with no display" >&2
  exit 1
fi
state="$person/.local/state/delurio"
[ -s "$state/log/desktop.log" ]

# what a longer use leaves
mkdir -p "$state/journal/shop" "$state/crashes" "$person/.config/delurio"
touch "$state/journal/shop/a.edits" "$person/.config/delurio/desktop.toml"
touch "$state/crashes/1.txt" "$state/log/desktop.1.log" "$state/recent.json" "$state/usage.json"

# nothing is touched while it runs
before=$(files)
exec 9<>"$runtime/delurio/desktop.lock"
flock --nonblock 9
for how in --uninstall "--binary $binary"; do
  # shellcheck disable=SC2086 # two words
  if as_person ./install-local $how; then
    echo "install-local: it went on beside a running app" >&2
    exit 1
  fi
done
exec 9>&-
[ "$before" = "$(files)" ]

as_person ./install-local --binary "$binary" # over the earlier one
as_person ./install-local --uninstall
expect "an uninstall" "./a \$b 100%/.config/delurio/desktop.toml" \
  "./a \$b 100%/.local/state/delurio/journal/shop/a.edits"
[ ! -e "$runtime/delurio" ]
as_person ./install-local --uninstall # and once more, with nothing there
echo "install-local: installed, run, and removed"
