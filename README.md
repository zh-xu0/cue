# CUE (Captioning Utility Engine)

A small desktop app that adds colour-coded, animated captions to videos. Give it a video and a transcript that says who said what, pick a colour for each person, adjust anything you like, and export. Works with landscape and vertical video on Windows and Linux.

## Download

**Windows:** [download CUE-windows.zip](https://github.com/zh-xu0/cue/releases/latest/download/CUE-windows.zip), extract it and open `CUE.exe`. It needs Windows 10 or 11, and nothing else has to be installed. Windows may warn that it does not know the app: choose **More info**, then **Run anyway**.

**Linux:** [run it from the source](#run-it-on-linux).

CUE looks for a newer version when it opens. On Windows it can also download and install it for you, whenever you like.

Older versions and what changed are on the [releases page](https://github.com/zh-xu0/cue/releases).

## What it does

- Reads a simple transcript format, SRT, VTT, a transcript copied from YouTube, or an answer from an AI chat, and reports lines it cannot read by number.
- Can write the captions itself: it listens on your own computer, best in English and in 20 other languages too. It cannot tell voices apart, so you press 1, 2, 3 to say who said each line.
- Includes an AI prompt that turns a rough transcript into the right format.
- Gives each person a colour, and remembers your friends, your style and your recent videos.
- Can outline the letters, and shows what phone apps cover when you move a caption on a vertical video.
- Can put a box behind the captions, in any colour, see-through or solid, with square or round corners.
- Stacks captions when people talk over each other, upwards at the bottom of the video and downwards at the top.
- Fills in missing times: hold Space while each caption is spoken, for everyone or one person at a time, or let CUE listen and match the words on your own computer.
- Lets you fix the words: double-click a caption and type, split or join captions, or find and replace.
- Shows the sound on the timeline, and can repeat one caption while you adjust it.
- Moves, deletes or hands over several captions at once. Click a name on the timeline to select everything that person says.
- Lets you drag captions on the video and on a timeline, for one caption, one person or everyone.
- Exports a finished video as MP4 (H.264), as MP4 (H.265, which keeps HDR and 10-bit colour and can make the smallest files) or as ProRes 422 HQ for more editing. Each MP4 comes in best quality or a smaller file, and can be made faster with an NVIDIA or AMD graphics card.
- Or exports only the captions, as a transparent ProRes 4444 `.mov` to lay over an edit in DaVinci Resolve.
- Or exports the words as SRT, VTT or plain text, with or without names, for YouTube or another editor.
- Uses any font on your computer: search for one by name, and see each written in its own letters. Two come with the app.
- Draws colour emoji, the same in the preview and the export. In a caption, press Windows + . to pick one.
- Has a dark and a light theme.
- Opens the way you left it: window size, place on the screen, fullscreen, panels, volume and your spot in each video. (On Linux with Wayland, the desktop decides where windows go.)
- Tells you when there is a newer version. On Windows it downloads it while you work and installs it when you press **Restart to update**. Your version number is in the menu.
- Saves as you go, next to the video, in a file ending `.cue.json`. If two windows change the same video, it asks which version to use and keeps both.

## Transcript format

```
[00:13.50 - 00:14.40] Kai: guys we haven't-
[00:15.10] Zach: no such thing
Zach: OH MY GOD!?
```

Times are optional. The AI prompt is in [assets/llm_prompt.md](assets/llm_prompt.md), and the app has a button that copies it.

## Run it on Linux

Needs Rust, a C compiler, `ffmpeg` (with libass) and the ALSA development files.

```
./open
./open video.mp4 transcript.txt
```

To update, run `git pull`, then `./open` again. CUE tells you when there is something new.

For automatic timing, the first run also builds `transcribe-cli` (this needs `cmake` and takes a minute or two) and fetches `whisper-cli`, unless they are installed.

## Build the Windows version

On Arch Linux, set up the tools once. `rustup` replaces the `rust` package.

```
sudo pacman -S rustup mingw-w64-gcc cmake unzip libarchive
rustup default stable
rustup target add x86_64-pc-windows-gnu
```

Then:

```
./package-windows.sh
```

The first time, this also builds `transcribe-cli` and `whisper-cli`, which takes about ten minutes. It makes `dist/CUE-windows.zip`. Unzip it on the Windows computer and open `CUE.exe`; nothing needs installing.

## Make a release

1. Raise `version` in `Cargo.toml`, run `cargo build` so `Cargo.lock` follows, then commit and push.
2. Write what changed in a text file.
3. Run `./release.sh notes.md`. It runs the tests, builds the Windows zip and publishes it on GitHub under a tag such as `v0.1.0`. It needs the [GitHub CLI](https://cli.github.com), signed in.

Everyone's CUE then offers that version, and shows the text of the release. It leaves out anything under the heading `## Download`. Do not rename `CUE-windows.zip` or the `CUE` folder inside it, because older versions look for those names.

## Tests

```
cargo test
```

The tests render real clips with ffmpeg and check that the preview and the export agree to within a few pixels. The interface tests need a working graphics driver.

## How it fits together

| File | Job |
|---|---|
| `src/transcript.rs` | reads and writes transcripts |
| `src/fonts.rs` | finds the fonts on the computer |
| `src/layout.rs` | caption size, wrapping, stacking and animation, for both preview and export |
| `src/ass.rs`, `src/export.rs` | the final render, through ffmpeg and libass |
| `src/raster.rs`, `src/ui/preview.rs` | the live preview |
| `src/timing/` | tapping along, the speech models, listening and matching the words |
| `src/settings.rs` | what CUE remembers between videos |
| `src/update.rs`, `src/download.rs` | finding, fetching and installing a newer version |
| `src/media.rs` | video details and playback |

## Licence

CUE (Captioning Utility Engine), Copyright (C) 2026 Zachary Xu.

CUE is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](LICENSE) as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It comes with no warranty.

This covers the app, not the videos you make with it.

## Credits

- **Theme:** [Catppuccin](https://github.com/catppuccin/catppuccin) Macchiato (dark) and Latte (light), by Catppuccin (MIT)
- **Speech recognition:** [Cohere Transcribe 2.0 nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere (Apache 2.0) for English, run by [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) by its authors (MIT). [Whisper](https://github.com/openai/whisper) by OpenAI (MIT) for other languages, run by [whisper.cpp](https://github.com/ggml-org/whisper.cpp) by the ggml authors (MIT)
- **Fonts:** [Anton](https://github.com/googlefonts/AntonFont) and [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic) (both SIL OFL 1.1), Ubuntu Light (Ubuntu Font Licence 1.0), [Hack](https://github.com/source-foundry/Hack) (MIT and Bitstream Vera) and [emoji-icon-font](https://github.com/jslegers/emoji-icon-font) (MIT). Emoji are [Twemoji](https://github.com/jdecked/twemoji) by Twitter, Inc and other contributors ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), converted into a font with `emoji-font.sh`. Impact is used if it is on your computer and is not included.
- **Video:** [FFmpeg](https://ffmpeg.org) (GPL in the Windows zip), with libass and x264
- **Interface:** [egui](https://github.com/emilk/egui) (MIT or Apache 2.0)

[CREDITS.md](CREDITS.md) has the full list. [THIRD-PARTY-LICENCES.txt](THIRD-PARTY-LICENCES.txt) has the licence texts. After changing dependencies, run `./third-party.py` to update both.
