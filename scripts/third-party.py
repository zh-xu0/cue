#!/usr/bin/env python3
"""Writes licences/THIRD-PARTY-LICENCES.txt and CREDITS.md. Run it after changing dependencies.

Collects the licence texts of every Rust library compiled into CUE on Windows
and Linux, plus the fonts, theme and speech tools it uses.
"""
import json
import pathlib
import re
import subprocess

root = pathlib.Path(__file__).resolve().parent.parent
pkgs = {}
for target in ("x86_64-pc-windows-gnu", "x86_64-unknown-linux-gnu"):
    meta = json.loads(subprocess.check_output(
        ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", target], cwd=root))
    # cargo metadata also turns on features that only the tests need, so ask
    # cargo tree which libraries really end up in the app.
    tree = subprocess.check_output(
        ["cargo", "tree", "--locked", "--target", target, "-e", "normal", "--prefix", "none", "-f", "{p}"], cwd=root, text=True)
    shipped = {tuple(l.split()[:2]) for l in tree.splitlines() if l.strip()}
    pkgs.update({p["id"]: p for p in meta["packages"]
                 if (p["name"], "v" + p["version"]) in shipped and p["name"] != "cue"})

texts, missing = {}, []
pattern = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense)", re.I)


def add(text, who):
    text = "\n".join(l.rstrip() for l in text.replace("\r\n", "\n").strip().splitlines())
    texts.setdefault(re.sub(r"\s+", " ", text), (text, []))[1].append(who)


index = []
for p in sorted(pkgs.values(), key=lambda p: (p["name"], p["version"])):
    who = f"{p['name']} {p['version']}"
    index.append(f"{who}  |  {p['license'] or 'see licence file'}  |  {p['repository'] or ''}")
    folder = pathlib.Path(p["manifest_path"]).parent
    # Notices that are only inside the code are not found. Those are added by hand below.
    files = [f for f in sorted(folder.rglob("*")) if f.is_file() and pattern.match(f.name)
             and f.suffix.lower() not in (".rs", ".py", ".html") and f.stat().st_size < 200_000]
    if p["name"] == "epaint_default_fonts":
        files += sorted((folder / "fonts").glob("*.txt"))
    for f in files:
        add(f.read_text("utf-8", "replace"), who)
    if not files:
        missing.append(f"{who}  |  {p['license']}  |  by {re.sub(r' *<[^>]*>', '', ', '.join(p['authors'])) or 'its contributors'}")

for name, who in (("Catppuccin-MIT", "Catppuccin (theme colours)"), ("Whisper-OpenAI-MIT", "Whisper (speech models)"),
                  ("whisper.cpp-MIT", "whisper.cpp and what it includes"), ("transcribe.cpp-MIT", "transcribe.cpp and what it includes"), ("mingw-w64-runtime", "mingw-w64 runtime (Windows only)"), ("Anton-OFL", "Anton (font)"), ("Noto-OFL", "Noto Sans (font)"),
                  ("Twemoji-CC-BY-4.0", "Twemoji (emoji in captions)"),
                  ("egui-MIT", "egui, eframe and the other egui libraries"), ("BSL-1.0", "clipboard-win"),
                  ("AccessKit-Chromium-BSD", "AccessKit")):
    add((root / "licences" / f"{name}.txt").read_text("utf-8"), who)

line = "=" * 78
out = ["Licences of the software, fonts and other work used in CUE", "",
       "CUE itself is under the GNU GPL, version 3 or later, Copyright (C) 2026 Zachary Xu.",
       "FFmpeg is a separate program. Its licence comes with the Windows zip.", "",
       f"{line}\nRust libraries compiled into CUE\n{line}", *index,
       "Rust standard library  |  MIT OR Apache-2.0  |  https://github.com/rust-lang/rust",
       "mingw-w64 runtime (Windows only)  |  permissive, text below  |  https://www.mingw-w64.org",
       "GCC runtime libraries (in whisper-cli and transcribe-cli, Windows only)  |  GPL 3 or later with the GCC Runtime Library Exception  |  https://gcc.gnu.org", "",
       f"{line}\nPublished without a licence file. Their stated licence and authors are:\n{line}", *missing, ""]
for text, who in texts.values():
    out += [line, "Applies to: " + ", ".join(dict.fromkeys(who)), line, text, ""]
(root / "licences/THIRD-PARTY-LICENCES.txt").write_text("\n".join(out), "utf-8")

src = (root / "src/credits.rs").read_text("utf-8")
md = ["# Credits", "", "CUE is made by Zachary Xu and is under the [GNU GPL, version 3 or later](LICENSE). It is built on the work of the people below. Thank you.", ""]
s = r'"((?:[^"\\]|\\.)*)"'
for m in re.finditer(rf'\({s}, &\[(.*?)\n    \]\)', src, re.S):
    md += [f"## {m[1]}", "", "| Name | By | Used for | Licence |", "|---|---|---|---|"]
    md += [f"| [{c[0]}]({c[4]}) | {c[1]} | {c[2]} | {c[3]} |" for c in re.findall(rf"c\({', '.join([s] * 5)}\)", m[2])]
    md.append("")
md += ["## Everything else", "",
       f"CUE also uses {len(index)} Rust libraries in total, counting the ones above and the libraries they need. "
       "They are all listed, with full licence texts, in [THIRD-PARTY-LICENCES.txt](licences/THIRD-PARTY-LICENCES.txt).", "",
       "CUE is an independent project. It is not made or endorsed by any of the projects or companies named here.", ""]
(root / "CREDITS.md").write_text("\n".join(md), "utf-8")
print(f"{len(index)} libraries, {len(texts)} licence texts, {len(missing)} without a file")
