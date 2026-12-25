#!/usr/bin/env python3
"""Writes licences/THIRD-PARTY-LICENCES.txt and CREDITS.md. Run it after changing dependencies.

Collects the licence texts of every Rust library compiled into CUE on Windows
and Linux, plus the fonts, theme and speech tools it uses. Stops if a library
has a licence that is not in the list below.
"""
import json
import pathlib
import re
import subprocess

root = pathlib.Path(__file__).resolve().parent.parent

# These go together with the GPL 3. Before adding one, look it up:
# https://www.gnu.org/licenses/license-list.html
FINE = {"MIT", "MIT-0", "Apache-2.0", "ISC", "BSD-2-Clause", "BSD-3-Clause", "0BSD", "Zlib", "BSL-1.0", "Unlicense",
        "Unicode-3.0", "CC0-1.0", "CDLA-Permissive-2.0", "OFL-1.1", "Ubuntu-font-1.0"}
# Where one of the choices does not fit: the one that CUE uses.
CHOICE = {"self_cell": "Apache-2.0"}


def fits(licence):
    """Whether CUE may use something with this licence, such as "(MIT OR Apache-2.0) AND ISC"."""
    words = re.findall(r"[()/]|[^\s()/]+", (licence or "none").replace(" WITH LLVM-exception", ""))
    # Only True, False, and, or, and brackets are left for eval.
    return eval(" ".join({"AND": "and", "OR": "or", "/": "or", "(": "(", ")": ")"}.get(w, str(w in FINE)) for w in words))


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

wrong = [f"{p['name']} {p['version']}: {p['license']}" for p in pkgs.values() if not fits(CHOICE.get(p["name"], p["license"]))]
if wrong:
    raise SystemExit("CUE may not use these licences, or they are not in the list of this script yet:\n" + "\n".join(sorted(wrong)))

texts, missing = {}, []
pattern = re.compile(r"^(licen[sc]e|copying|copyright|notice|unlicense)", re.I)


def add(text, who):
    text = "\n".join(l.rstrip() for l in text.replace("\r\n", "\n").strip().splitlines())
    texts.setdefault(re.sub(r"\s+", " ", text), (text, []))[1].append(who)


index = []
for p in sorted(pkgs.values(), key=lambda p: (p["name"], p["version"])):
    who = f"{p['name']} {p['version']}"
    choice = f", used under {CHOICE[p['name']]}" if p["name"] in CHOICE else ""
    index.append(f"{who}  |  {p['license']}{choice}  |  {p['repository'] or ''}")
    folder = pathlib.Path(p["manifest_path"]).parent
    # Notices that are only inside the code are not found. Those are added by hand below.
    files = [f for f in sorted(folder.rglob("*")) if f.is_file() and pattern.match(f.name)
             and f.suffix.lower() not in (".rs", ".py", ".html") and f.stat().st_size < 200_000 and not (choice and "GPL" in f.name)]
    if p["name"] == "epaint_default_fonts":
        files += sorted((folder / "fonts").glob("*.txt"))
    for f in files:
        text = f.read_text("utf-8", "replace")
        if f.name == "UFL.txt":  # it asks for this line, which is only inside the font
            text = "Copyright 2011 Canonical Ltd.  Licensed under the Ubuntu Font Licence 1.0\n\n" + text
        add(text, who)
    if not files:
        missing.append(f"{who}  |  {p['license']}  |  by {re.sub(r' *<[^>]*>', '', ', '.join(p['authors'])) or 'its contributors'}")

for name, who in (("Catppuccin-MIT", "Catppuccin (theme colours)"), ("Whisper-OpenAI-MIT", "Whisper (speech models)"),
                  ("whisper.cpp-MIT", "whisper.cpp and what it includes"), ("transcribe.cpp-MIT", "transcribe.cpp and what it includes"), ("mingw-w64-runtime", "mingw-w64 runtime (Windows only)"),
                  ("Rust-library", "Rust standard library"), ("Anton-OFL", "Anton (font)"), ("Noto-OFL", "Noto Sans (font)"),
                  ("Twemoji-CC-BY-4.0", "Twemoji (emoji in captions)"),
                  ("egui-MIT", "egui, eframe and the other egui libraries"), ("BSL-1.0", "clipboard-win"),
                  ("AccessKit-Chromium-BSD", "AccessKit")):
    add((root / "licences" / f"{name}.txt").read_text("utf-8"), who)
# The plain text of the Apache licence is the one that most libraries share.
max((who for key, (_, who) in texts.items() if key.startswith("Apache License")), key=len).append(
    "Cohere Transcribe 2.0 nano and its converted copy (speech model, downloaded)")

line = "=" * 78
out = ["Licences of the software, fonts and other work used in CUE", "",
       "CUE itself is under the GNU GPL, version 3 or later, Copyright (C) 2026 Zachary Xu.",
       "FFmpeg is a separate program. Its licence comes with the Windows zip.", "",
       f"{line}\nRust libraries compiled into CUE\n{line}", *index,
       "Rust standard library  |  MIT OR Apache-2.0  |  https://github.com/rust-lang/rust",
       "mingw-w64 runtime (Windows only)  |  permissive, text below  |  https://www.mingw-w64.org",
       "GCC runtime libraries (in the programs of the Windows zip)  |  GPL 3 or later with the GCC Runtime Library Exception  |  https://gcc.gnu.org", "",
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
