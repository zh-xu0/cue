# CUE (Captioning Utility Engine)

A small desktop app that adds colour-coded, animated captions to videos. Give it a video and a transcript that says who said what, pick a colour for each person, adjust anything you like, and export. Works with landscape and vertical video on Windows and Linux.

## What it does

- Reads a simple transcript format, SRT or VTT, and reports lines it cannot read by number.
- Includes an AI prompt that turns a rough transcript into the right format.
- Gives each person a colour and remembers it by name for the next video.
- Stacks captions when people talk over each other.
- Fills in missing times: hold Space while each line is spoken, or let Whisper match the words on your own computer.
- Lets you drag captions on the video and on a timeline, for one caption, one person or everyone.
- Exports a finished MP4, or a transparent ProRes 4444 `.mov` to lay over an edit in DaVinci Resolve.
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

[MIT](LICENSE). The bundled Anton font is under the [SIL Open Font License](assets/Anton-OFL.txt). The Windows zip also contains ffmpeg (GPL) and whisper.cpp (MIT), with their licences.
