#!/usr/bin/env bash
# Builds dist/CUE-1.4.0-windows.zip, with the version in Cargo.toml: the app plus the helper programs it needs.
# Needs: rustup target add x86_64-pc-windows-gnu, mingw-w64-gcc, cmake, curl, unzip, bsdtar.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
target=x86_64-pc-windows-gnu
cache=dist/cache
out=dist/CUE
# CUE looks for this name when it updates.
zip="CUE-$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)-windows.zip"
mkdir -p "$cache"

# Keep the folder names of this computer out of the app, since the zip is public.
sep=$'\x1f'
flags="--remap-path-prefix=$PWD=/cue"
flags+="$sep--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
flags+="$sep--remap-path-prefix=${CARGO_TARGET_DIR:-$PWD/target}=/target"
CARGO_ENCODED_RUSTFLAGS="$flags" cargo build --locked --release --target "$target" --bin CUE
exe="${CARGO_TARGET_DIR:-target}/$target/release/CUE.exe"

# fetch FILE URL SHA256: downloads a file once and checks it every time.
fetch() {
    if [ ! -f "$1" ]; then
        curl -fL --progress-bar -o "$1.part" "$2"
        mv "$1.part" "$1"
    fi
    if ! echo "$3  $1" | sha256sum -c --quiet; then
        echo "$1 is not the expected file. Delete it and try again." >&2
        exit 1
    fi
}

# whisper-cli is built here, because the ready-made one only runs where the
# Microsoft Visual C++ runtime happens to be installed.
fetch "$cache/whisper-b5907.tar.gz" \
    https://github.com/ggml-org/whisper.cpp/archive/refs/tags/b5907.tar.gz \
    6896da37782405144d9c26160d51bac9eca265dfe6b15c744b25342aa46fd56b
speech="$cache/whisper-b5907"
if [ ! -f "$speech/done" ]; then
    # Built outside this folder, whose name may have spaces that make cannot take.
    work="$(mktemp -d)"
    trap 'rm -rf "$work"' EXIT
    mkdir "$work/src"
    tar xzf "$cache/whisper-b5907.tar.gz" -C "$work/src" --strip-components=1
    # Windows does not line up the stack for AVX, hence the flag for the assembler.
    # The compiler's own libraries go inside each file, and stay private to it.
    flags="-Wa,-muse-unaligned-vector-move -ffile-prefix-map=$work/src=whisper.cpp"
    own="-static -s -Wl,--exclude-libs,libgcc.a:libgcc_eh.a:libstdc++.a:libwinpthread.a:libpthread.a:libmingwex.a:libmingw32.a"
    cmake -G "Unix Makefiles" -S "$work/src" -B "$work/build" -DCMAKE_BUILD_TYPE=Release \
        -DCMAKE_SYSTEM_NAME=Windows -DCMAKE_SYSTEM_PROCESSOR=AMD64 \
        -DCMAKE_C_COMPILER=x86_64-w64-mingw32-gcc -DCMAKE_CXX_COMPILER=x86_64-w64-mingw32-g++ \
        -DCMAKE_RC_COMPILER=x86_64-w64-mingw32-windres -DCMAKE_C_FLAGS="$flags" -DCMAKE_CXX_FLAGS="$flags" \
        -DCMAKE_EXE_LINKER_FLAGS="-static -s" -DCMAKE_SHARED_LINKER_FLAGS="$own" -DCMAKE_MODULE_LINKER_FLAGS="$own" \
        -DBUILD_SHARED_LIBS=ON -DGGML_BACKEND_DL=ON -DGGML_CPU_ALL_VARIANTS=ON -DGGML_NATIVE=OFF \
        -DGGML_OPENMP=OFF -DGGML_BLAS=OFF -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF >/dev/null
    cmake --build "$work/build" --target whisper-cli --parallel "$(( $(nproc) / 2 + 1 ))"
    rm -rf "$speech"
    mkdir "$speech"
    cp "$work/build/bin/whisper-cli.exe" "$work/build/bin/"*.dll "$speech/"
    touch "$speech/done"
fi

# English has a better program of its own.
listener="$cache/transcribe-0.6.0"
if [ ! -f "$listener/done" ]; then
    rm -rf "$listener"
    scripts/build-listener.sh windows "$cache" "$listener"
    touch "$listener/done"
