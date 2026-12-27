CUE (Captioning Utility Engine)

1. Right-click the zip and choose "Extract All". CUE does not work from inside
   the zip. In the new folder, open the folder called CUE.
   Keep CUE.exe and the "tools" folder together.
2. Double-click CUE.exe.
   Windows may say it does not recognise the app, because it is not signed.
   Click "More info", then "Run anyway". It only asks once.
3. Open your video, or drop it on the window. Press "Write captions from the
   video". CUE listens and writes them. The first time, it downloads what it
   needs for that.
4. CUE lists the voices that it heard. Press the triangle to hear one, and type
   the name. Then play the video, and press 1, 2 or 3 where a caption has the
   wrong person.
5. Press "Export".

Did you write a transcript already? Paste it, or open the file, and press
"Use this transcript". If it is untidy, press "Copy AI prompt", paste that into
ChatGPT, Claude or similar, and add your transcript after it. Paste the answer
back into CUE.

Captions without a time? Click "without a time" at the top, then "Auto-time" or
"Start tapping". To tap, hold Space while each caption is spoken. When people
talk over each other, choose one person beside "Start tapping" and do them one
at a time.

Which export?
MP4            plays everywhere. Best for uploading and sharing
MP4 (H.265)    keeps HDR, and can make the smallest files. Takes longer, and some
               apps cannot open it
MOV (ProRes)   for more editing. Top quality, but very large
Captions only  a see-through .mov to lay over your edit
Transcript     only the words, as SRT, VTT or plain text, for YouTube or
               another editor

Using it with DaVinci Resolve
Export "Captions only", then put the .mov on the track above your edit,
lined up with the start. If the caption edges look wrong, right-click the
clip, choose Clip Attributes, and set Alpha Mode to Straight.

Your captions
They save by themselves next to the video. The captions of trip.mp4 are in
trip.mp4.cue.json. If you rename, move or copy a video, do the same with that
file. If CUE cannot write in that folder, it keeps the captions in its own
folder instead (see "Keep it tidy").
If the same video is open in two CUE windows, CUE asks which version to use and
keeps a copy of the other.
If the captions were made with a newer CUE and have something in them that yours
does not know, CUE says so. You can update, or open them without it.

What it needs
Windows 10 or 11, 64-bit, with an Intel or AMD processor. Nothing else has to be
installed. Writing captions and Auto-time download a speech model the first
time: 335 MB for English and the 12 other languages that CUE hears best, up to
488 MB for the rest. Telling the voices apart downloads another 109 MB. After
that they work offline. Your videos never leave your computer.

Updates
CUE asks GitHub for a newer version when it opens, and sends nothing about you
or your videos. If there is one, press "Update" at the top, then "Download". Go
on working, and press "Restart to update" when it suits you. The same window,
"Updates" in the menu, shows your version and has a switch to turn this off.
Keep the CUE folder where Windows lets you change files, such as Documents.

Keep it tidy
CUE has a folder of its own. To see it, paste %LOCALAPPDATA%\CUE into the address
bar of File Explorer.
  models         the speech models, up to 1 GB. You may delete this folder. CUE
                 downloads a model again when it needs it
  projects       captions of videos in folders where CUE could not write. The
                 names are codes: open a file in Notepad to see its captions
  settings.json  your style, people and recent videos
  crash.txt      says why, if CUE ever closed by itself
To remove CUE, delete the CUE folder and this one. Look in "projects" first. The
.cue.json files next to your videos stay until you delete them.

If something goes wrong
CUE.exe is missing after an update: start "CUE (before the update).exe". It
   repairs the rest.
"Smart App Control blocked an app": some computers with Windows 11 refuse every
   app that is not signed, and have no button to allow just one. It is in Windows
   Security, under "App & browser control". Turning it off lets CUE run, but it
   protects you less from all other apps too.
CUE cannot open its window: update the driver of your graphics card, from the
   website of AMD, NVIDIA or Intel.
A large video looks wrong or stutters: turn off "Play with graphics card" in the
   menu. It is there while a large video, such as 4K, is open.
Letters of your language look different: the font does not have them, so CUE
   borrows another font from your computer. The export looks the same as in CUE.
   In the boxes where you type, Arabic and Hebrew words can stand in the wrong
   order. On the video they are right.
Something else: https://github.com/zh-xu0/CUE/issues

Good to know
Fonts          in the Style tab, click the font's name to use any font on your
               computer. A project opened on a computer without that font uses
               another one and says so
Emoji          while typing, press the Windows key and the full stop
Phone videos   press G to see what TikTok, Reels and Shorts cover
Start again    "Reset all settings" in the menu goes back to how CUE came. Your
               captions and people stay

Shortcuts (also in the app: click the keyboard icon or press F1)

Play and listen
Space or K     play or pause
R              hear the chosen caption once
L              repeat it, or stop
Left / Right   one frame back or forward (Shift too: one second)
Home / End     start or end of the video

Fix the words
Enter          type in the chosen caption, and again when done
Ctrl+Enter     finish, and go on to the next caption
Shift+Enter    new line
Ctrl+Space     hear the caption while you type
Ctrl+B         split it at the text cursor
Ctrl+F         find and replace (F3 and Shift+F3 go through what was found)
Ctrl+Up / Down previous or next caption that needs fixing

Say who, and change captions
1 to 9         who said it, also while it plays
N              add a caption here
S              split it at the playhead
M              join it with that person's next one, or join the chosen ones
H              bigger, for shouting (again: as it was)
E              shake, or stop shaking
Ctrl+X, C, V   cut, copy, paste at the playhead
Delete         delete it (or Backspace)

Time
I / O          start or end it at the playhead (Shift too: go there)
Alt+Left/Right move it by one frame (Shift too: ten)

Tapping along
Space          hold it while the caption is spoken
Backspace      do the last one again
Down           skip this one
Left           2 seconds back
P              play or pause
Esc            stop

Mouse
Double-click   a caption, on the video too: type in it
Right-click    a caption: everything you can do with it
Drag           a caption on the video to move it, its corners to resize it,
               its ends on the timeline to change its time
Shift+click    choose all up to this one (Ctrl+click: one more)
Click a name   on the timeline: choose all of that person's captions
Scroll         move along the timeline (Ctrl too: zoom)

View and file
Up / Down      previous or next caption (Shift too: choose more)
Ctrl+A         choose all captions
G              what phone apps cover, on tall videos
Ctrl+plus/minus  zoom the timeline (Ctrl+0: the whole video)
Ctrl+Z, Ctrl+Y undo, redo
Ctrl+O, S, E   open, save, export
Esc            choose none, or close what is open
F11            fullscreen, or back to a window

Credits
CUE is made by Zachary Xu. It is free software under the GNU GPL, version 3 or
later, with no warranty. The code is at https://github.com/zh-xu0/CUE
Its colours are Catppuccin Macchiato and Latte. It listens with Cohere Transcribe
by Cohere through transcribe.cpp for English and 12 other languages, and with
Whisper by OpenAI through whisper.cpp for the rest. Nemotron 3 Diarization by
NVIDIA tells the voices apart. The emoji are Twemoji by Twitter, Inc and other
contributors (CC BY 4.0). "Credits" in the app's menu and the "licences" folder
list everyone whose work is included.
