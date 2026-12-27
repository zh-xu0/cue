//! Everyone whose work CUE uses. Shown in the app; CREDITS.md lists the same.
use std::sync::LazyLock;

pub struct Credit {
    pub name: &'static str,
    pub by: &'static str,
    pub used_for: &'static str,
    pub licence: &'static str,
    pub url: &'static str,
}

const fn c(name: &'static str, by: &'static str, used_for: &'static str, licence: &'static str, url: &'static str) -> Credit {
    Credit { name, by, used_for, licence, url }
}

pub const SOURCE: &str = "https://github.com/zh-xu0/CUE";

pub const CREDITS: &[(&str, &[Credit])] = &[
    (
        "Theme",
        &[c("Catppuccin", "Catppuccin", "the colours of the interface: Macchiato (dark) and Latte (light)", "MIT", "https://github.com/catppuccin/catppuccin")],
    ),
    (
        "Speech recognition",
        &[
            c(
                "Cohere Transcribe 2.0 nano", "Cohere", "the speech model for English and 12 other languages", "Apache 2.0",
                "https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano",
            ),
            c(
                "transcribe.cpp", "the transcribe.cpp authors", "running that model, and the one for voices, on your computer", "MIT",
                "https://github.com/handy-computer/transcribe.cpp",
            ),
            c(
                "Cohere Transcribe 2.0 nano for transcribe.cpp", "handy-computer", "the converted copy of that model, which CUE downloads", "Apache 2.0",
                "https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf",
            ),
            c("Nemotron 3 Diarization", "NVIDIA", "the model that tells voices apart", "OpenMDW 1.1", "https://huggingface.co/nvidia/Nemotron-3-Diarization"),
            c(
                "Nemotron 3 Diarization for transcribe.cpp", "handy-computer", "the converted copy of that model, which CUE downloads", "OpenMDW 1.1",
                "https://huggingface.co/handy-computer/Nemotron-3-Diarization-gguf",
            ),
            c(
                "Whisper",
                "OpenAI",
                "the speech models for the other languages, and for detecting which one is spoken",
                "MIT",
                "https://github.com/openai/whisper",
            ),
            c(
                "whisper.cpp", "the ggml authors", "running Whisper on your computer, and the converted models", "MIT",
                "https://github.com/ggml-org/whisper.cpp",
            ),
        ],
    ),
    (
        "Fonts",
        &[
            c(
                "Anton", "The Anton Project Authors", "the CUE title, and captions when Impact is missing", "SIL Open Font License 1.1",
                "https://github.com/googlefonts/AntonFont",
            ),
            c(
                "Noto Sans", "The Noto Project Authors", "the text of the interface", "SIL Open Font License 1.1",
                "https://github.com/notofonts/latin-greek-cyrillic",
            ),
            c(
                "Twemoji", "Twitter, Inc and other contributors", "the emoji in captions, converted into a font", "CC BY 4.0",
                "https://github.com/jdecked/twemoji",
            ),
            c("Ubuntu Light", "Canonical Ltd.", "characters missing from Noto Sans", "Ubuntu Font Licence 1.0", "https://design.ubuntu.com/font"),
            c(
                "Hack", "Source Foundry Authors, with Bitstream Vera by Bitstream Inc.", "a spare font that comes with egui", "MIT and Bitstream Vera License",
                "https://github.com/source-foundry/Hack",
            ),
            c("emoji-icon-font", "John Slegers", "a few symbols that come with egui", "MIT", "https://github.com/jslegers/emoji-icon-font"),
            c(
                "Impact", "Geoffrey Lee, Monotype", "captions, using the copy already on your computer. It is not included with CUE", "proprietary",
                "https://learn.microsoft.com/typography/font-list/impact",
            ),
        ],
    ),
    (
        "Video",
        &[
            c("FFmpeg", "the FFmpeg developers", "reading, playing and exporting video", "GPL 3 (the Windows build in the CUE zip)", "https://ffmpeg.org"),
            c("libass", "the libass contributors", "drawing captions in exports, inside FFmpeg", "ISC", "https://github.com/libass/libass"),
            c("x264", "the x264 project", "encoding exported videos, inside FFmpeg", "GPL 2 or later", "https://www.videolan.org/developers/x264.html"),
            c(
                "x265", "MulticoreWare and the x265 contributors", "encoding exported videos in H.265, inside FFmpeg", "GPL 2 or later",
                "https://github.com/Multicorewareinc/x265",
            ),
            c(
                "FFmpeg-Builds", "BtbN and contributors", "the ready-made Windows build of FFmpeg", "MIT (build scripts)",
                "https://github.com/FFmpeg-Builds/FFmpeg-Builds",
            ),
        ],
    ),
    (
        "App",
        &[
            c("egui and eframe", "Emil Ernerfeldt and contributors", "the interface", "MIT or Apache 2.0", "https://github.com/emilk/egui"),
            c("cpal", "the RustAudio contributors", "playing sound", "Apache 2.0", "https://github.com/RustAudio/cpal"),
            c("rfd", "the rfd contributors", "file windows", "MIT", "https://github.com/PolyMeilex/rfd"),
            c("fontique", "the Parley authors", "finding installed fonts", "MIT or Apache 2.0", "https://github.com/linebender/parley"),
            c("ttf-parser", "the ttf-parser authors", "reading fonts", "MIT or Apache 2.0", "https://github.com/harfbuzz/ttf-parser"),
            c(
                "HarfRust", "the HarfBuzz and RustyBuzz contributors", "joining and stacking the letters of Arabic, Hindi, Thai and other languages", "MIT",
                "https://github.com/harfbuzz/harfrust",
            ),
            c(
                "ICU4X", "the Unicode Consortium and contributors", "finding the words of Thai and similar languages", "Unicode License 3.0",
                "https://github.com/unicode-org/icu4x",
            ),
            c("ab_glyph", "Alex Butler and contributors", "drawing captions in the preview", "Apache 2.0", "https://github.com/alexheretic/ab-glyph"),
            c("serde", "David Tolnay, Erick Tryzelaar and contributors", "saving projects", "MIT or Apache 2.0", "https://serde.rs"),
            c("zip", "Mathijs van de Nes, Chris Hennick and contributors", "unpacking updates", "MIT", "https://github.com/zip-rs/zip2"),
            c("ureq", "Martin Algesten and contributors", "downloading the speech models and updates", "MIT or Apache 2.0", "https://github.com/algesten/ureq"),
        ],
    ),
];

