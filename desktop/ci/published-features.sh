#!/usr/bin/env bash
# Fails when a published build of the desktop has `driver` or `test-support` among the features of any crate in it.
# gpui-kit's `driver` takes commands that read the window and press its buttons; `test-support` is what it stands on.
# The tests turn `test-support` on for themselves, as a dev-dependency, which a build never sees.
#   ci/published-features.sh [cargo's own feature flags of the build, such as --features x]
set -euo pipefail
cd "$(dirname "$0")/.."

# every crate of the build on any platform, each with the features the build turns on: `gpui-kit v1.0.0 [assets,x11]`
features=$(cargo tree --locked --package delurio-desktop --edges normal,build --target all --prefix none \
  --format '{p} [{f}]' "$@" | sort -u)

# a listing that lost the app's own dependency proves nothing
grep -q '^gpui-kit v' <<<"$features" || { echo "published-features: gpui-kit is not in the build's tree" >&2; exit 2; }

if found=$(grep -E '[[,](driver|test-support)[],]' <<<"$features"); then
  printf 'published-features: a published build may not have driver or test-support:\n%s\n' "$found" >&2
  exit 1
fi
echo "published-features: no driver, no test-support"
