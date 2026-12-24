#!/usr/bin/env python3
"""Writes licences/ffmpeg-libraries.txt from the source code that ffmpeg-source.sh collected.

It takes every licence file, and also the notices that are only in the comments
of the code. ffmpeg-source.sh runs it: ffmpeg-licences.py SOURCE-FOLDER OUTPUT-FILE
"""
import pathlib
import re
import sys

raw, output = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2])
file_name = re.compile(r"^(licen[sc]e|copying|copyright|notice|patents|unlicense|ftl\.txt|ofl\.txt)|[-_.]licen[sc]e(\.(txt|md))?$", re.I)
not_text = {".c", ".h", ".cc", ".cpp", ".hpp", ".rs", ".py", ".sh", ".cfg", ".html", ".rst", ".texi", ".xml", ".cmake", ".js", ".json", ".build", ".in", ".yml", ".yaml"}
code = {".c", ".h", ".cc", ".cpp", ".cxx", ".hpp", ".hh", ".inc", ".inl", ".s", ".asm", ".rs", ".cl", ".glsl", ".comp"}
# Folders with things that do not end up in FFmpeg.
unused = re.compile(r"^(tests?|testing|testdata|unit_?tests?|.*-tests?|googletest|gtest|munit|unity|docs?|examples?|demos?|samples?|perf|bench(marks?)?|fuzz(ing|ers?)?"
                    r"|debian|packaging|xcode.*|android.*|java|dotnet|csharp|\.github|visualtest|wycheproof|krb5|pyca-cryptography|gost-engine|oqs-provider|python-ecdsa|tlsfuzzer|tlslite-ng|cloudflare-quiche|pkcs11-provider)$", re.I)
grants = re.compile(r"Permission is hereby granted|Redistribution and use in source|Permission to use, copy, modify|Permission is granted to anyone to use"
                    r"|Permission to use, copy|This software is provided .as-is", re.I)
comment = re.compile(rb"/\*.*?\*/|(?:^[ \t]*(?://|;|#|%)[^\n]*\n)+", re.S | re.M)
ending = re.compile(r"(OF SUCH DAMAGES?|IN THE SOFTWARE|OF THIS SOFTWARE|ANY SOURCE DISTRIBUTION|THIS SOFTWARE|IMPLIED WARRANTY)\.?[\"']?$", re.I | re.M)
holder = re.compile(r"copyright|\(c\)\s*\d{4}|©", re.I)


def files(folder, crates=None):
    for f in sorted(folder.iterdir()):
        # Of the Rust libraries, only those that end up in FFmpeg.
        if folder.name == "vendor" and crates is not None and f.name not in crates:
            continue
        if f.is_symlink():
            continue
        if f.is_dir():
            if not unused.match(f.name) or folder.name == "vendor":
                yield from files(f, crates)
        elif f.is_file():
            yield f


def tidy(text):
    return "\n".join(l.rstrip() for l in text.replace("\r\n", "\n").replace("\f", "\n").strip().splitlines())


def squash(text):
    return re.sub(r"\W+", " ", text).lower().strip()


def uncomment(block):
    lines = [re.sub(r"^\s*(/\*+|\*+/|\*+|//+!?|;+|#+|%+)?\s?", "", l) for l in block.splitlines()]
    return tidy("\n".join(re.sub(r"\s*\*+/?\s*$", "", l) for l in lines))


texts, notices, names, none = {}, {}, [], []


def short(folder):
    """50-librist_40-mbedtls is mbedtls."""
    return re.sub(r"^(.*_)?\d+-", "", folder.name)


for lib in sorted((p for p in raw.iterdir() if p.is_dir() and not p.name.endswith(".part")), key=lambda p: (p.name != "FFmpeg", short(p).lower())):
    name = short(lib)
    names.append(name)
    found, own, inside = 0, "", []
    used = lib / "used-crates.txt"
    crates = set(used.read_text("utf-8").split()) if used.exists() else None
    for f in files(lib, crates):
        parts = f.relative_to(lib).parts
        who = name
        if "vendor" in parts[:-1]:
            who = f"{parts[parts.index('vendor') + 1]} (in {name})"
        if file_name.search(f.name) and f.suffix.lower() not in not_text and f.stat().st_size < 200_000:
            text = tidy(f.read_text("utf-8", "replace"))
            if text:
                found += 1
                own += " " + squash(text)
                texts.setdefault(squash(text), (text, {}))[1][who] = 1
        elif f.suffix.lower() in code and f.stat().st_size < 8_000_000:
            data = f.read_bytes()
            if not re.search(rb"Permission|Redistribution|as-is", data):
                continue
            for m in comment.finditer(data):
                if len(m[0]) < 20_000 and grants.search(re.sub(r"\s+", " ", uncomment(m[0].decode("utf-8", "replace")))):
                    inside.append((who, uncomment(m[0].decode("utf-8", "replace"))))
    for who, text in inside:
        lines = text.splitlines()
        # Lines naming the owner come before the permission. The rest is shared by many files.
        start = next((i for i, l in enumerate(lines) if grants.search(l)), 0)
        owners = [l.strip() for l in lines[:start] if holder.search(l)]
        body = "\n".join(lines[start:])
        # A description of the file may follow.
        ends = [m.end() for m in ending.finditer(body)]
        body = tidy(body[:ends[-1]] if ends else body)
        if all(squash(o) in own for o in owners) and squash(body)[:300] in own:
            continue
        entry = notices.setdefault(squash(body), (body, {}, {}))
        entry[1][who] = 1
        entry[2].update(dict.fromkeys(owners))
    if not found and not inside:
        none.append(name)

line = "=" * 78
out = ["Licences of the libraries inside FFmpeg", "",
       "The FFmpeg in the Windows version of CUE is under the GNU GPL, version 3, as a whole:",
       "see ffmpeg-GPL.txt. These are the licences and notices of its parts. Some of them",
       "are for files that are in the source code but not in the finished program.", "",
       f"{line}\nLibraries\n{line}", *dict.fromkeys(names), ""]
for text, who in texts.values():
    out += [line, "Applies to: " + ", ".join(who), line, text, ""]
out += [line, "Notices from inside the code", line, ""]
for body, who, owners in notices.values():
    out += [line, "Applies to parts of: " + ", ".join(who), line, *owners, *([""] if owners else []), body, ""]
output.write_text("\n".join(out), "utf-8")
print(f"{len(names)} libraries, {len(texts)} licence files, {len(notices)} notices inside code, {output.stat().st_size // 1000} kB")
if none:
    print("Nothing found, check by hand: " + ", ".join(none))
