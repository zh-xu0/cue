#!/usr/bin/env bash
# Tests, builds and publishes a GitHub release of the version in Cargo.toml.
# Usage: scripts/release.sh notes.md
set -euo pipefail
notes="$(realpath "${1:?Usage: scripts/release.sh notes.md}")"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[ -s "$notes" ] || { echo "$notes is missing or empty" >&2; exit 1; }

tag="v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
commit="$(git rev-parse HEAD)"

[ -z "$(git status --porcelain)" ] || { echo "Commit your changes first." >&2; exit 1; }
git fetch --quiet --tags origin
[ "$commit" = "$(git rev-parse origin/main)" ] || { echo "Push main first, so the release matches the code on GitHub." >&2; exit 1; }
if git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null; then
    echo "$tag already exists. Raise the version in Cargo.toml." >&2
    exit 1
fi

cargo test --locked
CUE_RELEASE=1 scripts/package-windows.sh
gh release create "$tag" dist/CUE-windows.zip dist/CUE-windows.zip.sha256 --target "$commit" --title "CUE ${tag#v}" --notes-file "$notes"
