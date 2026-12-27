# Credits

CUE is made by Zachary Xu and is under the [GNU GPL, version 3 or later](LICENSE). It is built on the work of the people below. Thank you.

## Theme

| Name | By | Used for | Licence |
|---|---|---|---|
| [Catppuccin](https://github.com/catppuccin/catppuccin) | Catppuccin | the colours of the interface: Macchiato (dark) and Latte (light) | MIT |

## Speech recognition

| Name | By | Used for | Licence |
|---|---|---|---|
| [Cohere Transcribe 2.0 nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) | Cohere | the speech model for English and 12 other languages | Apache 2.0 |
| [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) | the transcribe.cpp authors | running that model, and the one for voices, on your computer | MIT |
| [Cohere Transcribe 2.0 nano for transcribe.cpp](https://huggingface.co/handy-computer/cohere-transcribe-2.0-nano-gguf) | handy-computer | the converted copy of that model, which CUE downloads | Apache 2.0 |
| [Nemotron 3 Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization) | NVIDIA | the model that tells voices apart | OpenMDW 1.1 |
| [Nemotron 3 Diarization for transcribe.cpp](https://huggingface.co/handy-computer/Nemotron-3-Diarization-gguf) | handy-computer | the converted copy of that model, which CUE downloads | OpenMDW 1.1 |
| [Whisper](https://github.com/openai/whisper) | OpenAI | the speech models for the other languages, and for detecting which one is spoken | MIT |
| [whisper.cpp](https://github.com/ggml-org/whisper.cpp) | the ggml authors | running Whisper on your computer, and the converted models | MIT |

## Fonts

| Name | By | Used for | Licence |
|---|---|---|---|
| [Anton](https://github.com/googlefonts/AntonFont) | The Anton Project Authors | the CUE title, and captions when Impact is missing | SIL Open Font License 1.1 |
| [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic) | The Noto Project Authors | the text of the interface | SIL Open Font License 1.1 |
| [Twemoji](https://github.com/jdecked/twemoji) | Twitter, Inc and other contributors | the emoji in captions, converted into a font | CC BY 4.0 |
| [Ubuntu Light](https://design.ubuntu.com/font) | Canonical Ltd. | characters missing from Noto Sans | Ubuntu Font Licence 1.0 |
| [Hack](https://github.com/source-foundry/Hack) | Source Foundry Authors, with Bitstream Vera by Bitstream Inc. | a spare font that comes with egui | MIT and Bitstream Vera License |
| [emoji-icon-font](https://github.com/jslegers/emoji-icon-font) | John Slegers | a few symbols that come with egui | MIT |
| [Impact](https://learn.microsoft.com/typography/font-list/impact) | Geoffrey Lee, Monotype | captions, using the copy already on your computer. It is not included with CUE | proprietary |

## Video

| Name | By | Used for | Licence |
|---|---|---|---|
| [FFmpeg](https://ffmpeg.org) | the FFmpeg developers | reading, playing and exporting video | GPL 3 (the Windows build in the CUE zip) |
| [libass](https://github.com/libass/libass) | the libass contributors | drawing captions in exports, inside FFmpeg | ISC |
| [x264](https://www.videolan.org/developers/x264.html) | the x264 project | encoding exported videos, inside FFmpeg | GPL 2 or later |
| [x265](https://github.com/Multicorewareinc/x265) | MulticoreWare and the x265 contributors | encoding exported videos in H.265, inside FFmpeg | GPL 2 or later |
| [FFmpeg-Builds](https://github.com/FFmpeg-Builds/FFmpeg-Builds) | BtbN and contributors | the ready-made Windows build of FFmpeg | MIT (build scripts) |

## App

| Name | By | Used for | Licence |
|---|---|---|---|
| [egui and eframe](https://github.com/emilk/egui) | Emil Ernerfeldt and contributors | the interface | MIT or Apache 2.0 |
| [cpal](https://github.com/RustAudio/cpal) | the RustAudio contributors | playing sound | Apache 2.0 |
| [rfd](https://github.com/PolyMeilex/rfd) | the rfd contributors | file windows | MIT |
| [fontique](https://github.com/linebender/parley) | the Parley authors | finding installed fonts | MIT or Apache 2.0 |
| [ttf-parser](https://github.com/harfbuzz/ttf-parser) | the ttf-parser authors | reading fonts | MIT or Apache 2.0 |
| [HarfRust](https://github.com/harfbuzz/harfrust) | the HarfBuzz and RustyBuzz contributors | joining and stacking the letters of Arabic, Hindi, Thai and other languages | MIT |
| [ICU4X](https://github.com/unicode-org/icu4x) | the Unicode Consortium and contributors | finding the words of Thai and similar languages | Unicode License 3.0 |
| [ab_glyph](https://github.com/alexheretic/ab-glyph) | Alex Butler and contributors | drawing captions in the preview | Apache 2.0 |
| [serde](https://serde.rs) | David Tolnay, Erick Tryzelaar and contributors | saving projects | MIT or Apache 2.0 |
| [zip](https://github.com/zip-rs/zip2) | Mathijs van de Nes, Chris Hennick and contributors | unpacking updates | MIT |
| [ureq](https://github.com/algesten/ureq) | Martin Algesten and contributors | downloading the speech models and updates | MIT or Apache 2.0 |

## Everything else

CUE also uses 313 Rust libraries in total, counting the ones above and the libraries they need. They are all listed, with full licence texts, in [THIRD-PARTY-LICENCES.txt](licences/THIRD-PARTY-LICENCES.txt).

CUE is an independent project. It is not made or endorsed by any of the projects or companies named here.
