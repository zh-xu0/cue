# CUE (Captioning Utility Engine)

CUE adds colour-coded, animated captions to videos. Give it a video and say who said what, pick a colour for each person, and export. It works on Windows and Linux, with landscape and vertical videos.

![CUE with a video of a campsite at sunset. Two people talk at once, one captioned in green and one in white, and every caption is on a timeline below.](.github/screenshot.png)

The captions in the finished video:

![Captions pop in one after another over a campsite at sunset, in a colour for each person. When two people talk at once, their captions stack.](.github/captions.webp)

## What it does

- **Writes the captions for you**, or reads your transcript: plain text, SRT, VTT, or one copied from YouTube. Listening happens on your own computer, best in English and in 20 other languages too.
- **Gives each person a colour**, and remembers them for the next video.
- **Finds the times:** let CUE listen, or hold Space while each caption is spoken.
- **Lets you change everything:** drag captions on the video or the timeline, edit the words, and use any font, emoji, an outline or a box behind the text.
- **Exports** a finished MP4 or MOV, only the captions on a see-through video for DaVinci Resolve, or the words as SRT, VTT or text.
- **Saves as you go**, next to your video.

## Install

### Windows 10 or 11

1. [Download CUE-windows.zip](https://github.com/zh-xu0/cue/releases/latest/download/CUE-windows.zip).
2. Right-click it, choose **Extract All**, and open `CUE.exe` in the new folder.

Windows may warn that it does not know the app: choose **More info**, then **Run anyway**. CUE tells you when there is a newer version and can install it for you.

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
git clone https://github.com/zh-xu0/cue.git
cd cue
git checkout $(git describe --tags --abbrev=0)    # the latest release
./open
```

The first time takes a few minutes. After that, `./open` starts CUE. When there is a new release, CUE shows the command that updates it.

For changes that are not released yet, run `git switch main`, `git pull` and `./open`. CUE then says "unreleased changes" after its version number.

To build the Windows version yourself, see [scripts](scripts/README.md).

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
- **Video:** [FFmpeg](https://ffmpeg.org), with libass and x264
- **Interface:** [egui](https://github.com/emilk/egui)

[CREDITS.md](CREDITS.md) lists everyone and their licences.

## Licence

Copyright (C) 2026 Zachary Xu. CUE is free software under the [GNU General Public License](LICENSE), version 3 or any later version. You may use, share and change it under that licence, and it comes with no warranty. The videos you make with it are yours.
