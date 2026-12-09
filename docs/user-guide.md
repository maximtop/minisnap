# minisnap user guide

## Capture and record

| Action | Default shortcut |
| --- | --- |
| Capture an area | `⌥⌘5` |
| Capture the full screen | `⌥⌘6` |
| Record an area | `⌥⌘7` |
| Record the main display | `⌥⌘8` |

The menu bar icon offers all four actions and **Open from clipboard**. The
Dock icon appears while a window is open. You can keep several captures open
and switch between them with the Dock or `⌘Tab`.

**Open Last Image** reopens the most recently closed editor's image with
editable annotations and a fresh undo history. minisnap keeps that image in
memory until you reopen it, close another editor, or quit, and disables the
item when there is no image to reopen.

On first launch, click **Grant Access** in **Allow Screen Recording**. Choose
**Open System Settings** and enable minisnap. Click **Relaunch minisnap**,
then **Done**. If you close the system prompt, you can open System Settings
from the permission window. If the relaunch fails, check
`~/Library/Logs/minisnap/update-helper.log`.

The first notification asks whether minisnap may notify you. After you allow
it, notifications carry minisnap's icon, including while a minisnap window is
frontmost. If you deny it, no notifications appear; enable them later in System
Settings under **Notifications**.

## Edit a screenshot

An area capture opens when you release the mouse. Press `Esc` to cancel
before you release it. An image from a capture or the clipboard is scaled down
if either side exceeds 16384 pixels. A notification tells you when this happens.

| Tool | Key | Gesture |
| --- | --- | --- |
| Select | `V` | Click a layer or mark to select it. Drag a layer to move it, or a corner handle to resize it proportionally. |
| Arrow | `A` | Drag from the tail to the tip. |
| Rectangle | `R` | Drag between opposite corners. Hold `⌥` at the start to dim the area outside. |
| Ellipse | `O` | Drag its bounding box. Hold `Shift` for a circle. |
| Highlight | `H` | Drag across the area to mark. |
| Text | `T` | Click where the label belongs and type. |
| Text with arrow | `X` | Drag from the label to the tip, then type. |
| Blur | `B` | Drag over the region to blur. |
| Crop | `C` | Drag over the area to keep. |
| Resize | `S` | Enter a size in pixels or choose 50% or 75%. |

**Shapes and ink.** Hold `Shift` for a square rectangle or blur. Hold `⌘` at
the start of a rectangle or ellipse to fill it. For a callout, hold `⌘` at
the start to drag from the arrowhead, or hold `Shift` to snap to 45° steps.
You can change `Shift` while you drag. Press `Esc` to cancel a gesture.

The toolbar shows the color and the size control for the current tool or
selection. **Stroke** sets the width of arrows and outlines. **Width** sets
the highlighter width. **Font** sets the label or callout size. A size change
sets the default for that tool. All drawing tools that use color share one
color choice. New editors use the latest choices, including after a restart.
Each open editor keeps its own choices. New editors start with Arrow.

**Blur and spotlight.** Blur takes effect when you release the drag. Adjust
**Strength** and check the result before sharing. Large, high-contrast text
can remain readable. A spotlight dims the area outside its rectangle and has
no style controls. Both effects apply to the screenshot under the annotations.

**Paste and arrange screenshots.** Press `⌘V` in the editor to add a clipboard
image as a new layer, centred in the view. With Select (`V`), drag a layer to
move it or a corner handle to resize it proportionally. The canvas refits to
the visible layers as they move, and a layer stops at 16 pixels on its shorter
side. A clipboard without an image changes nothing and shows no notice.

**Layers.** The `Layers` panel opens beside the canvas when a second layer
arrives and stays hidden while the document has one layer. Click a row to
select that layer and switch to Select (`V`). The eye button hides or shows a
layer, `×` deletes it, and dragging a row moves it in the stack. Right-click
a row for Bring to Front, Bring Forward, Send Backward, and Send to Back.
The last visible layer cannot be hidden or deleted. Press `L` or click
**Layers** in the toolbar to collapse or reopen the panel.