fi

# The shared build keeps ffmpeg and ffprobe from each carrying their own copy.
# Builds from the last day of a month stay available for two years.
# After changing it, run ffmpeg-source.sh too, which collects its source and licences.
name=ffmpeg-n9.1-7-gb19b76de55-win64-gpl-shared-9.1
source="ffmpeg-$(sed -n 's/^commit=\(.\{10\}\).*/\1/p' scripts/ffmpeg-source.sh)"
[[ "$name" == *"-g${source#ffmpeg-}-"* ]] || { echo "ffmpeg-source.sh is for another version of ffmpeg" >&2; exit 1; }
fetch "$cache/$name.zip" \
    "https://github.com/BtbN/FFmpeg-Builds/releases/download/autobuild-2026-11-30-12-45/$name.zip" \
    65b78c3dd8e2885e1ac98f8ff39ae04fde4d88e9373fe30f24b87a4644ff3df4

rm -rf "$out" "dist/$zip" "dist/$zip.sha256"
mkdir -p "$out/tools" "$out/licences"
cp "$exe" "$out/CUE.exe"
unzip -qjo "$cache/$name.zip" "$name/bin/ffmpeg.exe" "$name/bin/ffprobe.exe" "$name/bin/*.dll" -d "$out/tools"
unzip -qjo "$cache/$name.zip" "$name/LICENSE.txt" -d "$out/licences"
mv "$out/licences/LICENSE.txt" "$out/licences/ffmpeg-GPL.txt"
cp "$speech/whisper-cli.exe" "$speech/"*.dll "$out/tools/"
# In a folder of its own, because both programs have a ggml.dll.
mkdir "$out/tools/transcribe-cli"
cp "$listener/transcribe-cli.exe" "$listener/"*.dll "$out/tools/transcribe-cli/"
cp LICENSE "$out/licences/CUE-GPL.txt"
# The GPL also asks for a pointer to the source of CUE itself.
[ -z "$(git status --porcelain)" ] || echo "Warning: uncommitted changes, so CUE-source.txt will not match this build" >&2
cat > "$out/licences/CUE-source.txt" <<TXT
CUE, Copyright (C) 2026 Zachary Xu, under the GNU GPL, version 3 or later.
Source code of this copy: https://github.com/zh-xu0/CUE/tree/$(git rev-parse HEAD)
TXT
# Its links are to files that have other names or places here.
sed -e 's|(LICENSE)|(CUE-GPL.txt)|g' -e 's|(licences/|(|g' CREDITS.md > "$out/licences/CREDITS.txt"
cp licences/*.txt "$out/licences/"
# The GPL asks for a pointer to the exact source of the ffmpeg that is included.
version="$(LC_ALL=C grep -aoE 'n9\.1[-.0-9a-z]*-[0-9]{8}' "$out/tools/avutil-61.dll" | head -1)"
[ -n "$version" ] || { echo "could not read the ffmpeg version" >&2; exit 1; }
cat > "$out/licences/ffmpeg-source.txt" <<TXT
FFmpeg $version, by the FFmpeg developers, under the GNU GPL version 3.
It is an unmodified copy of $name from
https://github.com/BtbN/FFmpeg-Builds

The build also contains libass, x264, x265 and other libraries, each under its
own licence. The licences are in ffmpeg-libraries.txt.

The complete source code of FFmpeg and these libraries, with the build scripts:
https://github.com/zh-xu0/CUE/releases/tag/$source
TXT
sed 's/$/\r/' assets/windows-readme.txt > "$out/READ ME.txt"
(cd dist && bsdtar --format zip -cf "$zip" CUE)
(cd dist && sha256sum "$zip" > "$zip.sha256")
ls -lh "dist/$zip"

# Nothing may need a file that Windows itself does not have.
missing="$(for f in "$out/CUE.exe" "$out"/tools/*.* "$out"/tools/transcribe-cli/*; do
    x86_64-w64-mingw32-objdump -p "$f" | awk '/DLL Name/ { print tolower($3) }'
done | sort -u | grep -E '^(msvcp|vcruntime|vcomp|libgcc|libstdc|libwinpthread)' || true)"
[ -z "$missing" ] || { echo "The app needs files that are not in the zip: $missing" >&2; exit 1; }
