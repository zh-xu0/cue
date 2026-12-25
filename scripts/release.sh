#!/usr/bin/env bash
# Tests, builds and publishes a GitHub release of the version in Cargo.toml.
# Usage: scripts/release.sh dist/notes.md
set -euo pipefail
notes="$(realpath "${1:?Usage: scripts/release.sh dist/notes.md}")"
cd "$(dirname "${BASH_SOURCE[0]}")/.."
[ -s "$notes" ] || { echo "$notes is missing or empty" >&2; exit 1; }

tag="v$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
zip="CUE-${tag#v}-windows.zip"
commit="$(git rev-parse HEAD)"

[ -z "$(git status --porcelain)" ] || { echo "Commit your changes first." >&2; exit 1; }
git fetch --quiet --tags origin
[ "$commit" = "$(git rev-parse origin/main)" ] || { echo "Push main first, so the release matches the code on GitHub." >&2; exit 1; }
if git rev-parse --quiet --verify "refs/tags/$tag" >/dev/null; then
    echo "$tag already exists. Raise the version in Cargo.toml." >&2
    exit 1
fi

grep -qF "/$tag/$zip" "$notes" || { echo "The download link in $notes has to be https://github.com/zh-xu0/CUE/releases/download/$tag/$zip" >&2; exit 1; }

# The source of the ffmpeg in the zip has a release of its own, which only changes with ffmpeg.
source="ffmpeg-$(sed -n 's/^commit=\(.\{10\}\).*/\1/p' scripts/ffmpeg-source.sh)"
file="dist/ffmpeg-source/$source-source.tar.xz"
if ! gh release view "$source" >/dev/null 2>&1; then
    (cd dist/ffmpeg-source && sha256sum -c --quiet "$source-source.tar.xz.sha256") || { echo "Run scripts/ffmpeg-source.sh first." >&2; exit 1; }
fi

cargo test --locked
CUE_RELEASE=1 scripts/package-windows.sh
if ! gh release view "$source" >/dev/null 2>&1; then
    # Never the latest release, because CUE looks there for updates. The tag goes on
    # the first commit, because "git describe" in the README must not find it.
    gh release create "$source" "$file" "$file.sha256" --latest=false --target "$(git rev-list --max-parents=0 HEAD)" \
        --title "Source code of FFmpeg ${source#ffmpeg-}" \
        --notes "The source code of the FFmpeg in the Windows version of CUE, and of every library inside it. You do not need this to use CUE: get [the latest version](https://github.com/zh-xu0/CUE/releases/latest) instead."
fi
gh release create "$tag" "dist/$zip" "dist/$zip.sha256" --target "$commit" --latest --title "CUE ${tag#v}" --notes-file "$notes"