/// The licence of CUE, then those of everything compiled into it, which scripts/third-party.py collects.
pub static LICENCES: LazyLock<Vec<&str>> = LazyLock::new(|| {
    let others = include_str!("../licences/THIRD-PARTY-LICENCES.txt");
    include_str!("../LICENSE").lines().chain(["", ""]).chain(others.lines()).collect()
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn credits_file_matches_the_app() {
        let md = include_str!("../CREDITS.md");
        for (_, list) in CREDITS {
            for c in *list {
                for part in [c.name, c.by, c.licence, c.url] {
                    assert!(md.contains(part), "CREDITS.md is missing \"{part}\"");
                }
            }
        }
    }

    #[test]
    fn licence_file_covers_the_named_parts() {
        let all = LICENCES.join("\n");
        assert!(all.trim_start().starts_with("GNU GENERAL PUBLIC LICENSE"), "CUE's own licence comes first");
        for s in [
            "Copyright (c) 2021 Catppuccin", "Copyright (c) 2022 OpenAI", "The transcribe.cpp authors", "Silero", "miniz", "The ggml authors",
            "The Anton Project Authors", "UBUNTU FONT LICENCE", "Source Foundry Authors", "John Slegers", "Twitter, Inc", "egui 0.38", "cpal 0.18",
            "The Chromium Authors", "Copyright 2024 Mozilla Foundation", "Jeffrey Quesnelle and Bowen Peng", "Sean Barrett", "miniaudio", "Lockless Inc.",
            "Copyright 2011 Canonical Ltd.", "The Crossbeam Project Developers", "used under Apache-2.0",
        ] {
            assert!(all.contains(s), "missing: {s}");
        }
    }
}
