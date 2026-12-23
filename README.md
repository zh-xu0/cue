# CUE (Captioning Utility Engine)

A small desktop app that adds colour-coded, animated captions to videos. Give it a video and a transcript that says who said what, pick a colour for each person, adjust anything you like, and export. Works with landscape and vertical video on Windows and Linux.

## What it does

- Reads a simple transcript format, SRT or VTT, and reports lines it cannot read by number.
- Can write the captions itself: Whisper detects the language and listens on your own computer. It cannot tell voices apart, so you press 1, 2, 3 to say who said each line.
- Includes an AI prompt that turns a rough transcript into the right format.
- Gives each person a colour and remembers it by name for the next video.
- Stacks captions when people talk over each other.
- Fills in missing times: hold Space while each line is spoken, or let Whisper match the words on your own computer.
- Lets you drag captions on the video and on a timeline, for one caption, one person or everyone.
- Exports a finished MP4, or a transparent ProRes 4444 `.mov` to lay over an edit in DaVinci Resolve.
- Has a dark and a light theme.
- Saves as you go, next to the video, in a file ending `.cue.json`.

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

The first run also fetches `whisper-cli` for automatic timing if it is not installed.

## Build the Windows version

On Arch Linux, set up the tools once. `rustup` replaces the `rust` package.

```
sudo pacman -S rustup mingw-w64-gcc unzip libarchive
rustup default stable
rustup target add x86_64-pc-windows-gnu
```

Then:

```
./package-windows.sh
```

This makes `dist/CUE-windows.zip`. Unzip it on the Windows computer and open `CUE.exe`; nothing needs installing.

## Tests

```
cargo test
```

The tests render real clips with ffmpeg and check that the preview and the export agree to within a few pixels. The interface tests need a working graphics driver.

## How it fits together

| File | Job |
|---|---|
| `src/transcript.rs` | reads transcripts |
| `src/layout.rs` | caption size, wrapping, stacking and animation, for both preview and export |
| `src/ass.rs`, `src/export.rs` | the final render, through ffmpeg and libass |
| `src/raster.rs`, `src/ui/preview.rs` | the live preview |
| `src/timing.rs` | tap-to-time and Whisper matching |
| `src/media.rs` | video details and playback |

## Licence

CUE (Captioning Utility Engine), Copyright (C) 2026 Zachary Xu.

CUE is free software: you can redistribute it and/or modify it under the terms of the [GNU General Public License](LICENSE) as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It comes with no warranty.

This covers the app, not the videos you make with it.

## Credits

- **Theme:** [Catppuccin](https://github.com/catppuccin/catppuccin) Macchiato (dark) and Latte (light), by Catppuccin (MIT)
- **Speech recognition:** [Whisper](https://github.com/openai/whisper) by OpenAI (MIT), run by [whisper.cpp](https://github.com/ggml-org/whisper.cpp) by the ggml authors (MIT)
- **Fonts:** [Anton](https://github.com/googlefonts/AntonFont) (SIL OFL 1.1), Ubuntu Light (Ubuntu Font Licence 1.0), [Hack](https://github.com/source-foundry/Hack) (MIT and Bitstream Vera) and [emoji-icon-font](https://github.com/jslegers/emoji-icon-font) (MIT). Impact is used if it is on your computer and is not included.
- **Video:** [FFmpeg](https://ffmpeg.org) (GPL in the Windows zip), with libass and x264
- **Interface:** [egui](https://github.com/emilk/egui) (MIT or Apache 2.0)

[CREDITS.md](CREDITS.md) has the full list. [THIRD-PARTY-LICENCES.txt](THIRD-PARTY-LICENCES.txt) has the licence texts. After changing dependencies, run `./third-party.py` to update both.
