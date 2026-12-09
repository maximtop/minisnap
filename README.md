# minisnap

minisnap is a macOS menu bar app for screenshots and silent screen recordings.
Mark up a screenshot, trim a recording, or share either through your own SFTP
server. You can copy screenshots and save files without setting up a server.

![Screenshot editor with a callout pointing to a trail lookout][editor]

## Install

Download the app zip for Apple silicon from [GitHub Releases][releases].
Extract it and move `minisnap.app` to `/Applications`.

Open minisnap. If it asks for Screen Recording access, click **Grant Access**,
enable minisnap in System Settings, and click **Relaunch minisnap**.

The first notification asks whether minisnap may notify you. After you allow
it, notifications carry minisnap's icon.

## Mark up a screenshot

1. Press `⌥⌘5` and drag to capture an area.
2. Press `A` in the editor. Drag from the tail of the arrow to its tip.
3. Press `⌘C` and paste the annotated screenshot where you need it.

Press `⌘V` in the editor to paste another screenshot as a layer. Move and
resize pasted images with the `V` tool, and hide, reorder, or delete them in the
`Layers` panel (`L`).

minisnap remembers your annotation tool sizes and color between editor
windows and after you quit.

Turn on **After capture** on the General tab of **Preferences...** and click
**Save** to copy each new screenshot to the clipboard as captured, before you
add markup. `⌘C` still copies the annotated image.

**Open Last Image** in the menu bar reopens the most recently closed editor's
image with editable annotations. minisnap keeps that image in memory until
you reopen it, close another editor, or quit, and disables the item when there
is no image to reopen.

## Trim a screen recording

1. Press `⌥⌘7`, drag over the area to record, and click **Start Recording**.
2. Click **Stop** in the floating panel. The recording opens in a new window.
3. Drag the timeline handles to keep the part you want. Press Space to preview.
4. Choose **MP4** or **MOV** and click **Save...**.

![Moving both timeline handles to trim a recording of a trail map][trim]

## Share a link

Open **Preferences...** from the menu bar and enter your server details in
**SFTP**. Click **Upload to SFTP** in either editor to copy a link to the file.

See the [user guide](docs/user-guide.md) for shortcuts, annotation tools,
SFTP settings, and updates.

## License

minisnap uses the [MIT License](LICENSE). The [embedded fonts][fonts] have
their own licenses.

[editor]: assets/editor-preview.png
[trim]: assets/recording-trim.gif
[releases]: https://github.com/maximtop/minisnap/releases
[fonts]: assets/FONT-LICENSES.txt
