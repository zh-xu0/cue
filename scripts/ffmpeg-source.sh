#!/usr/bin/env bash
# Collects the source code of the FFmpeg in the Windows zip and of every library
# inside it, to publish next to CUE as the GPL asks, and updates
# licences/ffmpeg-libraries.txt. Only needed after changing the FFmpeg build in
# package-windows.sh: change the three values below to match first.
# Needs: podman, curl, python3, xz. Finished downloads are kept, so it can be run again.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
build=autobuild-2026-11-30-12-45
series=9.1
commit=b19b76de5528db185d0887a931957afbb16d3194 # what the "g" in the FFmpeg version stands for

work="$PWD/dist/cache/ffmpeg-source-$build"
out="$PWD/dist/ffmpeg-source"
mkdir -p "$work/raw" "$work/image"

# The build scripts say which libraries are inside, and where each one is from.
if [ ! -d "$work/scripts" ]; then
    rm -rf "$work/scripts.part"
    mkdir "$work/scripts.part"
    curl -fsSL "https://github.com/BtbN/FFmpeg-Builds/archive/refs/tags/$build.tar.gz" | tar xz -C "$work/scripts.part" --strip-components=1
    mv "$work/scripts.part" "$work/scripts"
fi

# Their download commands run in a container, away from the files of this computer.
cp "$work/scripts/images/base/git-mini-clone.sh" "$work/image/"
# Their two minutes are too short for the slow server of LAME.
sed 's/^CUR_TIMEOUT=.*/CUR_TIMEOUT=900/' "$work/scripts/images/base/retry-tool.sh" > "$work/image/retry-tool.sh"
cat > "$work/image/Dockerfile" <<'END'
FROM docker.io/library/alpine:3
RUN apk add --no-cache bash git subversion coreutils findutils tar xz curl wget python3 meson cargo autoconf automake libtool gettext-dev pkgconf
COPY git-mini-clone.sh /usr/bin/git-mini-clone
COPY retry-tool.sh /usr/bin/retry-tool
RUN git config --system user.email builder@localhost && git config --system user.name Builder \
    && git config --system gc.auto 0 && git config --system maintenance.auto false
END
podman build -q -t cue-ffmpeg-source "$work/image" >/dev/null

cat > "$work/image/list.sh" <<'END'
# Prints the build script of every library in this kind of build.
set -e
cp -r /scripts /tmp/b
cd /tmp/b
./generate.sh win64 gpl-shared "$1"
grep -oE 'SELF="[^"]+"' Dockerfile | cut -d'"' -f2 | sort -u
END
cat > "$work/image/get.sh" <<'END'
# Downloads what one build script asks for.
set -eo pipefail
script="$1" series="$2"
name="$(sed 's|^scripts.d/||; s|\.sh$||; s|/|_|g' <<<"$script")"
[ ! -e "/raw/$name" ] || exit 0
cd /scripts
grep -q '^SCRIPT_REPO=' "$script" || exit 0
set -- win64 gpl-shared "$series"
source util/vars.sh
source util/dl_functions.sh
source "$script"
steps="$(ffbuild_dockerdl)"
[ -n "$steps" ] || exit 0
rm -rf "/raw/$name.part"
mkdir "/raw/$name.part"
cd "/raw/$name.part"
export CARGO_HOME="$(mktemp -d)"
if ! (eval "set -e; $steps") >"/raw/$name.log" 2>&1; then
    echo "FAILED $name"
    exit 0
fi
# rav1e gets its Rust libraries while it is built, so they are added here.
if [ "$name" = 50-rav1e ]; then
    mkdir -p .cargo
    cargo vendor --locked --versioned-dirs > .cargo/config.toml 2>>"/raw/$name.log" || { echo "FAILED $name"; exit 0; }
fi
# Many Rust libraries are only for building or for other systems. Note the ones inside.
crates() { cargo tree --offline --locked --target x86_64-pc-windows-gnu -e normal --prefix none -f '{p}' "$@" | sed -E 's/^([^ ]+) v([^ ]+).*/\1-\2/' | sort -u > used-crates.txt; }
case "$name" in
    50-rav1e) crates --features capi ;;
    50-librsvg_99-librsvg) crates -p librsvg-c --features avif ;;
esac
# Only the files count, not the history. The build scripts note each version.
find . -name .git -prune -exec rm -rf {} +
find . -name .svn -prune -exec rm -rf {} +
cd /
rm "/raw/$name.log"
mv "/raw/$name.part" "/raw/$name"
END
box=(podman run --rm -v "$work/scripts:/scripts:ro,z" -v "$work/image:/image:ro,z")
"${box[@]}" --network none cue-ffmpeg-source bash /image/list.sh "$series" > "$work/list"
"${box[@]}" -v "$work/raw:/raw:z" -v "$work/list:/list:ro,z" cue-ffmpeg-source \
    bash -c "xargs -a /list -P 8 -I{} bash /image/get.sh {} $series" | tee "$work/result"
if grep -q FAILED "$work/result"; then
    echo "Some downloads failed; the .log files in $work/raw say why. Run this again to retry them." >&2
    exit 1
fi
if [ ! -d "$work/raw/FFmpeg" ]; then
    rm -rf "$work/raw/FFmpeg.part"
    mkdir "$work/raw/FFmpeg.part"
    curl -fsSL "https://github.com/FFmpeg/FFmpeg/archive/$commit.tar.gz" | tar xz -C "$work/raw/FFmpeg.part" --strip-components=1
    mv "$work/raw/FFmpeg.part" "$work/raw/FFmpeg"
fi

python3 -I scripts/ffmpeg-licences.py "$work/raw" licences/ffmpeg-libraries.txt

# One file for all of it, together with the scripts that build it.
name="ffmpeg-${commit:0:10}-source"
mkdir -p "$out"
cat > "$work/README.txt" <<END
Source code of the FFmpeg in the Windows version of CUE
https://github.com/zh-xu0/CUE

FFmpeg/     FFmpeg $series, commit $commit
libraries/  the source of every library inside it, one folder for each build script
scripts/    FFmpeg-Builds $build, which built it as "win64 gpl-shared $series"
            https://github.com/BtbN/FFmpeg-Builds

Nothing was changed, except that the version history (.git and .svn) is left out,
and the Rust libraries of rav1e were added (vendor). Each part is under its own
licence, which is in its folder.
END
echo "Packing. This takes a few minutes."
tar --sort=name --owner=0 --group=0 --numeric-owner --mtime="@0" --anchored --no-wildcards-match-slash --exclude='raw/*.part' --exclude='raw/*.log' -C "$work" \
    --transform "s|^README.txt|$name/README.txt|S;s|^scripts|$name/scripts|S;s|^raw/FFmpeg|$name/FFmpeg|S;s|^raw|$name/libraries|S" \
    -c README.txt scripts raw | xz -T0 -6 > "$out/$name.tar.xz.part"
mv "$out/$name.tar.xz.part" "$out/$name.tar.xz"
(cd "$out" && sha256sum "$name.tar.xz" > "$name.tar.xz.sha256")
ls -lh "$out"
