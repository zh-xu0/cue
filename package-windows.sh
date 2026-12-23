#!/usr/bin/env bash
# Builds dist/CUE-windows.zip: the app plus the helper programs it needs.
# Needs: rustup target add x86_64-pc-windows-gnu, mingw-w64-gcc, curl, unzip, bsdtar.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")"
target=x86_64-pc-windows-gnu
cache=dist/cache
out=dist/CUE
mkdir -p "$cache"

# Keep the folder names of this computer out of the app, since the zip is public.
sep=$'\x1f'
flags="--remap-path-prefix=$PWD=/cue"
flags+="$sep--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
flags+="$sep--remap-path-prefix=${CARGO_TARGET_DIR:-$PWD/target}=/target"
CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --release --target "$target" --bin cue
exe="${CARGO_TARGET_DIR:-target}/$target/release/cue.exe"

whisper="$cache/whisper-b5907.zip"
[ -f "$whisper" ] || curl -fL --progress-bar -o "$whisper" \
    https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip
echo "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b  $whisper" | sha256sum -c --quiet

# The shared build keeps ffmpeg and ffprobe from each carrying their own copy.
name=ffmpeg-n9.1-latest-win64-gpl-shared-9.1
base=https://github.com/BtbN/FFmpeg-Builds/releases/download/latest
if [ ! -f "$cache/$name.zip" ]; then
    curl -fL -sS -o "$cache/sums" "$base/checksums.sha256"
    curl -fL --progress-bar -o "$cache/$name.part" "$base/$name.zip"
    want="$(awk -v n="$name.zip" '$2 == n || $2 == "*" n { print $1 }' "$cache/sums")"
    echo "$want  $cache/$name.part" | sha256sum -c --quiet
    mv "$cache/$name.part" "$cache/$name.zip"
fi

rm -rf "$out" dist/CUE-windows.zip
mkdir -p "$out/tools" "$out/licences"
cp "$exe" "$out/CUE.exe"
unzip -qjo "$cache/$name.zip" "$name/bin/ffmpeg.exe" "$name/bin/ffprobe.exe" "$name/bin/*.dll" -d "$out/tools"
unzip -qjo "$cache/$name.zip" "$name/LICENSE.txt" -d "$out/licences"
mv "$out/licences/LICENSE.txt" "$out/licences/ffmpeg-GPL.txt"
unzip -qjo "$whisper" "Release/whisper-cli.exe" "Release/whisper.dll" "Release/ggml*.dll" -d "$out/tools"
cp LICENSE "$out/licences/CUE-GPL.txt"
# The GPL also asks for a pointer to the source of CUE itself.
[ -z "$(git status --porcelain)" ] || echo "Warning: uncommitted changes, so CUE-source.txt will not match this build" >&2
cat > "$out/licences/CUE-source.txt" <<TXT
CUE, Copyright (C) 2026 Zachary Xu, under the GNU GPL, version 3 or later.
Source code of this copy: https://github.com/zh-xu0/cue/tree/$(git rev-parse HEAD)
TXT
cp CREDITS.md "$out/licences/CREDITS.txt"
cp THIRD-PARTY-LICENCES.txt licences/*.txt "$out/licences/"
# The GPL asks for a pointer to the exact source of the ffmpeg that is included.
version="$(LC_ALL=C grep -aoE 'n9\.1[-.0-9a-z]*-[0-9]{8}' "$out/tools/avutil-61.dll" | head -1)"
[ -n "$version" ] || { echo "could not read the ffmpeg version" >&2; exit 1; }
cat > "$out/licences/ffmpeg-source.txt" <<TXT
FFmpeg $version, by the FFmpeg developers, under the GNU GPL version 3.
It is an unmodified copy of $name from
https://github.com/BtbN/FFmpeg-Builds

FFmpeg source code:             https://github.com/FFmpeg/FFmpeg (the code after "g" above is the commit)
Build scripts and library list: https://github.com/BtbN/FFmpeg-Builds
The build also contains libass, x264 and other libraries, each under its own
licence. The build scripts give the source and exact version of each one.
TXT
sed 's/$/\r/' assets/windows-readme.txt > "$out/READ ME.txt"
(cd dist && bsdtar --format zip -cf CUE-windows.zip CUE)
ls -lh dist/CUE-windows.zip