**Move or edit a mark.** Click an arrow, label, callout, shape, blur, or
spotlight to select it. Drag its body to move it. Drag an arrow end, a callout
head, or a corner handle to change its shape. The round handle above a label
rotates it. Hold `Shift` to snap the rotation to 15° steps. Highlight strokes
stay part of the image.

Double-click a label or callout to edit its text. Press `Enter` or click
outside to keep the change. Clearing the text removes the label. Pasted lines
join with spaces when you finish editing. Press `Esc` to cancel.

`Backspace` or `Delete` removes the selected mark or layer unless you are
editing text. `Esc` clears the selection. Use Undo and Redo for annotations,
crops, resizes, and layer edits. One drag is one undo step. `⌘Z` undoes the last
edit.

**Crop, resize, and zoom.** Drag a corner of the crop area to resize it or
drag inside to move it. Press `Enter` or click **Crop** to apply. Resize keeps
the aspect ratio locked. Click outside the resize panel to return to the
previous tool. Drawing a vector annotation beyond the image grows the canvas.
New pixels are transparent in PNG and white in JPEG. Blur and spotlight stay
within the image.

Crop keeps the visible layers inside the crop rectangle, flattens them into one
layer, and drops hidden layers; `⌘Z` restores every layer. Resize scales all
layers, visible and hidden, with the annotations and the canvas.

Pinch or use `⌘`-scroll to zoom. Scroll or hold Space and drag to pan.
The bottom bar shows the image dimensions and zoom controls. Use `⌘+`, `⌘-`,
or `⌘0`, or click the percentage to return to 100%. Manual zoom runs from 10%
to 800%. **Fit** can go below 10% to show a large image.

A new editor uses the size and location of the last one. It stays inside its
screen or moves to the main screen if the previous screen is gone. Editors
cascade by 24 points when their positions overlap. Large images open fitted
and small images open at 100%.

**Copy or save.** Press `⌘C` to copy a PNG or `⌘S` to save a PNG or JPEG.
If you select text in the status message, `⌘C` copies that text. Press `⌘W`
to close the editor. An accepted save finishes after the window closes. A
notification reports any failure.

Turn on **After capture** on the General tab of **Preferences...** and click
**Save** to copy each new screenshot to the clipboard as captured, without
annotations, when its editor opens. `⌘C` still copies what you annotated.

## Record and trim a clip

Recordings include the cursor and have no audio. For an area recording, drag
to select the area. Drag a corner to resize it or drag inside to move it.
The coordinates beside the pointer change to dimensions while you select.
Click **Start Recording** or press `Enter`. Use **Cancel** or `Esc` to cancel.

The floating panel shows the elapsed time. Drag its background to move it.
Both the selection overlay and the panel stay out of the recording. During
recording, the menu bar icon changes to a stop symbol. Click **Stop** in the
panel, choose **Stop Recording** in the menu, or press either recording
shortcut. **Discard** deletes the recording without opening the result window.

The result window shows the first frame, followed by the thumbnail strip.
Drag the handles to trim. Click the timeline to seek, or press Space to play
or pause. Choose MP4 or MOV. **Original** keeps the original encoding.
**Full**, **1080p**, and **720p** re-encode the clip. minisnap remembers the
last export format and quality.

Click **Save...** or **Upload to SFTP**. After saving, use **Show in Finder**
to locate the file. Only the link to an uploaded clip goes to the clipboard.
Closing an unsaved, unshared clip asks for confirmation. During an upload the
window stays open and **Discard** is unavailable.

## Preferences

Open **Preferences...** from the menu bar, or choose **Minisnap → Settings…**
(`⌘,`) while a window is open. Click **Save** to apply changes. The footer
shows unsaved changes. **Close** or `⌘W` discards them.

### Shortcuts, filenames, and appearance

