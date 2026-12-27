<h1><img src="assets/icon/icon.svg" width="40" alt=""> CUE</h1>

**Captions for videos of people talking over each other.** CUE (Captioning Utility Engine) gives every person a colour, makes each caption pop in when it is said, and stacks them when everybody talks at once. It can write the captions for you.

Free and open source, for Windows and Linux. Your videos never leave your computer.

**[Download for Windows](https://github.com/zh-xu0/CUE/releases/latest)** (about 110 MB, nothing to install) · [Linux](#linux)

![CUE in use. A caption is double-clicked on the video and a word is typed, a corner is pulled to make the captions larger, they are dragged higher, and a press on 2 turns one caption green for the second person. Then the video plays with all captions.](.github/demo.webp)

And this is the finished video:

![Captions pop in one after another over a campsite at sunset, in a colour for each person. When two people talk at once, their captions stack.](.github/captions.webp)

## Why CUE

Captioning is the slowest part of making a video with friends. In most editors every line is a text box that you type, colour, place, animate and time by hand, and then do again for the next line. In CUE you do this instead:

| By hand in an editor | In CUE |
|---|---|
| Type every line | CUE listens and writes them, or reads your transcript |
| Colour every text box | Press 1, 2 or 3 to say who said it |
| Drag every text box into place | Drag one caption, and all of them follow |
| Find the start and end of every line | CUE finds them, or you hold Space while a line is spoken |
| Move captions apart when people talk at once | They stack by themselves |

## What it does

- **Writes the captions for you**, or reads your transcript: plain text, SRT, VTT, or one copied from YouTube. It knows 21 languages, and hears these best: English, Arabic, Chinese, Dutch, French, German, Italian, Japanese, Korean, Polish, Portuguese, Spanish and Vietnamese. If a recording has several sound tracks, such as the game and your voice, choose the one it listens to.
- **Tells the voices apart**, for up to eight people, and gives every caption its person. You name them, and correct what it got wrong. Most of it is right, but not where two talk at once.
- **Gives each person a colour**, and remembers them for the next video.
- **Finds the times:** let CUE listen, or hold Space while each caption is spoken.
- **Lets you change everything on the video itself:** double-click a caption to type, drag it to move it, pull a corner to resize it. Use any font, emoji, an outline, or a box behind the text.
- **Has effects to put on top of each other:** pop, fade, slide, swing, shake, sway and pulse, each with its own sliders. Use them for all captions, or for a single one.
- **Is quick from the keyboard:** hear a line again while you type, split it, join it, or make it bigger for shouting, with one key each. Copy, cut and paste captions with Ctrl+C, Ctrl+X and Ctrl+V.
- **Puts stars into swear words**, if you want: f\*\*k. Choose how strict it is, add words of your own, and allow the ones that you do not mind. The words that you wrote stay in the project, so you can turn it off again.
- **Keeps a split line together:** where two captions touch, you move the end of one and the start of the next in one go.
- **Knows phone videos:** it shows what TikTok, Reels and Shorts cover with their buttons, and can write short captions of about three words.
- **Exports** a finished MP4 or MOV, only the captions on a see-through video for DaVinci Resolve, or the words as SRT, VTT or text.
- **Saves as you go**, next to your video.
- **Works in any language**, also Arabic, Hebrew, Hindi and Thai, with landscape and vertical videos.

![The whole window of CUE: the list of captions, the video with two people talking at once, the text and size of the chosen caption, and a timeline with a row for each person.](.github/screenshot.png)

## Install

### Windows 10 or 11

1. Open [the newest version](https://github.com/zh-xu0/CUE/releases/latest) and download the zip for Windows.
2. Right-click it and choose **Extract All**. CUE does not work from inside the zip.
3. In the new folder, open the `CUE` folder, then `CUE.exe`.

Windows may warn that it does not know the app, because it is not signed: choose **More info**, then **Run anyway**. If the browser says that the zip is not commonly downloaded, choose to keep it.

CUE needs an Intel or AMD processor, 64-bit Windows, and about 300 MB. There is nothing else to install.

### Linux

CUE is built from its source on your computer. You type a few commands, and after that CUE is in your application menu.

**1. Install what it needs.** On Arch:

```
sudo pacman -S --needed git rust base-devel cmake ffmpeg alsa-lib libxkbcommon-x11
```

On Debian or Ubuntu:

```
sudo apt install git build-essential pkg-config cmake curl ffmpeg libasound2-dev libxkbcommon-x11-0
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

The second line installs [Rust](https://rustup.rs), because the one from `apt` is too old. Press Enter when it asks, then **open a new terminal**.

Debian 13 and Ubuntu 26.04 or newer are fine. Ubuntu 24.04 works too, but its FFmpeg is older, and the colours of the captions in finished videos come out a little different there.

On another system you need Git, Rust 1.96 or newer, CMake, FFmpeg 7 or newer, a C and C++ compiler, the ALSA development files, and libxkbcommon with its part for X11.

With only a window manager, such as i3 or Openbox, also install `zenity`. Without it, or a desktop portal, the button **Open a video** can do nothing.

**2. Download it and choose the latest release:**

```
git clone https://github.com/zh-xu0/CUE.git
cd CUE
git checkout $(git describe --tags --abbrev=0)
```

Git answers with a long note about a "detached HEAD". That is fine.

**3. Build and open it:**

```
./open
```

The first time takes 5 to 10 minutes and about 2 GB of space (on Debian and Ubuntu 3.5 GB, with Rust). After that, open CUE from the application menu or with `./open`. Wayland and X11 both work. Only with GNOME or Hyprland on Wayland you cannot drop files on the window: press Ctrl+O there.

## Your first video

1. **Open your video**, or drop it on the window. The window "Add captions" opens by itself. If you were working on another video, CUE saves that one first.
2. **Get the words in.** Press **Write captions from the video**. The first time, CUE downloads a speech model (335 MB for English and the 12 other languages that it hears best, up to 488 MB for the rest) and a model that tells voices apart (109 MB). After that it works without the internet. Or paste a transcript that you already have, and press **Use this transcript**.
3. **Say who is who.** If CUE wrote the captions, it lists the voices that it heard: press the triangle to hear one, and type the name. If one person is there twice, give both the same name. Then press **Continue**, play the video, and press 1, 2 or 3 where a caption has the wrong person. Where it says "who?", CUE was not sure. With a transcript, choose a colour for everyone, and press **Continue**.
4. **Fix the words.** Press Enter to type in a caption, Ctrl+Space to hear it again, and Ctrl+Enter to go on to the next.
5. **Add missing times.** Only captions of a transcript can miss theirs. Press the button that says so at the top. Choose **Auto-time**, or **Start tapping** and hold Space while each caption is spoken.
6. **Press Export.**

| Choose | For |
|---|---|
| Video, MP4 | sharing and uploading. Plays everywhere |
| Video, MP4 (H.265) | HDR videos and the smallest files. Some apps cannot open it |
| Video, MOV (ProRes) | more editing. Top quality, very large |
| Captions only | DaVinci Resolve: put the file on the track above your edit. If the edges look wrong, right-click the clip, choose **Clip Attributes**, and set **Alpha Mode** to **Straight** |
| Transcript | subtitles for YouTube or another editor, as SRT, VTT or text |

Press **F1** in CUE to see the keyboard shortcuts and to search in them, or right-click a caption to see what you can do with it.

### Transcripts

```
[00:13.50 - 00:14.40] Kai: guys we haven't-
[00:15.10] Zach: no such thing
Zach: OH MY GOD!?
```

Times are optional. If yours looks different, **Copy AI prompt** in the transcript window gives you a text that has an AI chat tidy it up.

## Update

CUE looks for a new version when it opens. You can turn that off under **Updates** in the menu, where you also see your version. Your captions and settings stay when you update.

**Windows:** press **Update** at the top, then **Download**. Go on working, and press **Restart to update** when it suits you. To do it by hand, close CUE, download the newest zip, extract it to a new folder, and delete the old CUE folder unless you keep files of your own in it.

**Linux:** close CUE, and run this in the `CUE` folder:

```
git switch main
git pull
git checkout $(git describe --tags --abbrev=0)
./open
```

Leave out the `git checkout` line to try changes that are not released yet. CUE then says "unreleased changes" after its version number.

## Look after it

**Your captions** are next to each video. `trip.mp4` has its captions in `trip.mp4.cue.json`. If you rename, move or back up a video, do the same with that file. If they were made with a newer CUE and have something in them that yours does not know, CUE says so. You can update, or open them without it. A copy of the file is kept then.

**CUE's own files** are in `%LOCALAPPDATA%\CUE` on Windows (paste it into the address bar of File Explorer) and in `~/.local/share/CUE` on Linux:

| | What it is |
|---|---|
| `models` | the models for words and voices, up to 1.1 GB. Delete the folder to free space. CUE downloads one again when it needs it |
| `projects` | captions of videos in folders where CUE could not write. To use one, copy it next to its video and name it like the video, with `.cue.json` after it. The names here are codes, so open a file in a text editor to see whose captions it has |
| `settings.json` | your style, people and recent videos |
| `crash.txt` | why CUE closed by itself, if it ever did |

- **Start fresh:** press **Reset all settings** in the menu. Your captions, people and recent videos stay. To forget those people and videos too, close CUE and delete `settings.json`.
- **Free space on Linux:** run `cargo clean` in the `CUE` folder. Until the next `./open`, which builds everything again, CUE does not open from the application menu.
- **Remove CUE:** delete the folder you extracted or cloned, and CUE's own folder above. Look in `projects` first. On Linux, also delete `~/.local/share/applications/CUE.desktop`, and Rust with `rustup self uninstall` if you only installed it for CUE. If Rust came from your system, `~/.cargo/registry` still has about 400 MB that it downloaded, which you can delete too. The files next to your videos stay until you delete them.

## If something goes wrong

- **"Smart App Control blocked an app":** some computers with Windows 11 refuse every app that is not signed, and have no button to allow just one. The setting is in Windows Security, under **App & browser control**. Turning it off lets CUE run, but it protects you less from all other apps too.
- **CUE cannot open its window:** update the graphics driver: [AMD](https://www.amd.com/en/support/download/drivers.html), [NVIDIA](https://www.nvidia.com/en-us/drivers/) or [Intel](https://www.intel.com/content/www/us/en/download-center/home.html).
- **A large video looks wrong or stutters:** turn off **Play with graphics card** in the menu. It is there while a large video, such as 4K, is open.
- **Arabic or Hebrew words stand in the wrong order while you type:** on the video they are right. Those two are typed in the box at the side, not on the video.
- **A letter looks different:** if a font does not have it, CUE borrows another font from your computer. The export looks the same as CUE.
- **Something else:** [tell me about it](https://github.com/zh-xu0/CUE/issues/new/choose). Paste what `crash.txt` says, without anything private. The Windows version has not run on many different computers yet, so I am glad to hear how it goes there.

## Credits

Made by Zachary Xu, with the work of many others:

- **Colours:** [Catppuccin](https://github.com/catppuccin/catppuccin) Macchiato and Latte
- **Speech recognition:** [Cohere Transcribe 2.0 nano](https://huggingface.co/CohereLabs/cohere-transcribe-2.0-nano) by Cohere, [Whisper](https://github.com/openai/whisper) by OpenAI, [transcribe.cpp](https://github.com/handy-computer/transcribe.cpp) and [whisper.cpp](https://github.com/ggml-org/whisper.cpp). [Nemotron 3 Diarization](https://huggingface.co/nvidia/Nemotron-3-Diarization) by NVIDIA tells the voices apart
- **Fonts and emoji:** [Anton](https://github.com/googlefonts/AntonFont), [Noto Sans](https://github.com/notofonts/latin-greek-cyrillic), and [Twemoji](https://github.com/jdecked/twemoji) by Twitter, Inc and other contributors ([CC BY 4.0](https://creativecommons.org/licenses/by/4.0/), converted into a font)
- **Video:** [FFmpeg](https://ffmpeg.org), with libass, x264 and x265
- **Interface:** [egui](https://github.com/emilk/egui)

[CREDITS.md](CREDITS.md) lists everyone and their licences.

## To work on CUE

[This page](scripts/README.md) shows how the code fits together, and how to test it and build the Windows version.

## Licence

Copyright (C) 2026 Zachary Xu. CUE is free software under the [GNU General Public License](LICENSE), version 3 or any later version. You may use, share and change it under that licence, and it comes with no warranty. The videos you make with it are yours.
