# AGENTS.md

## Table of Contents

- [Project Overview](#project-overview)
- [Technical Context](#technical-context)
- [Project Structure](#project-structure)
- [Build And Test Commands](#build-and-test-commands)
- [Contribution Instructions](#contribution-instructions)
- [Code Guidelines](#code-guidelines)
    - [System Design](#system-design)
    - [Architecture](#architecture)
    - [Code Quality](#code-quality)
    - [Testing](#testing)
    - [Dependency Management](#dependency-management)
    - [Configuration & Documentation](#configuration--documentation)
    - [Other](#other)

## Project Overview

minisnap is a personal macOS menu bar app written in Rust. It captures a
screen area or the full screen, or opens an image from the clipboard, in an
editor window where the user zooms, crops, resizes, and annotates the image.
The editor holds the screenshot as a stack of equal image layers: `⌘V` pastes
another clipboard image as a layer, `Select` (`V`) moves and proportionally
resizes a layer, and the collapsible `Layers` (`L`) panel hides, reorders, and
deletes layers.
It also records a screen area or the main display, silently and with the
cursor, and opens the movie in a result window where the user plays it, trims
it, and exports MP4 or MOV at a chosen quality. A screenshot result is
copied, saved, or uploaded to one SFTP server, and the link to the uploaded
file lands in the clipboard; a recording export is saved or uploaded to it.
Google Drive upload sits
behind the `gdrive` Cargo feature, which is off in release builds; video goes
to SFTP only.

## Technical Context

- **Language/Version**: Rust, edition 2024, stable toolchain. The repository
  has no `rust-toolchain` file; CI installs `stable`. The code uses let
  chains, which need Rust 1.88, and `russh` declares `rust-version` 1.89,
  so the build needs Rust 1.89 or newer.
- **Primary Dependencies**:
    - App shell: `winit` 0.30, `tray-icon`, `global-hotkey`, `objc2-app-kit`,
      `rfd` (native dialogs).
    - UI: `egui` 0.31 rendered through `egui-winit` and `egui-wgpu` on
      `wgpu` 24.
    - Imaging: `image`, `tiny-skia`, `ab_glyph`, `ttf-noto-sans`.
    - Video: `objc2`, `objc2-foundation`, `objc2-av-foundation`,
      `objc2-core-media`, `objc2-core-video`, `objc2-core-graphics`,
      `objc2-core-foundation`, `block2`,
      and `dispatch2` (AVPlayer playback and AVAssetImageGenerator thumbnails);
      exports shell out to `/usr/bin/avconvert`.
    - Notifications: `objc2-user-notifications` (from an app bundle;
      `osascript` otherwise).
    - Upload: `russh` and `russh-sftp` (SFTP), `reqwest` with rustls (updates
      and Google Drive), `tokio`. `russh` runs with its default features off
      and `ring` as its crypto backend, the same one rustls uses. The
      `gdrive` feature makes `oauth2`, `webbrowser`, `url`, and `serde_json`
      optional direct dependencies of `minisnap-core`; only `oauth2` leaves
      the default build, because `url` and `serde_json` still arrive through
      `reqwest`, and `webbrowser` through `egui-winit`.
    - System: `arboard` (clipboard), `keyring` (Keychain), `serde` and
      `toml_edit` (configuration), `tracing`, `thiserror`.
- **Storage**: No database. Settings live in
  `~/Library/Application Support/minisnap/config.toml`; secrets live in the
  macOS Keychain under the service `com.maximtop.minisnap`. The log is
  `~/Library/Logs/minisnap/minisnap.log`.
- **Testing**: The built-in `cargo test` harness; `#[tokio::test]` for async
  tests. The `minisnap-core` feature `test-util` exposes test helpers.
- **Target Platform**: macOS only. The app shells out to
  `/usr/sbin/screencapture`, `/usr/bin/avconvert`, `/bin/kill`, and
  `osascript`, and links CoreGraphics through the media bindings. CI runs on
  `macos-latest`.
- **Project Type**: Desktop app — a menu bar accessory (`LSUIElement` in
  `assets/Info.plist`) that shows a Dock icon only while a window is open. A
  recording changes the menu bar icon to a stop glyph but not the Dock.
- **Performance Goals**: Near-zero CPU while idle, including a paused result
  window. An editor window opens within 300 ms after a capture completes or
  the clipboard is read; a result window shows its first frame within the
  same 300 ms, with the thumbnail strip arriving later.
- **Constraints**:
    - Pure Rust: no Node, TypeScript, or WebView runtime.
    - One SFTP destination, and one Google Drive folder behind the `gdrive`
      feature.
    - Image dimensions stay within `1..=16384` pixels
      (`MIN_IMAGE_DIM`, `MAX_IMAGE_DIM`).
    - One recording at a time, no audio, no click highlighting, and no
      duration limit. Video is exported as MP4 or MOV only and uploaded to
      SFTP only.
    - macOS ties the Screen Recording permission to the bundle's
      signature, so capture is only testable through a signed bundle. An ad
      hoc signature changes with every build and makes macOS ask for the
      permission again; `make build` and `make install` sign with the
      identity set in the Makefile, and `CODESIGN_IDENTITY=- make build`
      signs ad hoc.
- **Scale/Scope**: A single-user app split into two app crates plus the small
  `xtask` crate.

## Project Structure

```text
minisnap/
├── Cargo.toml               # Workspace manifest and shared lint levels
├── Cargo.lock               # Locked dependency versions (committed)
├── Makefile                 # make build, make install: the signed bundle
├── clippy.toml              # Clippy thresholds
├── rustfmt.toml             # Formatter configuration
├── README.md                # User-facing landing page
├── LICENSE                  # MIT license for minisnap
├── docs/user-guide.md       # Capture, editing, sharing, and preferences
├── assets/
│   ├── editor-preview.png   # README screenshot of the editor
│   ├── recording-trim.gif   # README animation of the trim handles
│   ├── FONT-LICENSES.txt    # Notices for the fonts embedded in the app
│   ├── Info.plist           # App bundle metadata (LSUIElement, bundle id)
│   ├── icon.svg             # App icon drawing, used from 64 px up
│   ├── icon-16.svg          # App icon redrawn for the 16 px size
│   ├── icon-32.svg          # App icon redrawn for the 32 px size
│   ├── minisnap.icns        # App icon, built from the three drawings (committed)
│   ├── menubar.svg          # Source drawing of the menu bar glyph
│   ├── menubar@2x.png       # 36×36 template image of the glyph (committed)
│   ├── menubar-stop.svg     # Source drawing of the stop glyph shown while recording
│   ├── menubar-stop@2x.png  # 36×36 template stop image (committed)
│   └── icons/               # UI icons: SVG sources and their PNG masks
├── scripts/
│   ├── bundle-macos.sh           # Release build + signed minisnap.app
│   ├── ci-import-certificate.sh  # Import or remove the CI signing identity
│   ├── install-macos.sh          # Install the bundle into /Applications, relaunch
│   ├── install-helper.sh         # Detached bundle swap or relaunch after the app exits
│   ├── make-icon.sh              # Rebuild minisnap.icns from the icon drawings
│   ├── notarize-macos.sh         # notarytool submit, stapler, validate
│   └── render-icons.sh           # Render the UI icon masks and both menu bar glyphs
├── .github/workflows/
│   ├── ci.yml               # fmt, clippy, tests, plist and script checks
│   └── nightly.yml          # Scheduled and manual nightly prereleases
└── crates/
    ├── minisnap-core/       # Headless logic; no winit, egui, or wgpu
    │   └── src/
    │       ├── lib.rs       # Module list
    │       ├── capture.rs   # CaptureBackend, screencapture, TempFileGuard
    │       ├── clipboard.rs # ClipboardBackend over arboard
    │       ├── command.rs   # CommandRunner and its external command output
    │       ├── config.rs    # AppConfig (config.toml), SecretStore, Keychain
    │       ├── diagnostic.rs # Bounded stderr drain of screencapture and avconvert
    │       ├── document/    # ImageDocument, annotations, layers, crop, resize, undo
    │       │   ├── mod.rs   # ImageDocument, EditCommand, DocumentError, apply dispatch
    │       │   ├── canvas.rs # Content bounds, refit, growth padding, shifts, scaling
    │       │   ├── crop.rs  # Crop plan, annotation placement, spotlight clipping
    │       │   ├── history.rs # Undo snapshots, HistoryStep, undo and redo
    │       │   └── layers.rs # LayerId, ImageLayer, layer commands
    │       ├── effects.rs   # Blur and spotlight pixel effects on the screenshot
    │       ├── filename.rs  # Screenshot or recording filename from the user's template
    │       ├── media/       # MediaPlayer, Thumbnailer, VideoExporter (avconvert)
    │       ├── notify.rs    # Notifier over UNUserNotificationCenter or osascript
    │       ├── recording.rs # RecordingBackend over screencapture -v
    │       ├── render/      # flatten_document, encode_image (PNG, JPEG)
    │       │   ├── mod.rs   # Vector ink, text, hit testing, flattening, encoding
    │       │   └── compose.rs # Layer composition and pixel effect composition
    │       ├── resample.rs  # Premultiplied Lanczos3 resampling
    │       ├── update/      # Versions, bundle identity, release feed, verified install, relaunch helper
    │       └── upload/      # Uploader trait, SFTP, known_hosts, Google Drive (gdrive feature)
    ├── xtask/               # CI entry point for nightly version allocation
    │   └── src/
    │       ├── main.rs      # `nightly-version` command and argument parsing
    │       └── main_tests.rs # Tests for the nightly-version command
    └── minisnap-app/        # The menu bar binary
        └── src/
            ├── main.rs         # Entry point, tracing setup
            ├── app_loop/       # winit event loop and application actions
            │   ├── mod.rs      # AppState, startup, capture requests, quit, and run
            │   ├── dispatch.rs # ApplicationHandler callbacks and event routing
            │   ├── recording.rs # Recording transitions, area selection, and panel actions
            │   ├── clip.rs     # Result window actions, export, Save, and retry
            │   ├── update.rs   # Update checks, install gate, and helper results
            │   ├── prefs.rs    # Preferences, configuration, and hotkey reload
            │   ├── upload.rs   # Screenshot upload and Drive connection
            │   ├── onboarding.rs # Onboarding, denied capture, and relaunch
            │   └── windows.rs  # Editor windows, Open Last Image, Dock, status, and textures
            ├── clip_state.rs   # Result window playback, trim, export and job state
            ├── clip_ui.rs      # Result window preview, timeline, settings and actions
            ├── document_texture.rs # Document pixels as egui color images
            ├── macos.rs        # Application and tray menus, hotkeys, activation
            ├── onboarding_state.rs # Onboarding launch decision and screen state machine
            ├── onboarding_ui.rs # Onboarding window content (egui)
            ├── events.rs       # AppEvent and its payload types
            ├── runtime/        # Background threads and Tokio tasks
            │   ├── mod.rs      # Event sender, async runtime, dialogs and texture worker
            │   ├── capture.rs  # Capture, clipboard access and document snapshots
            │   ├── recording.rs # Recording worker and shutdown
            │   ├── media.rs    # Media probes, thumbnails and exports
            │   ├── save.rs     # Save queue, path reservations and shutdown
            │   ├── upload.rs   # Upload workers, host keys, SFTP and Google Drive
            │   ├── update.rs   # Update workers and relaunch helper
            │   └── test_doubles.rs # Shared doubles for worker tests
            ├── window_host/    # Managed windows and their resources
            │   ├── mod.rs      # WindowHost, window content and sizes
            │   ├── surface.rs  # GPU surfaces, egui resources, drawing and window events
            │   ├── windows.rs  # Window creation, closing, frames, focus, Dock and Preferences
            │   ├── clip.rs     # Result player, video textures, thumbnails and exports
            │   ├── texture/    # Document texture cache and conversion jobs
            │   │   ├── mod.rs  # Composite texture, conversion jobs and sync
            │   │   └── layers.rs # Layer textures, panel thumbnails and conversions
            │   ├── upload.rs   # Session window upload status, retries and connection results
            │   ├── input.rs    # Keyboard commands and focus-loss recovery
            │   └── test_helpers.rs # Shared window content and headless frame fixtures
            ├── editor_window.rs # Pure placement of a new editor window over the screens
            ├── theme.rs        # Color tokens, light and dark visuals, metrics
            ├── traffic_lights.rs # Native window button geometry
            ├── icons.rs        # Embedded icon masks, their textures, tray image
            ├── widgets.rs      # Shared controls: bars, form groups and rows, buttons, recorder
            ├── editor_ui/      # Editor bars, canvas overlays, popovers and input (egui)
            │   ├── mod.rs      # EditorAction and draw_editor_ui
            │   ├── toolbar.rs  # Tools, ink, size and history groups
            │   ├── footer.rs   # Zoom controls, file actions and Upload menu
            │   ├── resize.rs   # Resize fields and popover
            │   ├── canvas.rs   # Canvas, checkerboard, document drawing, scroll and zoom
            │   ├── paint.rs    # Annotation, draft and selection painting
            │   ├── input.rs    # Canvas input, shape drafts and gesture dispatch
            │   ├── pointer.rs  # Ordered primary press and release readers
            │   ├── select.rs   # Select tool drags and cursor
            │   ├── gestures.rs # Canvas gesture helpers
            │   ├── crop.rs     # Crop overlay, controls, cursor and drag
            │   ├── text_edit.rs # Inline text layout, input, selection and IME
            │   ├── status.rs   # Status text, indicators and actions
            │   ├── overlay.rs  # Shared canvas overlay layout and frame
            │   ├── fonts.rs    # Embedded and symbol fonts
            │   ├── shortcuts.rs # Keyboard commands and tool bindings
            │   ├── layers/     # Right-side Layers panel
            │   │   ├── mod.rs  # Panel, header and applying the row actions
            │   │   ├── row.rs  # Row layout, thumbnail and buttons
            │   │   ├── reorder.rs # Drop gap, insertion line, chip and drop index
            │   │   └── menu.rs # Row context menu
            │   └── test_helpers.rs # Shared frame, gesture and painting fixtures
            ├── editor_state/   # Editor state and document edits
            │   ├── mod.rs      # EditorState, tool selection, reopen and file export
            │   ├── tools.rs    # Tools, defaults, swatches and size variants
            │   ├── draft.rs    # Canvas gestures, live drafts and shape commits
            │   ├── layer_edit.rs # Layer hit testing, proportional resize, paste and order
            │   ├── annotation_edit.rs # Selection, grips and annotation edits
            │   ├── crop.rs     # Crop geometry, hit testing and confirmation
            │   ├── viewport.rs # Transforms, zoom and pan
            │   ├── status.rs   # Upload identity, notices, expiry and retry
            │   ├── resize.rs   # Resize fields, presets and apply
            │   ├── history.rs  # Undo, redo and draft repair
            │   ├── style.rs    # Ink, size previews and style edits
            │   ├── texture.rs  # Raster keys and pending effects
            │   └── test_helpers.rs # Shared image and annotation fixtures
            ├── update_state.rs # Install decision, request ids, update notification text
            ├── prefs_ui.rs     # Preferences tabs, recorder input, host key dialog (egui)
            ├── prefs_state.rs  # Preferences draft, save status, recorder, validation
            ├── recording_panel_state.rs # Recording panel timing and elapsed-time text
            ├── recording_panel_ui.rs # Floating panel: recording dot, timer, Stop and Discard
            ├── recording_state.rs # Recording state machine and selection geometry
            ├── selection_ui.rs # Transparent area selection overlay (egui)
            ├── hotkeys.rs      # Hotkey string parsing and keycap display
            ├── widget_record.rs # Widget recording for headless UI tests; a no-op outside tests
            └── test_support.rs # Headless egui helpers for tests
```

Tests sit next to the code they cover as `<module>_tests.rs`.

## Build And Test Commands

- **Build**: `cargo build --workspace`; add `--features gdrive` to include
  Google Drive upload, which is off by default.
- **Bundle**: `make build` — release build, then
  `target/bundle/minisnap.app` signed with the identity set in the
  `Makefile`. It runs `./scripts/bundle-macos.sh`; called directly, the
  script signs ad hoc unless `CODESIGN_IDENTITY` names an identity. A real
  identity signs with hardened runtime and `--timestamp`, so `make build`
  needs network; `CODESIGN_IDENTITY=- make build` works offline. Set
  `BUNDLE_SHORT_VERSION` and `BUNDLE_VERSION` to stamp a nightly version
  into the bundle's `Info.plist` copy; `assets/Info.plist` never changes.
- **Nightly version**: `cargo run -p xtask -- nightly-version --base <X.Y.Z> --date <YYYYMMDD> --tags-file <path>` — prints
  `version=<short>`, `tag=<tag>`, and `bundle_version=<n>` for
  `$GITHUB_OUTPUT`. The tags file holds `git tag --list 'v*-nightly.*'`, one
  tag per line.
- **Nightly build (CI)**: `.github/workflows/nightly.yml` runs at 03:00 UTC
  and on manual dispatch; a scheduled run skips only when HEAD already has
  a nightly tag whose release contains the `minisnap-<version>.zip` asset,
  otherwise it builds. It reuses `ci.yml`, imports the signing identity into
  a temporary keychain, notarizes, publishes `v<base>-nightly.<date>.<n>` as
  a prerelease, and keeps the newest 7 nightlies. Required secrets:
  `MACOS_CERTIFICATE_P12` (base64 `.p12`), `MACOS_CERTIFICATE_PASSWORD`,
  `APPLE_ID`, `APPLE_APP_PASSWORD`, `APPLE_TEAM_ID`. The identity
  `Developer ID Application: Maxim Topciu (WF967PV46P)` is not a secret and
  comes from the `Makefile` default. Secrets reach only the steps that need
  them, through step-level `env:`, and are never passed as workflow step
  arguments or printed (the scripts hand them to `security`/`notarytool`).
- **Install**: `make install` — `make build`, then quits every running
  minisnap, replaces `/Applications/minisnap.app` with the new bundle, and
  launches it.
- **Test**: `cargo test --workspace`; with Drive,
  `cargo test --workspace --all-features`
- **Test one module**: `cargo test -p minisnap-core document::`
- **Lint**: `cargo clippy --workspace --all-targets -- -D warnings`; with
  Drive, `cargo clippy --workspace --all-targets --all-features -- -D warnings`
- **Lint without `test-util`**: `cargo clippy --workspace -- -D warnings`;
  with Drive,
  `cargo clippy --workspace --features minisnap-app/gdrive -- -D warnings`.
  `--all-features` turns on `test-util`, and so does `--all-targets`, through
  the dev-dependency of `minisnap-app`; only these two commands check the
  feature sets a release build uses (the default one and `gdrive`).
- **Lint autofix**:
  `cargo clippy --workspace --all-targets --fix --allow-dirty --allow-staged`;
  with Drive,
  `cargo clippy --workspace --all-targets --all-features --fix --allow-dirty --allow-staged`
- **Format check**: `cargo fmt --all -- --check`
- **Format**: `cargo fmt --all`
- **Run (development)**: `cargo run -p minisnap-app`; with Drive,
  `cargo run -p minisnap-app --features gdrive`
- **Run (bundle)**: `make install`, which launches
  `/Applications/minisnap.app`
- **Verbose log**: prefix the run command with
  `MINISNAP_LOG=minisnap_app=debug,minisnap_core=debug`
- **Bundle metadata check**: `plutil -lint assets/Info.plist`
- **Rebuild the app icon**: `./scripts/make-icon.sh` — builds
  `assets/minisnap.icns` with `sips` and `iconutil`. The 16 px entry comes
  from `assets/icon-16.svg`, the 32 px entries from `assets/icon-32.svg`,
  and every larger one from `assets/icon.svg`.
- **Rebuild the UI icon masks and the menu bar glyphs**:
  `./scripts/render-icons.sh` — renders every `assets/icons/*.svg` into a
  40×40 PNG next to it, `assets/menubar.svg` into the 36×36
  `assets/menubar@2x.png`, and `assets/menubar-stop.svg` into the 36×36
  `assets/menubar-stop@2x.png`. Needs `rsvg-convert` (`brew install librsvg`).

## Contribution Instructions

- You MUST verify your work with the formatter, the linter, and the compiler.

  Use the following commands:
    - `cargo fmt --all -- --check` to check formatting
    - `cargo fmt --all` to fix formatting
    - `cargo clippy --workspace --all-targets -- -D warnings` to run the
      linter and the type checker; warnings fail the check
    - `cargo clippy --workspace --all-targets --all-features -- -D warnings`
      to check with `gdrive` and `test-util` enabled
    - `cargo clippy --workspace -- -D warnings` to check the default release
      configuration
    - `cargo clippy --workspace --features minisnap-app/gdrive -- -D warnings`
      to check the release configuration with Drive
    - the **Lint autofix** commands from Build And Test Commands, default and
      with Drive, to apply the linter's automatic fixes

- You MUST update the unit tests for changed code.

- You MUST run `cargo test --workspace` and
  `cargo test --workspace --all-features` and make every test pass.

- When you change `assets/Info.plist` or any script under `scripts/`, you
  MUST run `plutil -lint assets/Info.plist` and `bash -n` on the changed
  script.

- To build the bundle for a manual check, you MUST use `make build` or
  `make install`, never `./scripts/bundle-macos.sh` on its own: an ad hoc
  signed bundle loses the Screen Recording permission on every rebuild.
  Install with `make install` only when the user asks to try a build; it
  quits the running app and replaces the copy in `/Applications`.

- When you add or change an SVG in `assets/icons/`, or change
  `assets/menubar.svg` or `assets/menubar-stop.svg`, you MUST run
  `./scripts/render-icons.sh` and commit the PNG together with the SVG. The
  app embeds the PNG, not the SVG.

- When you change `assets/icon.svg`, `assets/icon-16.svg`, or
  `assets/icon-32.svg`, you MUST run `./scripts/make-icon.sh` and commit the
  rebuilt `assets/minisnap.icns` with it.

- When a change affects screen capture, permissions, the application menu,
  the tray menu, the Dock icon, or global hotkeys, you MUST say in your report
  that it needs a manual check through the bundled app (`make install`). Unit
  tests do not cover these paths.

- You MUST update `README.md` when a change affects what it describes:
  features, shortcuts, menu or button labels, settings, or file locations.

- When you change the project structure, you MUST update the Project
  Structure section of `AGENTS.md` so it stays valid.

- If the prompt essentially asks you to refactor or improve existing code,
  check whether the request can be phrased as a code guideline. If it can,
  add it to the relevant Code Guidelines section of `AGENTS.md`.

- After completing a task, you MUST verify that the code you wrote follows
  the Code Guidelines in `AGENTS.md`.

## Code Guidelines

### System Design

minisnap is a long-lived menu bar process. Design for that:

- Keep the main thread for `winit`, `egui`, and AppKit only. Run blocking
  work (`screencapture`, `screencapture -v`, `avconvert`, AVFoundation
  probing and thumbnails, clipboard access, image encoding, file copies) on
  a `std::thread`, and network work on `AsyncRuntime` (Tokio). See the
  `spawn_*` functions in `runtime/`.
- Return background results to the event loop as an `AppEvent` through
  `EventSender`. Never mutate window state from a background thread. A
  worker that supervises a live process posts exactly one terminal result
  and then acknowledges it on its own channel, so Quit can reap it without
  waiting for the event loop.
- Inside a `.app` notifications go through `UNUserNotificationCenter`; outside
  one, where the center would throw, through `osascript`. The delegate that
  keeps them visible while minisnap is frontmost is installed once at startup
  and owned by `AppState`, because the center holds it weakly.
- Save encodes and writes screenshots on one ordered worker after the panel
  returns, and copies a finished recording export on that same worker;
  accepted saves are counted and Quit waits up to `SAVE_ON_EXIT_TIMEOUT` for
  them. The document texture converts in-frame only up to `SYNC_TEXTURE_PIXELS`
  and only when the whole image fits the device texture limit; a downscaled
  preview always goes to a worker. A source with an effect or the frozen-ink
  layer always goes to a worker too. Stale texture results are dropped by
  window, job id, and the full texture key, which is the revision plus the
  effect ordinal a live drag omits; a finished stale result restarts the
  current one.
- Keep the event loop on `ControlFlow::Wait` or `WaitUntil`. Never use
  `ControlFlow::Poll`, and request a redraw only for input, when egui asks for a
  repaint (`should_request_redraw`, `schedule_from_repaint_delay`), when a
  player wakes it, or once when a background result changes what a window
  shows. A playing result window schedules its next video frame with
  `video_deadline`; a paused one has no deadline.
- `ImageDocument` is an ordered stack of `ImageLayer` items plus `canvas_size`,
  not a single base image. Layers share pixels through `Arc<RgbaImage>`, so
  moving, resizing, hiding, or reordering a layer never resamples them; only
  its `rect`, visibility, or order change. The `Layers` panel reorders by
  dragging a row or by a context-menu command; each applies one
  `EditCommand::ReorderLayer` and selects the moved layer, and the transient
  drag stays inside `editor_ui/layers/reorder.rs`. Every layer edit that
  changes the content bounds refits the canvas and reports a signed `offset`
  that `EditorState` applies to `pan`. Annotation edits only grow: `AddAnnotation`
  enlarges the canvas when the ink reaches past an edge and shifts the content
  when the growth is on the left or top, while `UpdateAnnotation` and
  `RemoveAnnotation` leave the canvas unchanged. Rendering is three
  tiers in strict order: visible layers bottom to top, `Blur` and `Spotlight`,
  then `frozen_ink` and vector ink. `render::compose_layers` copies a single
  1:1 layer directly and resamples any scaled layer with `Lanczos3`.
- `⌘V` in a focused editor outside a text field reads the clipboard on a
  worker through `spawn_clipboard_paste`. `ClipboardPasteFinished` adds a valid
  image as a top layer centred in the viewport, selects it, switches to
  `Select` (`V`), and opens the `Layers` panel at two layers. An empty,
  text-only, or unreadable clipboard leaves the document and both status slots
  untouched. `WindowHost` caches, per `LayerId`, a device-capped source texture
  and, for a scaled layer, a preview resampled with the export `Lanczos3` path
  to the integer pixel coverage the layer composites at, plus a small thumbnail
  for the `Layers` panel. The canvas paints the preview only once it matches
  the committed coverage and no live transform runs; otherwise it paints the
  source, over the fractional rectangle during a transform. It keeps textures
  reachable from undo and redo, and builds a single composite texture on the
  texture worker only when the document has pixel effects or frozen ink. A live
  layer drag paints the cached layer textures and the effect outlines until the
  release. See `editor_state/layer_edit.rs` and `editor_ui/layers/`.
- Each editor window owns its `EditorState` and `ImageDocument`, and each
  result window its `ClipState`, `MediaPlayer`, source `TempFileGuard`, cached
  export guard, and video texture, keyed by `WindowId` in `WindowHost`. A
  background result that belongs to a window carries its `window_id`; one
  window's result must never touch another. An upload result also carries its
  `UploadId`, and only the window whose pending upload has that id applies it
  (`EditorState::finish_upload`, `ClipState::finish_upload`); an export result
  carries its `ClipJobId`; a result for no window is logged and, when it is a
  problem, notified.
- When an editor closes, commit any pending inline text through
  `EditorState`, then move its `ImageDocument` into the single in-memory
  `LastImage` in `AppState`. Drop undo and redo history and keep pixels,
  frozen ink, and annotations. **Open Last Image** consumes the document
  only when the shared editor open path succeeds. Derive the tray item's
  enabled state from slot availability. Only editor closes replace the slot.
- Create and own each window's `CAMetalLayer` in `macos.rs`. Pass it to wgpu
  with `create_surface_unsafe`. Never use `create_surface(window)` because
  wgpu-hal through version 28 never deallocates the layer it creates.
- The app is an accessory and keeps running when every window is closed.
  `Quit`, the onboarding's **Relaunch minisnap**, and an update after the
  install helper starts end the process normally.
- The Dock icon is visible only while at least one window is open. Change
  the activation policy only through `AppState::sync_dock_icon`
  (`DockIconTracker` in `window_host/windows.rs`, `set_dock_icon_visible` in
  `macos.rs`), and call it before `activate_app()` when a window opens. The
  selection overlay is the exception: it uses `activate_overlay`, which makes
  the overlay the key and main window and activates the app with
  `ActivateIgnoringOtherApps`; the activation is what lets the overlay receive
  keys and show its cursor, and leaving out `ActivateAllWindows` keeps
  editors, Preferences, and result windows behind other apps. The transparent
  area-selection overlay is a window for
  the install gate but is excluded from `dock_window_count`, so it never
  shows the Dock icon alone. The floating recording panel is excluded from
  `dock_window_count` and from the updater's window count too.
- Create every temporary screenshot, recording, and export through
  `TempFileGuard` so it is deleted on success, cancellation, and error. Do not
  rely on process exit. A worker and a result window share one recording or
  export through `Arc<TempFileGuard>`, so the file outlives whichever side
  finishes first.
- One recording runs at a time. `RecordingState` moves only through
  `recording_state::transition`, which returns ordered `RecordingEffect`s;
  `app_loop/recording.rs` opens and closes the selection overlay and the floating
  recording panel, starts and stops the
  worker, restores the tray, notifies, opens or discards the result, and
  counts the flow as busy. A duplicate or stale session id changes nothing.
  The record shortcut stops an active recording; capture shortcuts still
  capture. Before a drag and with nothing chosen, the selection overlay shows
  a centred hint, **Drag to select the area to record** over **Esc to
  cancel**, that takes no input. The overlay keeps a valid drag as a chosen
  rectangle with four corner handles, **Start Recording**, and **Cancel**. A
  corner drag resizes from the opposite corner and a drag inside moves it,
  both on the display and no smaller than `MIN_RECORD_AREA`; a press starts
  adjusting only after it passes egui's click threshold, so a click inside
  the selection or on a handle changes nothing. The bar hides while a resize
  or move runs and comes back on release, and a corner hit takes a press over
  the bar. A new drag paints the reticle at the pointer with the new area's
  width and height. With no gesture running the reticle shows the pointer's
  capture coordinates, except over the bar and over a chosen selection or its
  corner hit areas. The reticle hides the hardware cursor; a chosen selection
  shows the resize or move cursor, including on its corner hit areas outside
  the selection, and the bar the arrow. Only **Start Recording** or a fresh
  `Return` press returns `SelectionAction::Selected`;
  **Cancel**, `Escape`, and a secondary click return
  `SelectionAction::Cancel`; a primary press outside the bar, the selection,
  and the corner hit areas starts a new drag over the old rectangle.
- The floating recording panel opens on entering `Recording`, on the recorded
  display (the display under the pointer when the request starts, which the
  overlay also uses; the main display for fullscreen), and closes whenever
  `Recording` is left: **Stop**, **Discard**, a settled worker, a failure, or
  Quit. The request samples that display once and carries its AppKit frame
  through the state, so placing the panel never searches the screens again.
  The panel window is borderless and transparent, sits at the status level,
  joins every space, and sets `NSWindow.sharingType = .none`. On macOS 27.2.1
  such a window is absent from `screencapture` stills, from `screencapture -v`
  frames, and from ScreenCaptureKit captures, while a default window is
  present, so the panel never appears in the recording it controls. Its
  **Stop** and **Discard** become `RecordingEvent::Stop` and
  `RecordingEvent::Discard` through `app_loop/recording.rs`, never a direct
  state change.
  It is excluded from `dock_window_count` and from the updater's window count;
  the recording itself holds the update back.
- Give every network operation a timeout, defined as a named constant next to
  the code that uses it (`SFTP_OP_TIMEOUT`, `HTTP_TIMEOUT`,
  `OAUTH_CALLBACK_TIMEOUT`).
- A failed upload keeps the editor or result window open, leaves the
  clipboard untouched, and stays in the window with `Retry` until the user
  retries or dismisses it. `Retry` repeats the destination that failed, even
  when the session destination has changed since. Write the link to the
  clipboard only after the upload succeeds. A recording uploads from its
  exported file in bounded chunks, to SFTP only, and its `Retry` reuses that
  file.
- The editor has two status slots, the upload status and the notice for
  Copy, Save, and edit errors, and shows the one written last
  (`EditorState::visible_status`). Write the upload slot only through
  `EditorState::begin_upload` and `EditorState::finish_upload`, and the notice
  only through `EditorState::set_status`. A copy that
  `AppConfig::copy_on_capture` starts after a capture opens its editor
  (`start_document_copy`) reuses the Copy notice. Every copy takes a
  `CopySequence` on the main thread and writes through `CopyOrder`, so a slow
  copy never overwrites a newer one.
- The result window mirrors those slots with an export job (`ClipJob`), an
  upload status, and a notice (`ClipState::visible_status`). An export copies
  its `ExportKey` into the job, a progress or completion reply applies only
  when its `ClipJobId` matches, and a finished export is cached as a guarded
  file. A changed trim, format, or quality misses the cache; Save and Upload
  under the same key reuse it. A failed export keeps its intent for
  **Retry**; a failed transfer keeps its file for **Retry** without
  re-encoding. Save copies the cached export through the ordered save worker.
  A finished Save is a typed saved path in `ClipState`, shown as `Saved to`
  with **Show in Finder**; it never expires on the timer and goes away when
  another status replaces it or **Dismiss** clears it. **Show in Finder**
  returns `ClipAction::RevealSaved`, which `app_loop/clip.rs` carries out through
  `macos::reveal_in_finder` (`NSWorkspace`); draw code starts nothing.
- The upload destination is one session value in `WindowHost`, seeded through
  `session_upload_destination(AppConfig::default_upload)`: SFTP without the
  `gdrive` feature, the configured destination with it. Only with the feature
  does the editor's Upload menu change it through
  `EditorAction::SelectUploadDestination` for every open editor; neither path
  writes `config.toml`. Screenshots reach the uploader as `UploadSource::Bytes`
  and recordings as `UploadSource::File`, read in bounded chunks; a
  recording always goes to SFTP, even in the `gdrive` build.
- Save `config.toml` through `AppConfig::save`, or through the field-level
  `save_editor_window`, `save_tool_defaults`, `save_onboarding_stage`, and
  `save_recording_export` writers.
  The field-level writers share the same atomic temporary-file-and-rename
  path, so a crash never leaves a half-written file. A recording export
  updates the live configuration and any open Preferences draft before it
  writes the file.
- Verify every SFTP host key against `~/.ssh/known_hosts`. An unknown or
  changed key goes to the user through `HostKeyPrompter`; never trust a key
  silently.
- Install an update only when the app is idle: no minisnap window (the
  selection overlay and a result window count) and no capture, clipboard
  read, recording, export, upload, copy, Drive connection (`gdrive` only), or
  SFTP test in flight. Recording counts from the request through its worker's
  terminal result, and an export counts through its completion, even if its
  window closed. Each of these ends on an event of its own (`CopyFinished`
  for Copy), never on the shared `StatusMessage`. A copy that a capture starts
  after its editor opens counts the same way, so the install waits for it.
  Accepted saves are not counted: `exiting` waits for them, and the helper
  swaps the bundle only after the process exits. Startup discovery only
  schedules the first check; the pure `install_decision` in `update_state.rs`
  runs when a verified update becomes ready, when the last window closes, and
  after busy work finishes. Recheck once after the whole batch of effects of a
  recording transition, never between effects, so the handoff from recording
  to result has no idle gap.
  A manual check from the tray installs without a dialog when nothing is lost.
  Otherwise a native alert titled `minisnap {version} is ready` lists the
  images, result windows, and unsaved Preferences changes that close, and,
  when work runs, says that minisnap relaunches when the current work
  finishes; it offers **Install Now** and **Later**. While a capture, clipboard
  read, or recording runs the alert asks to finish it and offers only
  **Later**; the update then installs once minisnap is idle. **Install Now**
  sets `installing`, closes every window except the Server Host Key prompt
  through `close_window_now` (no discard prompt; keeps the last document and
  tool defaults), and waits for busy work like the idle gate. `installing` is
  the third handoff cause beside `helper_starting` and `relaunch_in_flight`, so
  it blocks new windows and work; Quit abandons it. While a verified update is
  pending the tray item reads **Install Update...** and opens the same alert.
  A check started in Preferences reports only in the **Software update** row on
  the General tab, which offers **Check for Updates** or **Install and
  Relaunch**.
  Spawn the detached helper before `event_loop.exit()`, defer new windows
  while it starts, and quit only after it is running. Captures, recordings,
  Preferences, and clipboard reads drop the request while the helper starts.
  **Open Last Image** keeps its document during handoff so it can be opened
  if the app continues.
  Quit bypasses the discard prompt, stops and discards a recording, cancels
  exports, and waits for both workers to reap before the event loop exits.
  The helper waits for this process to exit, swaps the bundle, and reopens the
  new app with `--updated-from`; on failure it restores the old app and reopens
  it without that flag. Checks are off outside a writable `.app` bundle, so
  `cargo run` and `cargo test` never contact the feed.

### Architecture

- **Separation of Concerns** — `minisnap-core` holds the logic,
  `minisnap-app` holds windows, input, and the event loop.
- **Single Responsibility Principle** — one module per concern: `document/`
  edits, `render/` draws, `upload/sftp.rs` uploads over SFTP.
- **Dependency Direction** — `minisnap-app` depends on `minisnap-core`, never
  the reverse.
- **Explicit Boundaries** — the operating system and the network sit behind
  traits: `CaptureBackend`, `RecordingBackend` with `ActiveRecording`,
  `MediaPlayer`, `Thumbnailer`, `VideoExporter`, `ClipboardBackend`,
  `Notifier`, `SecretStore`, `Uploader`, `HostKeyPrompter`, `ReleaseFeed`,
  `Installer`, `RelaunchLauncher`, `PlistReader`, and `CommandRunner`.
- **Data Flow Clarity** — a trigger becomes an `AppEvent`, and background work
  answers with another `AppEvent`. `AppState` lives in `app_loop/mod.rs`, and
  its event handler in `app_loop/dispatch.rs` routes the events.
- **Minimize Coupling, Maximize Cohesion** — UI code reports what the user
  asked for as an action value; it does not perform the action.
- **Make Invalid States Impossible** — use enums such as `SftpAuthMode`,
  `HostKeyStatus`, `CaptureOutcome`, and `UploadOutcome` instead of flags and
  optional fields.
- **Observability Built-in** — log through `tracing`; the log file is the
  only place a menu bar app can report a background failure.
- **Keep It Boring** — capture and recording go through the system
  `screencapture` tool, and export through `avconvert`. The two exceptions are
  minisnap's own transparent windows: the area-selection overlay for a
  recording, which closes before the process starts, and the floating
  recording panel, which the system excludes from capture.

The project's layers, from top to bottom:

```text
App shell      main.rs, app_loop/, macos.rs
     ↓
Window host    window_host/
     ↓
UI             editor_ui/, clip_ui.rs, selection_ui.rs, recording_panel_ui.rs,
               prefs_ui.rs, onboarding_ui.rs, widgets.rs
     ↓
Theme          theme.rs, icons.rs
     ↓
UI state       editor_state/, clip_state.rs, prefs_state.rs,
               update_state.rs, onboarding_state.rs, recording_state.rs,
               recording_panel_state.rs, hotkeys.rs
     ↓
Core           minisnap-core: document, render, config, capture,
               recording, media, clipboard, notify, upload, update

Background work: runtime/ — started by the app shell, supervises recording
and export processes, probes media, builds thumbnails, runs saves, captures,
uploads, update checks, and document texture conversion, and answers with
AppEvent (events.rs)
```

| Layer | Responsibility |
| --- | --- |
| App shell | Event loop, tray menu, global hotkeys, `AppEvent` routing |
| Window host | Window lifecycle, `wgpu` surfaces, texture uploads, redraws |
| UI | Draw with egui and translate input into state changes and actions; `widgets.rs` holds the controls the windows share |
| Theme | Color tokens, both egui `Visuals`, metric constants, icon textures; read by the window host and the UI, holds no layout and no state |
| UI state | Form, editor and result state, recording transitions and selection geometry, recording panel timing, update decision and notification text, onboarding screens and transitions, validation, viewport math; no egui types |
| Core | Image and media model, rendering, configuration, system and network backends |
| Background work | Supervise recording and export processes, run captures, media probes, thumbnails, uploads, saves, document texture conversion, and update checks off the main thread |

Rules:

- `minisnap-core` MUST NOT depend on `winit`, `egui`, `wgpu`, `tray-icon`,
  or `global-hotkey`, and MUST stay testable without a window.
- `editor_state/`, `clip_state.rs`, `prefs_state.rs`, `update_state.rs`,
  `onboarding_state.rs`, `recording_state.rs`, and `recording_panel_state.rs`
  MUST NOT import `egui` or `winit`, and `clip_state.rs` MUST NOT own a
  `MediaPlayer`, `WindowId`, or a `TempFileGuard`. `prefs_state.rs` may use the
  app's own event payload types, such as `events::CaptureKind`.
- Only the onboarding screen changes through `onboarding_state::transition`;
  `helper_error` and `capture_area` are set beside it. `onboarding_ui.rs`
  reports the user's event and `app_loop/onboarding.rs` carries out the effects.
  Process exit (Quit, **Relaunch minisnap**, System Settings' Quit & Reopen) is not a
  close, so only **Done** or a user close persists `Completed`; startup also
  persists `Completed` when `NotStarted` already has access (an
  `AwaitingRelaunch` launch opens Granted instead). **Grant Access** only
  requests access: the first system prompt opens Settings, and the
  AwaitingGrant screen's own button is the way back.
- The shortcut recorder is split in three. `prefs_ui.rs` reads the key
  events and takes them away from other widgets while a row is listening.
  `window_host/input.rs` (`queue_recording_command`) takes combinations with
  Command before `egui-winit` turns them into Copy, Cut, or Paste.
  `PrefsState::record_key` decides what is accepted, and
  `PrefsState::is_listening` is the only test of whether a row is listening.
  A recorded combination
  needs Command, Control, or Option. A specification typed into
  `config.toml` is not restricted that way: whatever `parse_hotkey` accepts
  still loads, is shown as keycaps, and is saved as typed, apart from
  surrounding whitespace.
- While a recorder is listening, `AppState` offers `AppEvent::Hotkey` to
  `PrefsState::record_registered_hotkey` before it starts a capture or
  recording, because macOS delivers a registered shortcut to the app and not
  to the window. Outside recording a capture hotkey always captures; a record
  hotkey starts a recording when the flow is idle and stops the running one
  otherwise.
- The footer of Preferences reads `PrefsState::save_status`, a typed status
  compared against the last accepted form. Other results and errors go
  through `status_banner` into the panel above the footer. Never derive the
  save status from message text.
- The `draw_*` functions in `editor_ui/`, `clip_ui.rs`, `prefs_ui.rs`, and
  `recording_panel_ui.rs` MUST NOT start uploads or exports, touch the Keychain,
  or write files. They change UI state and return an action. The corresponding
  handlers are in `app_loop/windows.rs` (`EditorAction`), `app_loop/clip.rs`
  (`ClipAction`), `app_loop/prefs.rs` (`PrefsAction`), and
  `app_loop/recording.rs` (`PanelAction`).
- Chrome colors and the metrics windows share come from `theme.rs`:
  `theme::tokens(ctx)` for the active theme and the metric constants. The
  metrics of a single control stay next to it in `widgets.rs`.
  `editor_ui/`, `prefs_ui.rs`, and `window_host/` MUST NOT contain a
  `Color32` literal for chrome. Annotation inks, the image texture tint, and
  the crop selection overlay are drawn over the image and are not chrome.
- Use `widgets::centred_field_margin` to centre single-line field text and
  keep pointer hit testing aligned with the painted text.
- A shared control does not fade its own colors when its `Ui` is disabled:
  egui already fades every shape painted in a disabled `Ui`, so a second
  multiplier makes the control almost invisible.
- A bar is laid out in whole groups. Reserve each group with
  `widgets::bar_group` before drawing its controls, so wrapping never
  splits a group; do not use `ui.horizontal` or `ui.add_enabled_ui` for a
  group, because a child layout takes no part in the bar's wrapping. The
  group widths are `pub(crate)` constants in `editor_ui/toolbar.rs` and
  `editor_ui/footer.rs`. The editor's minimum width is the wider of
  `TOOLBAR_SINGLE_ROW_WIDTH` and `FOOTER_SINGLE_ROW_WIDTH`, so both bars stay
  on one row at every width the window allows; the editor chrome is therefore
  `2 * theme::BAR_HEIGHT` tall, and a test compares that with the rendered bars.
  The result window follows the same rule with `CLIP_FOOTER_SINGLE_ROW_WIDTH`.
  The Upload group and `FOOTER_SINGLE_ROW_WIDTH` follow the build: the split
  button and its menu with the `gdrive` feature, a plain "Upload to SFTP" button
  without it.
- Only the top bar of a document window drags it, from its background; the
  recording panel is dragged by its whole background. A label in a bar that is
  only a readout is not selectable, so a press on it reaches the bar. egui owns
  drag initiation through `ViewportCommand::StartDrag`, so the editor,
  Preferences, and onboarding windows and the recording panel also turn off
  AppKit's native window drag.
- An `egui::Area` lays out with the size of its previous frame. An overlay
  whose content changes compares the Area's size before and after `show`
  and requests a repaint when they differ; `canvas_overlay` in
  `editor_ui/overlay.rs` does this for the canvas status and the crop strip.
- Preview and export MUST agree. The editor preview reuses the geometry,
  widths, and constants from `render/mod.rs` (`compute_arrow_geometry`,
  `callout_geometry`/`CalloutGeometry`, `callout_stroke_width`,
  `AnnotationRect::corners`, `ellipse_contour`, `layout_text`/`TextLayout`,
  `ARROW_TRIANGLES`, `ARROW_OUTLINE_WIDTH`, `arrow_edge_pass_width`,
  `contrast_edge`, `text_edge_reach`, `HIGHLIGHT_ALPHA`,
  `EMBEDDED_FONT_BYTES`); export always goes through `flatten_document`. The
  canvas paints `render::compose_layers` or the per-layer GPU textures and must
  match the three-tier export order.
  `effects::apply_effects` and `render::compose_document_pixels` produce the
  screenshot pixels below the ink, shared by export and the editor texture.
  Annotation text on the canvas is laid out with `annotation_font`
  (`editor_ui/fonts.rs`), the bundled face alone; the system symbol font belongs
  to the interface and never to an annotation. Export also mirrors egui's
  fallback character for a code point the bundled face lacks. A highlight's
  half-disc caps use `HIGHLIGHT_ALPHA` ink to match export's `LineCap::Round`;
  intersecting caps split along the bisector of their centres so no pixel gets
  cap ink twice, a cap radius below two feathers draws a plain line, and a
  stroke shorter than the feather draws one disc.
- Every image edit goes through `ImageDocument::apply` with an `EditCommand`
  so that undo and redo cover it.
- Screenshot and recording filenames — for uploads and for the name suggested
  in the save dialog — come only from `filename::next_screenshot_filename`
  with `AppConfig::filename_template` and the `FileExtension` of the result
  (PNG, MP4, or MOV). Do not build a filename anywhere else.
- Add a new operating system or network capability as a trait in
  `minisnap-core` with a real implementation and a test double.
- Google Drive code sits behind the `gdrive` Cargo feature in both crates, off
  by default: its modules, UI, and tests are gated, and the four direct
  `minisnap-core` dependencies only it uses (`oauth2`, `webbrowser`, `url`,
  `serde_json`) become optional. Only `oauth2` actually leaves the default
  build; `url` and `serde_json` still arrive through `reqwest`, and
  `webbrowser` through `egui-winit`. Types that `config.toml` and the Keychain
  need stay unconditional: `GDriveConfig`, `AppConfig::gdrive`,
  `UploadDestination::GDrive`, and `SecretKey::GDrive*`. CI checks both
  configurations.

**Known exclusions** (to be fixed):

- In the `gdrive` build, `authorize_loopback_with_timeouts` in
  `upload/gdrive_auth.rs` carries `#[allow(clippy::too_many_arguments)]`.
  Group its parameters into a struct and remove the attribute.
- In the `gdrive` build, `upload/gdrive.rs` calls `expect()` on the multipart
  metadata serialization outside tests. Return an `UploadError` instead.

### Code Quality

- Every `pub` item has a `///` doc comment that says what it is for. Inline
  comments explain why, not what.
- The lint levels live in the root `Cargo.toml` under `[workspace.lints]`,
  and each crate opts in with `[lints] workspace = true`. Keep new crates on
  the same setting.
- Do not add `#[allow(...)]` and do not relax `clippy.toml`, `rustfmt.toml`,
  or `[workspace.lints]` to make a check pass. Fix the code.
- `dbg!`, `todo!`, and `unimplemented!` are lint warnings and fail CI.
- Do not use `unwrap()` or `expect()` outside tests. Return a `Result`, or
  recover explicitly, as `MemorySecretStore` does for a poisoned lock.
- `minisnap-core` defines one `thiserror` enum per module (`CaptureError`,
  `ConfigError`, `DocumentError`, `RenderError`, `UploadError`) with messages
  a user can read. `minisnap-app` converts errors to `String` at the point
  where they become a banner, a dialog, or an `AppEvent`.
- A failure in a background task is reported twice: to the user through an
  `AppEvent`, and to the log through `tracing`. Never drop it.
- `unsafe` is limited to the CoreGraphics permission query and request in
  `capture.rs`, the documented AppKit pointer and `superview()` access, Metal
  surface setup, and the update alert's icon assignment in `macos.rs`, the
  `objc2`/`block2` calls in `media/player.rs` and `media/thumbnails.rs`, and the
  notification delegate class, its `init`, and the `NSError` dereferences in
  `notify.rs`. Any new `unsafe` block needs a `// SAFETY:` comment, and `unsafe`
  inside an `unsafe fn` must be explicit (`unsafe_op_in_unsafe_fn`). Workers
  never receive a player, a window, or an AppKit object.
- Name constants for every magic number: limits, timeouts, sizes, default
  shortcuts.
- Use `tracing` macros with structured fields
  (`tracing::warn!(error = %err, "...")`). `eprintln!` appears only in
  `main.rs`, for a startup failure.

### Testing

- Put tests in a sibling file `<module>_tests.rs`, included from the bottom
  of the module:

  ```rust
  #[cfg(test)]
  #[path = "config_tests.rs"]
  mod tests;
  ```

  A short test module may stay inline as `#[cfg(test)] mod tests { ... }`.
- Name every test `test_<what>_<expected behaviour>`, for example
  `test_default_log_path_targets_library_logs_minisnap`.
- Use `expect("...")` with a message that states the expectation. Do not use
  `unwrap()` in tests.
- Tests MUST run headless and offline. They MUST NOT open a window, run
  `screencapture`, `avconvert`, or AVFoundation on real media, read the real
  clipboard or Keychain, or reach a real server. Media and process code is
  tested through pure helpers and doubles.
- Replace system backends with the existing doubles: `MockClipboard`,
  `MockNotifier`, `MemorySecretStore`, and the local doubles in the test
  files (`RecordingSender`, `MockCapture`, `StubUploader`,
  `RecordingPrompter`, `StubRecordingBackend`, and `StubVideoExporter`). The
  real `AVPlayer`, `Thumbnailer`, and `avconvert` are covered by the manual
  check only.
- Gate test doubles and test-only constructors in `minisnap-core` with
  `#[cfg(any(test, feature = "test-util"))]`. `minisnap-app` enables this
  feature only through its dev-dependency, so a release build with the
  default features or `gdrive` omits those items. Apply the same gate to each new double or test-only constructor.
- Test HTTP and OAuth code against a server bound to `127.0.0.1:0` inside
  the test, as `upload/gdrive_tests.rs` does with the `gdrive` feature.
- Test egui code through the helpers in `test_support.rs`, which drive
  widgets without a window.
- UI code records a widget for these tests through
  `widget_record::record_widget` or `widget_record::record_widget_rect`,
  which it calls in every build and which record only in test builds.
  Never call `test_support` from UI code behind an inline `#[cfg(test)]`.
- Keep logic that needs a test out of `app_loop/` and `macos.rs`: put it
  in a pure function or in the state modules, where a test can reach it.
- Use temporary directories for file tests. Never write to the real
  `~/Library` paths.

### Dependency Management

- **Lock versions with `Cargo.lock`.** `Cargo.toml` states the compatible
  release line (`egui = "0.31"`); the committed `Cargo.lock` pins the exact
  versions. Commit `Cargo.lock` together with every manifest change.
- **Do not run `cargo update` as part of another task.** Upgrading
  dependencies is its own change.
- **Prefer the standard library.** Add a dependency only when it brings
  significant value.
- **Reputable sources only.** Use well-established, actively maintained
  crates from crates.io.
- **Avoid unpopular libraries.** No niche or obscure crates.
- **Minimize the dependency count.** Justify every addition; each one adds
  attack surface and build time.
- **Use the latest stable version.** Check crates.io when adding a
  dependency instead of copying a version from memory.
- **Keep the stack pure Rust.** The one exception is `ring`, the crypto
  backend of rustls and `russh`. Do not add crates that need OpenSSL,
  `libssh2`, `aws-lc-sys`, cmake, or another C library; TLS goes through
  rustls.
- **Disable unused default features**, as `image` and `reqwest` do.
- Keep the `egui`, `egui-winit`, `egui-wgpu`, and `wgpu` versions compatible
  with each other; upgrade them together.

**Rationale**: fewer, well-vetted dependencies reduce security, supply-chain,
and maintenance costs.

### Configuration & Documentation

- Use `toml_edit` for full reads and writes of `config.toml` and for
  field-level writes that preserve comments.
- Non-secret settings belong in `AppConfig` (`config.rs`). Give every new
  field a default through `#[serde(default)]` so that an existing
  `config.toml` still loads.
- Secrets — passwords, key passphrases, OAuth tokens, the OAuth client
  secret — go to the Keychain through `SecretStore` with a `SecretKey`
  variant. Never write a secret to `config.toml`, a temporary file, or the
  log.
- Scrub every upload error before it reaches the log or the UI: use
  `redact_secrets` or `UploadError::with_redacted_secrets` with the secrets
  the operation used.
- The Keychain service name and the bundle identifier come from one
  `BUNDLE_ID` constant (`com.maximtop.minisnap`); `KEYCHAIN_SERVICE` and
  `CFBundleIdentifier` in `assets/Info.plist` must stay equal to it.
- The package version in the `crates/minisnap-core/Cargo.toml` and
  `crates/minisnap-app/Cargo.toml` manifests and
  `CFBundleShortVersionString` in `assets/Info.plist` MUST match. The private
  `xtask` crate's version does not follow this rule.
- The only environment variables the app reads are `MINISNAP_LOG` and, as a
  fallback, `RUST_LOG`; both hold a `tracing` filter. Do not add
  configuration through environment variables.
- Do not hardcode hosts, credentials, or user paths. Derive user paths from
  `HOME`, as `default_config_path` and `default_log_path` do.
- Update `README.md` when user-visible behaviour changes, and this file when
  commands, structure, or conventions change.

### Other

- UI text is English. A menu item or button that opens a dialog ends with
  `...` (`Preferences...`, `Save...`).
- In UI text the app's name is `minisnap` inside a sentence
  (`Relaunch minisnap`) and `Minisnap` where it starts one
  (`Minisnap is up to date`). Log messages stay lowercase.
- Shortcuts are written with macOS symbols in the UI and in documentation
  (`⌥⌘5`); `parse_hotkey` also accepts names (`Cmd+Alt+5`).
- Commit subjects are imperative and start with a capital letter: `Add ...`,
  `Fix ...`, `Remove ...`.
