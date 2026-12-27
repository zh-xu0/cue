# To work on CUE

`./open` builds CUE with your changes and starts it. Run everything here from the main folder.

## How the code fits together

| Part | Job |
|---|---|
| `src/model.rs` | a project: people, captions and style. What is saved, undone and exported |
| `src/app/` | what the app is doing, and everything a button or key can start |
| `src/transcript.rs` | reads and writes transcripts, SRT and VTT |
| `src/layout.rs` | the size, place, lines and animation of every caption, for both the preview and the export |
| `src/effect.rs`, `src/ui/effect_list.rs` | the effects, such as Pop and Shake: how they move a caption, and where they are chosen |
| `src/censor.rs`, `assets/swear-words.txt` | put stars into swear words. The second one is the list of them, to which words can be added |
| `src/raster.rs`, `src/ui/preview.rs` | draw the captions in the app |
| `src/ass.rs`, `src/export.rs` | draw them in the exported video, through FFmpeg and libass |
| `src/font.rs`, `src/fonts.rs`, `src/shape.rs`, `src/emoji.rs` | fonts, languages whose letters join, and emoji |
| `src/timing/` | listening, matching words to captions, and tapping along |
| `src/media.rs`, `src/standby.rs` | read and play the video. The second one keeps players ready for where it may go on |
| `src/ui/` | the window: panels, timeline, dialogs |
| `src/settings.rs` | what CUE remembers between videos |
| `src/tools.rs` | runs the helper programs, and cleans up after them |
| `src/update.rs`, `src/download.rs` | finds, downloads and installs a newer version |
| `src/credits.rs` | everyone whose work is in CUE |
| `src/wayland.rs` | hears about files that are dropped on the window, on Linux with Wayland |
| `tests/render.rs`, `tests/gui/` | check that the preview and the export agree, and use the interface like a person |

## Test

Run `cargo test`. It needs FFmpeg and a graphics driver, and takes a few minutes. No window opens. To keep pictures of the windows, put `CUE_SHOTS=FOLDER` in front, with a folder that exists.

On GitHub the same tests run on Linux and Windows after every push. The [Actions](https://github.com/zh-xu0/CUE/actions) page shows the result.

A repaired mistake gets a test that fails without the repair.

## Scripts

| Script | Job |
|---|---|
| `package-windows.sh` | builds the zip, such as `dist/CUE-1.4.0-windows.zip` |
| `release.sh` | tests, builds and publishes a release |
| `build-listener.sh` | builds the program that listens to English. The others call it |
| `third-party.py` | updates the credits and licence texts, and stops if a library has a licence that CUE may not use. Run it after changing dependencies |
| `ffmpeg-source.sh` | collects the source and licences of the FFmpeg in the zip. Run it after changing FFmpeg. Needs `podman` and about 5 GB |
| `ffmpeg-licences.py` | writes `licences/ffmpeg-libraries.txt`. `ffmpeg-source.sh` calls it |
| `emoji-font.sh` | makes the emoji font. Only for adding newer emoji. Needs [uv](https://docs.astral.sh/uv/) |

## Build the Windows version

It needs Rust 1.96 or newer. On Arch Linux, set up the tools once. `rustup` replaces the `rust` package.

```
sudo pacman -S --needed git base-devel rustup mingw-w64-gcc cmake curl unzip libarchive
rustup default stable
rustup target add x86_64-pc-windows-gnu
```

Then run `scripts/package-windows.sh`. The first time takes about ten minutes.

## Release

1. Raise `version` in `Cargo.toml` and run `cargo build`, which changes `Cargo.lock` too. Then commit and push both.
2. Write what changed in `dist/notes.md`. Git ignores that folder. The link to the zip has to name the new version. CUE shows the text to people who get the update, except what is under `## Download`.
3. Run `scripts/release.sh dist/notes.md`. It needs the [GitHub CLI](https://cli.github.com), signed in. If the source of FFmpeg is not on GitHub yet, it uploads that too, from `dist/ffmpeg-source`.

Keep the name of the zip, such as `CUE-1.4.0-windows.zip`, and of the folder inside it, `CUE`: other versions look for them when they update. Never delete a release called `ffmpeg-...` while a zip with that FFmpeg can be downloaded: the GPL asks for its source.
