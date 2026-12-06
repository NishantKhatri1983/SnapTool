# SnapTool

A small, lightweight screenshot and markup tool for Windows 11: region, window and full-screen capture, a manual
scrolling capture that stitches long pages as you scroll, screen recording to MP4 with the PC's sound and/or a microphone, and a simple editor (arrows, shapes, text, callouts, blur, crop, resize, print).
C# / .NET 8 (WPF + a WinForms capture overlay), no third-party packages. It idles at about 100 MB committed memory and 0% CPU.

![Editor](docs/editor_window.png)

## Download and install

Get the latest version from the [Releases page](https://github.com/NishantKhatri1983/SnapTool/releases/latest):

- **SnapTool-Setup-x.y.z.exe**: normal installer. Installs just for you (no admin rights needed); adds a Start menu entry, an uninstaller and (optionally) start with Windows.
- **SnapTool.exe**: portable, just run it.

### Updates

A copy installed with the installer keeps itself up to date. About 45 seconds after start, and then once a day, SnapTool looks for
a newer release here on GitHub. If it finds one it downloads the installer, checks it against the checksum GitHub publishes for
it, and installs it silently once no editor or capture is open, then restarts. Your settings (`%APPDATA%\SnapTool\settings.json`),
hotkeys and captures are never touched. **Check for updates…** in the tray menu, and the **Updates** section in Settings,
check on demand and let you turn the automatic check or the automatic install off. The portable exe only gets a notification that
opens the download page. Releases from before 1.3.0 could be installed for all users; uninstall that copy once (Windows Settings → Apps)
before running a newer setup, your settings stay.

> **Requires the Microsoft .NET Desktop Runtime 10 (x64)**, installed separately:
> [download it from Microsoft](https://dotnet.microsoft.com/download/dotnet/10.0) (choose *.NET Desktop Runtime* → Windows *x64*).
> SnapTool runs on any .NET Desktop Runtime from 8 up, but .NET 8 and 9 are out of support since November 2026, so install 10
> (long-term support until November 2028). The installer checks for a runtime and offers the link if it's missing.

The files aren't code-signed, so Windows SmartScreen may say *Windows protected your PC* the first time. Click *More info* → *Run anyway*.

## Build from source

Needs Windows 10/11 and the .NET SDK, version 8 or newer ([.NET 10 SDK](https://dotnet.microsoft.com/download/dotnet/10.0) recommended).
The app targets .NET 8 and runs on newer runtimes.

```
dotnet build -c Release
bin\Release\net8.0-windows\SnapTool.exe
```

`installer\build.ps1` builds the release files (portable exe and installer); the installer step needs [Inno Setup 6](https://jrsoftware.org/isdl.php).

SnapTool sits in the notification area. By default, click the icon to capture, double-click it to open the editor on the
last capture, and right-click it for the menu. What a click and a double-click do is set in Settings → General.

| Command line | Does |
|---|---|
| `SnapTool.exe` | Start the tray app |
| `SnapTool.exe --capture` | Start and capture immediately |
| `SnapTool.exe picture.png` | Open just the editor on a file |
| `SnapTool.exe --selftest [folder]` | Automated checks (scroll stitching, editor tools, crop, resize, undo) |

## Capturing

Press **Ctrl+Shift+S**. The screen freezes under a dimmed overlay:

- **Drag** to capture a region
- **Click** to capture the highlighted window (or the monitor when over the desktop)
- **F** / **Enter** captures the whole monitor
- **S** switches to scrolling capture (see below)
- **Arrow keys** move the cursor 1 px (Shift = 10 px). **Esc** or right-click cancels

### Scrolling capture

Press **Ctrl+Shift+Alt+S** (or **S** in the capture overlay), then click the window or drag the area to capture.
A thin frame marks the area and a small panel appears next to it. **You scroll**: mouse wheel, dragging the scrollbar, arrow or Page keys,
down or back up. SnapTool watches the area and adds new content as it appears, and the panel shows the height so far.
Press **Enter** or **End** (or click *Done*) when you have what you want, or **Esc** to cancel. The result is copied and saved like any capture.

- Fixed parts such as title bars, toolbars, sticky headers and footers appear once, not repeated.
- If you jump further than one screen at once (for example by flinging the scrollbar, or flicking the wheel hard in a
  browser that speeds up fast wheel turns), the panel says *Lost track – scroll back a little*.
  Scroll back until it overlaps what was already captured and it continues.
- Stretches with nothing to match, such as a blank gap taller than the area or many identical rows, are scrolled past
  at your recent speed. When there's really nothing to go on, SnapTool stops adding rows rather than guessing, so the
  result can miss part of such a stretch, but it never puts content in the wrong order.
- While the session runs, Enter, End and Esc go to SnapTool, not to the app you're scrolling.
- The old automatic mode (SnapTool scrolls with the mouse wheel) is still available: Settings → Scrolling capture → *How it scrolls*.

### Screen recording

Press **Ctrl+Shift+R** (or *Record screen* in the tray menu), choose the area exactly like for a capture (drag, click a window, or **F** /
**Enter** for the whole monitor). Recording starts at once: a red frame marks the area and a small bar below it shows the time with
**Pause**, **Sound**, **Mic** and **Stop**. Press the hotkey again (or **Stop**) to finish. The video is saved as an **MP4**
(H.264 video, AAC audio) in `Videos\SnapTool`, and the notification opens it in your default player.

- **Sound**: the PC's sound (whatever plays through the speakers or headphones) and/or a **microphone**, including a USB or other
  external one, chosen in Settings → Screen recording. When both are on they are mixed into one track; the *Sound* and *Mic*
  buttons on the bar switch either off and on while recording. By default only the PC's sound is recorded.
- The bar, the frame and notifications are never part of the video. The mouse pointer is (switch it off in Settings).
- It records the screen area as it was when you picked it: if you move the window afterwards, the video keeps showing that area.
- Uses Windows' own encoder (the graphics card's when available), so nothing extra is installed. The CPU cost grows with the
  area: a small window is light, a whole high-resolution monitor at 30 frames per second takes most of one core. Pick 15 or 24
  frames per second in Settings to lower it.
- Protected video (some streaming services) records as black. Recording sound captures everything you hear, notification sounds too.
- SnapTool won't install an update while a recording runs.

After a capture the image is **copied to the clipboard** (as bitmap and PNG) and **saved** to
`Pictures\SnapTool\Snap_<date>_<time>.png`. A notification appears, and clicking it opens the editor.
You can also use the tray menu: *Open last capture in editor*, *Recent captures*, or *Open image in editor…*.

**Burst copy.** Captures taken within 5 seconds of each other (a setting; the window restarts after each capture)
are copied to the clipboard together, so one Ctrl+V pastes all of them, oldest first, up to 10. The clipboard holds
the whole burst in several formats and each app takes what it prefers: Word (and Office apps that paste like it) get every picture
in the document; chat apps and browsers (Teams, Claude, ChatGPT) get them as attached files; single-image apps like
Paint get the newest one. Copying something else in between, or waiting longer than the window, starts a new burst.

## Editor

Tools (shortcut): Select (V), Arrow (A), Line (L), Shape (R: rectangle, rounded or ellipse, optional fill),
Highlight (H: rectangle, rounded or ellipse), Text (T), Callout (C), Blur (B, pixelate), Crop (K).

- Every object stays editable. Click it to select, drag to move, use the handles to resize, **Delete** removes it, and arrow keys nudge it.
- The style bar applies to the selected object, or to the next one you draw: color, fill (click the *Fill* well, then a swatch,
  where the crossed swatch means none), width, line **start/end caps** (none, arrow, dot, square), dashed, shape, text size, bold, and blur strength.
- **Shift** snaps lines to 45° and makes shapes square. Double-click text or a callout to edit it, and Ctrl+Enter or Esc finishes.
- **Crop**: drag the area to keep, adjust the handles (arrows nudge), then press Enter or double-click.
- **Resize** (Ctrl+R): pixels or a percentage. Markup scales with the image.
- **Copy** Ctrl+C · **Save** Ctrl+S (overwrites the capture file) · **Save as** F12 · **Print** Ctrl+P · **Undo/Redo** Ctrl+Z / Ctrl+Y
- Zoom with Ctrl+wheel, Ctrl+0 (fit) and Ctrl+1 (100%).
- **Recent captures timeline** along the bottom shows thumbnails of the newest captures in the save folder and updates live.
  Click one to open it in this window, Ctrl+click opens a new window, **PageUp/PageDown** steps to the newer/older capture,
  drag a thumbnail into Teams, Outlook or Explorer to attach the file, and right-click for *Copy image*, *Show in folder* or *Delete (to Recycle Bin)*.
  The *Recent captures* button in the status bar hides or shows it.

## Customizing

Tray menu → **Settings…** (or the gear button in the editor) opens the settings window:

- **Hotkeys**: click a box and press the combination you want. It's checked for conflicts with other apps as you type, and your hotkeys are paused while the window is open. Backspace or *Clear* turns a hotkey off.
- **After a capture**: copy, auto-save, open the editor, notification.
- **Screen recording**: PC sound, microphone (and which one), frame rate, mouse pointer, recordings folder.
- **Saving**: folder (Browse…), file name pattern with a live preview, PNG/JPG, JPG quality.
- **Editor**: starting tool, what Ctrl+S does, unsaved-changes prompt, remembered tool styles, recent captures timeline.
- **Capture screen**: magnifier, how much to dim, selection color. **Scrolling capture**: scroll to top first, maximum height, wait after each scroll.
- **General**: start SnapTool when you sign in to Windows; what clicking and double-clicking the tray icon do (capture, scrolling
  capture, open the editor, or nothing). With a double-click action set, a single click waits for the Windows double-click time
  (about half a second) to tell the two apart; set double-click to *Nothing* for instant single clicks.

Everything is stored in `%APPDATA%\SnapTool\settings.json`. The palette, tool shortcut keys and per-tool styles are only in that file
(tray menu → *Edit settings.json (advanced)…*), and hand edits apply as soon as you save the file. All the keys:

| Setting | Default | Meaning |
|---|---|---|
| `CaptureHotkey` / `ScrollCaptureHotkey` / `RecordHotkey` | `Ctrl+Shift+S` / `Ctrl+Shift+Alt+S` / `Ctrl+Shift+R` | Any `Ctrl/Shift/Alt/Win + key`, or `PrintScreen`. Empty disables it |
| `RecordFolder` | `%USERPROFILE%\Videos\SnapTool` | Where recordings (MP4) are saved |
| `RecordSystemAudio`, `RecordMicrophone` | true, false | Record the PC's sound / a microphone (both are mixed) |
| `RecordMicrophoneId` | empty | Windows id of the microphone; empty = the default one (pick it in Settings) |
| `RecordFps`, `RecordShowCursor` | 30, true | Frames per second (5–60), pointer in the video |
| `CopyToClipboard`, `AutoSave`, `OpenEditorAfterCapture`, `ShowNotification` | true, true, false, true | What happens after a capture |
| `BurstSeconds`, `BurstMax` | 5, 10 | Captures within this many seconds are copied together (0 = off); most kept together |
| `SaveFolder` | `%USERPROFILE%\Pictures\SnapTool` | Environment variables allowed |
| `FileNameTemplate` | `Snap_{yyyy-MM-dd_HH-mm-ss}` | `{…}` = date format, `{n:000}` = running number |
| `ImageFormat`, `JpegQuality` | `png`, 92 | `png` or `jpg` |
| `EditorSaveOverwrites` | true | false = Ctrl+S writes `name_edited.png` |
| `ConfirmCloseUnsaved`, `RememberLastToolStyle`, `DefaultTool` | true, true, `Arrow` | Editor behavior |
| `ShowRecentStrip`, `RecentStripCount` | true, 40 | Recent captures timeline in the editor |
| `ShowMagnifier`, `OverlayAccentColor`, `OverlayDimPercent` | true, blue, 45 | Capture overlay look |
| `ScrollMode` | `Manual` | `Manual` (you scroll, Enter/End finishes) or `Auto` |
| `ScrollToTopFirst`, `ScrollMaxFrames`, `ScrollSettleMs` | true, 80, 180 | Automatic scrolling mode only |
| `ScrollMaxHeight` | 20000 | Height limit for scrolling captures |
| `TrayClickAction`, `TrayDoubleClickAction` | `Capture`, `OpenEditor` | Tray icon click / double-click: `Capture`, `ScrollCapture`, `OpenEditor` or `None` |
| `Palette` | 12 colors | Swatches in the editor |
| `ToolShortcuts` | V A L R H T C B K | Single keys for the editor tools |
| `ToolDefaults` | | Color, fill, width, caps, shape, font and blur defaults per tool (updated when you change styles if `RememberLastToolStyle`) |

To use **Print Screen** as the hotkey, turn off *Settings → Accessibility → Keyboard → Use the Print screen key to open screen capture*,
and quit any other screenshot tool using that key (or change its hotkey) so the two don't fight over it.

## Code map

| File | Role |
|---|---|
| `App.xaml.cs` | Startup, single instance, hotkeys, tray wiring |
| `HotkeyService.cs` | `RegisterHotKey` on a message-only window |
| `TrayService.cs` | Notification icon, menu, toasts, start with Windows |
| `CaptureController.cs` | Hotkey → overlay → image → clipboard / file / editor |
| `OverlayForm.cs` | Frozen-screen selection overlay (region / window / monitor, magnifier) |
| `ManualScrollCapture.cs` | Manual scrolling: session, row matching against the captured image, frame and panel |
| `ScrollCapture.cs` | Automatic scrolling mode and shared frame/row-hash helpers |
| `Log.cs` | `%APPDATA%\SnapTool\snaptool.log` (hotkey registration, capture errors) |
| `ScreenGrabber.cs` | Screen copy, window list (DWM frame bounds), bitmap conversion |
| `OutputService.cs` | File naming, PNG/JPG/BMP saving, clipboard |
| `BurstClipboard.cs` | Quick successive captures copied together (HTML + file list + newest bitmap) |
| `Editor/EditorWindow.*` | Toolbar, style bar, save/copy/print/resize |
| `Editor/RecentStrip.cs` | Recent captures timeline (folder watcher, thumbnails, drag-out) |
| `Editor/EditorCanvas.cs` | Drawing surface: tools, selection, handles, text editing, crop, undo |
| `Editor/Annotations.cs` | Arrow/line, box (rect, highlight, blur), text and callout objects |
| `Recording/ScreenRecorder.cs` | Screen recording: video thread, shared clock, pause, finishing the MP4 |
| `Recording/Mp4Writer.cs` | MP4 writing through Windows Media Foundation (H.264 + AAC) |
| `Recording/AudioMixer.cs` | WASAPI capture of the PC's sound and a microphone, mixed on the recording clock |
| `Recording/RecordController.cs`, `RecordPanelForm.cs` | Hotkey flow, the red frame and the Pause / Sound / Mic / Stop bar |
| `Settings.cs` | `settings.json` model, defaults, live reload |
| `SettingsWindow.*`, `HotkeyBox.cs` | Settings window and the press-to-record hotkey box |

## License

[MIT](LICENSE). SnapTool is an independent project and is not affiliated with or endorsed by any other screenshot software vendor.
