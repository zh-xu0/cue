# CUE (Captioning Utility Engine)

CUE adds colour-coded, animated captions to videos. Give it a video and say who said what, pick a colour for each person, and export. It works on Windows and Linux, with landscape and vertical videos.

Free and open source, and your videos never leave your computer. **[Download for Windows](https://github.com/zh-xu0/CUE/releases/latest/download/CUE-windows.zip)** (about 115 MB) or [build it on Linux](#linux).

![CUE with a video of a campsite at sunset. Two people talk at once, one captioned in green and one in white, and every caption is on a timeline below.](.github/screenshot.png)

The captions in the finished video:

![Captions pop in one after another over a campsite at sunset, in a colour for each person. When two people talk at once, their captions stack.](.github/captions.webp)

## What it does

- **Writes the captions for you**, or reads your transcript: plain text, SRT, VTT, or one copied from YouTube. Listening happens on your own computer, best in English and in 20 other languages too.
- **Gives each person a colour**, and remembers them for the next video. Press the cross after a remembered name to forget it.
- **Finds the times:** let CUE listen, or hold Space while each caption is spoken.
- **Lets you change everything:** drag captions on the video or the timeline, double-click one to type in it right on the video, pull its corners to resize it, and use any font, emoji, an outline or a box behind the text.
- **Exports** a finished MP4 or MOV, only the captions on a see-through video for DaVinci Resolve, or the words as SRT, VTT or text.
- **Saves as you go**, next to your video.

Captions can be in any language, also Arabic, Hebrew, Hindi and Thai, and look the same in CUE as in the exported video. For letters that a font does not have, CUE borrows another font from your computer. In the boxes where you type, Arabic and Hebrew words can still stand in the wrong order; on the video they are right. Those two are typed in the box at the side, not on the video.

## What you need

**Windows:** 64-bit Windows 10 or 11. There is nothing else to install: the video and speech programs are in the zip, and the Visual C++ Redistributable is not needed. If CUE cannot open its window, update the graphics driver: [NVIDIA](https://www.nvidia.com/en-us/drivers/), [AMD](https://www.amd.com/en/support/download/drivers.html) or [Intel](https://www.intel.com/content/www/us/en/download-center/home.html). The graphics card also helps to play 4K and other large videos. If they look wrong or stutter, turn off "Play with graphics card" in the menu.

**Linux:** [Git](https://git-scm.com), [Rust](https://rustup.rs) 1.96 or newer, [CMake](https://cmake.org/download/), [FFmpeg](https://ffmpeg.org/download.html), a C and C++ compiler, and the ALSA development files. [The commands below](#linux) install them, except Rust on Debian and Ubuntu.

**Space and internet:** the Windows app takes about 300 MB. Linux needs more, because it builds the app. The first time CUE listens to a video it downloads a speech model: 335 MB for English, up to 488 MB for other languages. After that it works without the internet.

## Install

### Windows 10 or 11

1. [Download CUE-windows.zip](https://github.com/zh-xu0/CUE/releases/latest/download/CUE-windows.zip).
2. Right-click it and choose **Extract All**.
3. In the new folder, open the `CUE` folder, then `CUE.exe`.

Windows may warn that it does not know the app: choose **More info**, then **Run anyway**.

### Linux

CUE is built from its source. Install what it needs first:

```
# Arch
sudo pacman -S --needed git rust base-devel cmake ffmpeg alsa-lib

# Debian or Ubuntu, plus the latest Rust from https://rustup.rs
sudo apt install git build-essential pkg-config cmake curl ffmpeg libasound2-dev
```

Then download, build and open it:

```
git clone https://github.com/zh-xu0/CUE.git
cd CUE
git checkout $(git describe --tags --abbrev=0)    # the latest release
./open
```

The first time takes a few minutes. After that, `./open` starts CUE. It also adds CUE to your application menu. Wayland and X11 both work.

To build the Windows version yourself, see [scripts](scripts/README.md).

## Your first video

1. Open your video.
2. Paste a transcript. Or press **Write captions from the video**, then press 1, 2 and 3 to say who said each line.
3. If captions have no time yet, press **Auto-time**, or tap along with Space.
4. Press **Export**. For DaVinci Resolve, choose **Captions only** and put the file on the track above your edit.

Press F1 in CUE to see every keyboard shortcut, or right-click a caption to see what you can do with it.

## Update

CUE looks for a new version when it opens. Your version number is in the menu, and **Updates** there checks again. Your captions and settings stay when you update. To go back to how CUE came, press **Reset all settings** in the menu. Your captions and people stay.

### Windows

When there is a new version, CUE shows it once, and after that an **Update** button at the top. Press **Download** there, go on working, and press **Restart to update** when it suits you.

To do it by hand:

1. Close CUE and [download the newest zip](https://github.com/zh-xu0/CUE/releases/latest/download/CUE-windows.zip).
2. Extract it to a new folder, and open `CUE.exe` in the `CUE` folder there.
3. Delete the old CUE folder, unless you keep files of your own in it.

### Linux

Close CUE, then run this in the `CUE` folder:

```
git switch main
git pull
git checkout $(git describe --tags --abbrev=0)    # the latest release
./open
```

Leave out the `git checkout` line to try changes that are not released yet. CUE then says "unreleased changes" after its version number.

## Look after it

CUE keeps its own files here:

| | Folder |
|---|---|
| Windows | `%LOCALAPPDATA%\CUE` (paste it into the address bar of File Explorer) |
| Linux | `~/.local/share/CUE` |

- **Free some space:** close CUE and delete the `models` folder in there. CUE downloads a speech model again when it needs one. On Linux, `cargo clean` in the `CUE` folder removes the built files, and the next `./open` builds them again.
- **Start fresh:** close CUE and delete `settings.json` in there. This forgets your style, people and recent videos, but not your captions.
- **Back up your captions:** they are next to each video, in a file ending `.cue.json`. If CUE could not write there, they are in the `projects` folder in there.
- **Remove CUE:** delete the folder you extracted or cloned, and CUE's own folder above. On Linux, also delete `~/.local/share/applications/CUE.desktop`. Look in `projects` first, in case you still need those captions.
- **Something went wrong?** `crash.txt` in there says why CUE closed. Please [open an issue](https://github.com/zh-xu0/CUE/issues) and paste what it says, without anything private.

## Transcripts

```
[00:13.50 - 00:14.40] Kai: guys we haven't-
[00:15.10] Zach: no such thing
Zach: OH MY GOD!?
```

Times are optional. If yours looks different, **Copy AI prompt** in the app gives you a text that has an AI chat tidy it up.

## Credits

Made by Zachary Xu, with the work of many others:

- **Colours:** [Catppuccin](https://github.com/catppuccin/catppuccin) Macchiato and Latte
- **Speech recognition:** [Cohere Transcribe 2.0 nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere, [Whisper](https://github.com/openai/whisper) by OpenAI, [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and [whisper.cpp](https://github.com/ggml-org/whisper.cpp)
- **Fonts and emoji:** [Anton](https://github.com/googlefonts/AntonFont), [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic), and [Twemoji](https://github.com/jdecked/twemoji) by Twitter, Inc and other contributors ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), converted into a font)
- **Video:** [FFmpeg](https://ffmpeg.org), with libass, x264 and x265
- **Interface:** [egui](https://github.com/emilk/egui)

[CREDITS.md](CREDITS.md) lists everyone and their licences.

## Licence

Copyright (C) 2026 Zachary Xu. CUE is free software under the [GNU General Public License](LICENSE), version 3 or any later version. You may use, share and change it under that licence, and it comes with no warranty. The videos you make with it are yours.
