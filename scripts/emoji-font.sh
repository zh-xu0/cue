#!/bin/bash
# Makes assets/Twemoji.ttf from the Twemoji pictures. Only needed to add newer
# emoji: change the version and its checksum first. Takes about 12 minutes.
# Needs uv: https://docs.astral.sh/uv
set -euo pipefail
version=17.0.3
sha=a0855654b633045ae2337537e77f1bb4361162f7fcd910e613eaab1d6d9c5fca
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
cd "$work"
curl -fL "https://github.com/jdecked/twemoji/archive/refs/tags/v$version.tar.gz" -o twemoji.tgz
echo "$sha  twemoji.tgz" | sha256sum -c
mkdir svg build
tar xzf twemoji.tgz -C svg --strip-components=3 --wildcards '*/assets/svg/*'
uv venv -q --python 3.12 tool
uv pip install -q --python tool/bin/python nanoemoji==0.16.0
cd build
PATH="$work/tool/bin:$PATH" nanoemoji --color_format glyf_colr_0 --family "CUE Twemoji" --output_file emoji.ttf \
  --upem 1024 --ascender 950 --descender -250 --width 0 ../svg/*.svg
cp build/emoji.ttf "$root/assets/Twemoji.ttf"
