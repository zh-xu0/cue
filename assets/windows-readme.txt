CUE (Captioning Utility Engine)

1. Unzip the whole folder somewhere, for example your Desktop.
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

Using it with DaVinci Resolve
Export "Captions only", then put the .mov on the track above your edit,
lined up with the start. If the caption edges look wrong, right-click the
clip, choose Clip Attributes, and set the alpha mode to Straight.

Auto-time and writing captions download a speech model (488 MB) the first time. After that it
works offline. Your videos never leave your computer.
If Auto-time says whisper-cli stopped with an error, install the
"Microsoft Visual C++ Redistributable (x64)" from
https://aka.ms/vc14/vc_redist.x64.exe and try again.

Shortcuts (also in the app: click the keyboard icon or press F1)
Space          play or pause (hold it while tapping along)
Left / Right   one frame back or forward
Shift+Left / Right  one second back or forward
Up / Down      previous or next caption
1 to 9         give the selected caption to that person, go to the next
Enter          change the text of the selected caption (or double-click it)
I / O          start or end the selected caption at the playhead
Delete         delete the selected caption
Ctrl+Z         undo (Ctrl+Shift+Z to redo)
Scroll         move along the timeline (or drag the bar under it)
Ctrl+scroll    zoom the timeline

Your work saves by itself next to the video, in a file ending .cue.json.

Credits
CUE is made by Zachary Xu. It is free software under the GNU GPL, version 3 or
later, with no warranty. The code is at https://github.com/zh-xu0/cue
Its colours are Catppuccin Macchiato and Latte,
and Auto-time uses Whisper by OpenAI through whisper.cpp. Credits in the app's menu and
the "licences" folder list everyone whose work is included.