In **General**, click a shortcut and press the new combination. Include
`⌘`, `⌃`, or `⌥`. Each of the four shortcuts must differ. Press `Esc` to
cancel, or use the reset button to restore the default. macOS reserves
`⌘Q`, `⌘H`, and `⌥⌘H`. While the recorder is listening, `⌘W` sets a shortcut.
A keypad digit binds the digit in the top row. You can still capture a
screenshot during a recording.

In `config.toml`, use symbols such as `⌥⌘5` or names such as `Cmd+Alt+5`.
If a shortcut cannot be read, its menu item shows no shortcut.

**Filename** sets the names of saved and uploaded files. The default,
`minisnap-%Y%m%d-%H%M%S-%R`, includes the date, time, and five random hex
digits. Click a token to insert it at the cursor. The preview shows the
result. Type `%y` for a two-digit year.

**Theme** follows macOS by default. Choose **Light** or **Dark** to use a
fixed appearance.

**After capture** on the General tab copies each new screenshot to the
clipboard as captured, without annotations, when its editor opens. `⌘C`
copies what you annotated.

### SFTP

In **SFTP**, enter the host, user, remote directory, and public base URL.
The URL must serve files from that directory. Authenticate with an SSH agent,
a private key file, or a password. Click **Test Connection** to check the host
key, login, and SFTP access. This test writes no files. Click **Save**.

minisnap checks host keys against `~/.ssh/known_hosts`. It asks before trusting
an unknown key and warns if a saved key changes. If the remote filename already
exists, minisnap adds five random hex digits to preserve the existing file.

Click **Upload to SFTP** to upload and copy the file link. A notification
confirms success. The screenshot editor shows progress and displays the copied
link for four seconds. On failure, choose **Retry** or dismiss the error.
A screenshot upload continues if you close the editor. Errors or warnings
then appear as notifications.

For recordings, minisnap exports the trimmed clip first and shows upload
progress in bytes. **Retry** uses the exported file again.

Google Drive upload for screenshots is in development. To try it from a
source checkout, run `cargo run -p minisnap-app --features gdrive`. Release
builds use SFTP. Recordings always use SFTP.

## Updates and local files

**Stable** follows ordinary releases. **Nightly** also accepts prereleases.
The initial channel matches the installed build. Signed, notarized nightly
zips appear on [GitHub Releases](https://github.com/maximtop/minisnap/releases).
The nightly job runs at 03:00 UTC when master has changed or its release zip
is missing. Maintainers can also start a build from Actions. Tags use
`v<base>-nightly.<YYYYMMDD>.<n>` with the app version, UTC date, and daily
build number. The newest seven nightly releases and their tags are kept.

minisnap checks for updates 30 seconds after launch and every six hours.
Choose **Check for Updates** in the menu bar to check immediately. minisnap
verifies the SHA-256 digest, team signature, and notarization.

When nothing would be lost, the update installs right away. Otherwise an alert
shows when open images, result windows, or unsaved Preferences changes would
close, or when work is running, and offers **Install Now** and **Later**.
**Install Now** closes the windows without asking and installs once running
work finishes. While a capture, clipboard read, or recording is in flight, the
alert asks to finish it and offers only **Later**; the update then installs by
itself once minisnap is idle. While an update waits, the menu bar item reads
**Install Update...** and opens the same alert.

Preferences, General tab, shows the update state in the **Software update**
row. **Check for Updates** checks there and reports only in that row;
**Install and Relaunch** installs as the alert does.

Updates require a writable app bundle, such as a copy in `/Applications`.
They are unavailable under `cargo run`. To test another releases endpoint,
set `update_feed_url` in `config.toml`.

- Settings live in `~/Library/Application Support/minisnap/config.toml`.
  Preferences asks before replacing an unreadable file. If you repair it on
  disk, you can reload it instead.
- Passwords and key passphrases live in the macOS Keychain.
- The app log is `~/Library/Logs/minisnap/minisnap.log`. For failed updates
  or relaunches, check `update-helper.log` in the same folder.
- Recordings and temporary exports stay in the system temporary folder until
  the result window closes or the app quits.
