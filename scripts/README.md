# Scripts

For working on CUE itself. Run them from the main folder.

| Script | Job |
|---|---|
| `package-windows.sh` | builds `dist/CUE-windows.zip` |
| `release.sh` | tests, builds and publishes a release |
| `build-listener.sh` | builds the program that listens to English. The others call it |
| `third-party.py` | updates the credits and licence texts. Run it after changing dependencies |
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

## Test

Run `cargo test`. It needs ffmpeg and a working graphics driver.

## Release

1. Raise `version` in `Cargo.toml`, run `cargo build`, then commit and push.
2. Write what changed in a text file. CUE shows it to people who get the update, except what is under `## Download`.
3. Run `scripts/release.sh notes.md`. It needs the [GitHub CLI](https://cli.github.com), signed in. If the source of FFmpeg is not on GitHub yet, it uploads that too, from `dist/ffmpeg-source`.

Keep the names `CUE-windows.zip` and, inside it, `CUE`: older versions look for them when they update.
