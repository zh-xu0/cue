#!/usr/bin/env bash
# Builds transcribe-cli, the program that listens to English speech.
# Usage: scripts/build-listener.sh linux|windows CACHE-FOLDER OUTPUT-FOLDER
set -euo pipefail
system="$1" cache="$(realpath "$2")" out="$(realpath -m "$3")"
version=0.6.0
sha=ae169b69f2406878d61401c2779f7ba33e7de9328b6703362add4aabfcb28253
file="$cache/transcribe-$version.tar.gz"

if [ ! -f "$file" ]; then
    curl -fL --progress-bar -o "$file.part" "https://github.com/handy-computer/transcribe.cpp/archive/refs/tags/v$version.tar.gz"
    mv "$file.part" "$file"
fi
if ! echo "$sha  $file" | sha256sum -c --quiet; then
    echo "$file is not the expected file. Delete it and try again." >&2
    exit 1
fi

# Built outside this folder, whose name may have spaces that make cannot take.
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
mkdir "$work/src"
tar xzf "$file" -C "$work/src" --strip-components=1
# The program forgets to load the parts for each kind of processor, unless it is
# asked to list them.
main="$work/src/examples/cli/main.cpp"
sed -i 's/^    std::ofstream   output_file;$/    (void) transcribe_init_backends_default();\n&/' "$main"
[ "$(grep -c '^    (void) transcribe_init_backends_default();$' "$main")" = 1 ] || { echo "main.cpp has changed" >&2; exit 1; }
options=(-DCMAKE_BUILD_TYPE=Release -DTRANSCRIBE_BUILD_TESTS=OFF -DTRANSCRIBE_INSTALL=OFF -DCMAKE_C_FLAGS=-w -DCMAKE_CXX_FLAGS=-w)
if [ "$system" = windows ]; then
    # The same choices as for whisper-cli, explained in package-windows.sh.
    flags="-w -Wa,-muse-unaligned-vector-move -ffile-prefix-map=$work/src=transcribe.cpp"
    own="-static -s -Wl,--exclude-libs,libgcc.a:libgcc_eh.a:libstdc++.a:libwinpthread.a:libpthread.a:libmingwex.a:libmingw32.a"
    options+=(-DCMAKE_SYSTEM_NAME=Windows -DCMAKE_SYSTEM_PROCESSOR=AMD64
        -DCMAKE_C_COMPILER=x86_64-w64-mingw32-gcc -DCMAKE_CXX_COMPILER=x86_64-w64-mingw32-g++
        -DCMAKE_RC_COMPILER=x86_64-w64-mingw32-windres "-DCMAKE_C_FLAGS=$flags" "-DCMAKE_CXX_FLAGS=$flags"
        "-DCMAKE_EXE_LINKER_FLAGS=-static -s" "-DCMAKE_SHARED_LINKER_FLAGS=$own" "-DCMAKE_MODULE_LINKER_FLAGS=$own"
        -DTRANSCRIBE_BUILD_SHARED=ON -DTRANSCRIBE_GGML_BACKEND_DL=ON -DGGML_CPU_ALL_VARIANTS=ON -DGGML_NATIVE=OFF)
fi
cmake -G "Unix Makefiles" -S "$work/src" -B "$work/build" "${options[@]}" >"$work/log" 2>&1 || { tail -20 "$work/log" >&2; exit 1; }
cmake --build "$work/build" --target transcribe-cli --parallel "$(( $(nproc) / 2 + 1 ))"
mkdir -p "$out"
find "$work/build" -type f \( -name transcribe-cli -o -name transcribe-cli.exe -o -name '*.dll' \) -exec cp {} "$out/" \;
