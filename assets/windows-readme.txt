CUE (Captioning Utility Engine)

1. Right-click the zip and choose "Extract All". CUE does not work from inside
   the zip. In the new folder, open the folder called CUE.
   Keep CUE.exe and the "tools" folder together.
2. Double-click CUE.exe.
   Windows may say it does not recognise the app, because it is not signed.
   Click "More info", then "Run anyway". It only asks once.
3. Open your video, then paste or open the transcript.

No proper transcript? In the transcript window, click "Copy AI prompt",
paste it into ChatGPT, Claude or similar, and add your rough transcript
after it. Paste the answer back into CUE.

No transcript at all? Click "Write captions from the video". CUE listens and
writes them. Then add everyone's name, and press 1, 2, 3 to say who said each
line.

Captions without a time? Click "without a time" at the top, then "Start
tapping". Hold Space while each caption is spoken. Backspace redoes the last
one, Down skips one, P pauses, and Esc stops. When people talk over each other,
choose one person beside "Start tapping" and do them one at a time.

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
clip, choose Clip Attributes, and set the alpha mode to Straight.

Auto-time and writing captions download a speech model the first time: 335 MB
for English, up to 488 MB for other languages. After that it works offline.
Your videos never leave your computer.
CUE needs Windows 10 or 11, 64-bit. Nothing else has to be installed.

Updates
CUE asks GitHub for a newer version when it opens, and sends nothing about you
or your videos. If there is one, press "Update" at the top, then "Download". Go
on working, and press "Restart to update" when it suits you. The same window,
"Updates" in the menu, shows your version and has a switch to turn this off.
Keep the CUE folder where Windows lets you change files, such as Documents.

Fonts
In the Style tab, click the font's name to use any font on your computer. A
project opened on a computer without that font uses another one and says so.
If the font does not have the letters of your language, CUE borrows another font
from your computer. The exported video looks the same as in CUE. In the boxes
where you type, Arabic and Hebrew words can still stand in the wrong order.

Settings
CUE remembers your last style for the next video. "Reset all settings" in the
menu goes back to how CUE came. Your captions and people stay.

Large videos
The graphics card helps to play 4K and other large videos. If they look wrong or
stutter, turn off "Play with graphics card" in the menu.

Emoji
While typing in a caption, press the Windows key and the full stop to pick one.

Shortcuts (also in the app: click the keyboard icon or press F1)
Space          play or pause (hold it while tapping along)
Left / Right   one frame back or forward
Shift+Left / Right  one second back or forward
Up / Down      previous or next caption
Home / End     start or end of the video
1 to 9         give the selected caption to that person, play the next
N              add a caption at the playhead
Double-click   on a caption on the video: type right there
Drag           a caption on the video to move it, or its corners to resize it
Enter          change the text of the selected caption in the box at the side,
               and again when done. Shift+Enter starts a new line, and
               Ctrl+Enter goes on to the next caption
Right-click    on a caption: everything you can do with it
Ctrl+Up / Down previous or next caption that needs fixing
Alt+Left / Right  move the selected captions by one frame (Shift too: ten)
L              repeat the selected caption, or stop
S              split the caption at the playhead
M              join the caption with that person's next one
Shift+click    select all captions up to this one (or Shift+Up / Down)
Ctrl+click     select one more caption (Ctrl+A for all)
Click a name   on the timeline: select all of that person's captions
Ctrl+F         find and replace words (F3 and Shift+F3 go through them)
I / O          start or end the selected caption at the playhead
Shift+I / O    go to where the selected caption starts or ends
Esc            clear the selection, or close what is open
Delete         delete the selected captions (or Backspace)
Ctrl+Z         undo (Ctrl+Y or Ctrl+Shift+Z to redo)
Ctrl+O         open a video
Ctrl+S         save now (CUE also saves by itself)
Ctrl+E         export
Scroll         move along the timeline (or drag it with the middle button)
Ctrl+scroll    zoom the timeline (or Ctrl+plus / minus, Ctrl+0 for all of it)
F11            fullscreen, or back to a window

Your work saves by itself next to the video, in a file ending .cue.json. If
that folder cannot be written to, CUE keeps it in its own folder instead.
If the same video is open in two CUE windows, CUE asks which version to use and
keeps a copy of the other.
If CUE ever closes by itself, %LOCALAPPDATA%\CUE\crash.txt says why.

Credits
CUE is made by Zachary Xu. It is free software under the GNU GPL, version 3 or
later, with no warranty. The code is at https://github.com/zh-xu0/CUE
Its colours are Catppuccin Macchiato and Latte,
and Auto-time uses Cohere Transcribe by Cohere through transcribe.cpp for
English, and Whisper by OpenAI through whisper.cpp for other languages. The emoji are
Twemoji by Twitter, Inc and other contributors (CC BY 4.0). Credits in the app's menu and
the "licences" folder list everyone whose work is included.
