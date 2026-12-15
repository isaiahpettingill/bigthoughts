# BigThoughts — native platforms, touch and media

## Browser target (planned)

The browser editor is a separate Rust/Wasm build, not a shell around the native app. The proposed rendering path is egui and Vello over WebGPU. Any browser bindings and bootstrap code belong exclusively to this target.

Anonymous sessions open a local project ZIP into memory and download the same archive format without uploading the map. Optional Google sign-in enables a Drive file picker and explicit saves to a single project archive using `drive.file` access. Track the remote file ID and revision outside the project manifest; if the remote version changes, offer a separate copy rather than silently replacing it. Both paths need a shared byte-stream ZIP reader/writer rather than native temporary paths.

## Native-only runtime

BigThoughts targets desktop (including touchscreens) and Android phones/tablets. **Rust + egui + Vello** render all application UI, the map, Markdown, SVG and math. No JavaScript, Tauri, WebView, browser engine or web-rendering fallback. External web links may open the system browser on explicit activation; they never render in the app.

On Android, cross-compile the Rust core with the **Android NDK** (`cargo-ndk` or equivalent), start with `arm64-v8a`, and use the Android SDK/Gradle toolchain to package the native activity and libraries as an APK/AAB. Prototype eframe/winit Android activity integration and Vello/wgpu Vulkan on physical devices before locking minimum OS/GPU targets. Keep any JNI/Kotlin bridge limited to Android services: lifecycle, IME, insets, document picker and external file opener. Recreate graphics surfaces after activity changes and resume, preserve unsaved edits across rotation and process recreation, and don't draw while suspended. Hardware keyboards and mice use the same input bindings as desktop.

For a Markdown file with adjacent media, use a user-granted **Storage Access Framework** directory tree (`ACTION_OPEN_DOCUMENT_TREE`) or import a working copy into app storage and export the pair. Persist URI grants where supported; if access is lost, ask the user to pick the folder again. Treat provider files as streams/document IDs, not filesystem paths. Don't request broad storage access. Provider-backed writes may not support atomic replacement; stage and verify writes and use conflict-safe save/export rather than promising a filesystem-style atomic rename.

## Direct touch and gestures

Use the same canvas gestures on Android and desktop touchscreens. On compact screens reduce the toolbar to primary actions and overflow, and use sheets or full-screen inspectors instead of shrinking the right dock. Use at least 48 dp touch targets on Android and offer touch density on desktop. Respect system insets and reserved edge gestures. Keep this UI free of inline instructions.

| Gesture | Action |
|---|---|
| Tap topic label or body | Select. Tapping a fold control, link, attachment, or GIF image activates that target instead. |
| Double-tap topic / empty space | Edit its title / create a floating topic. Don't apply the topic's double-tap edit action to its GIF or attachment target. |
| Long-press topic | Context actions for create child/sibling, move, attach and multi-select. No keyboard modifier required. |
| One-finger drag on blank canvas | Pan. |
| Drag a selected topic or handle | Preview reorder, reparent or resize after crossing a movement threshold. Commit only on valid release; cancellation leaves the map unchanged. |
| Two-finger drag/pinch | Pan and zoom around the finger midpoint, without rotation. The second finger cancels any pending tap, long press or structural drag. Lifting one finger must not commit a canceled edit or trigger a tap. |

Route each touch sequence to one target, distinguish synthetic mouse events from real pointer events, and keep canvas gestures out of docks and active text editors. Give the IME composition, caret and selection handles priority while editing; keep the active editor above the soft keyboard. Android Back dismisses the active menu/keyboard, then leaves the current tool or dock, then navigates out of the document without silently losing edits.

## Attach any document and open it externally

**Attach File** accepts arbitrary document types and copies the original bytes into the map's adjacent media directory. A topic can have multiple attachments. An attachment badge or a regular relative Markdown link can open the same file; **Copy Link** copies the relative Markdown link for use in titles or notes. The file and its links travel together with the map. Attachments don't need a built-in previewer.

- **Desktop:** on explicit activation, resolve the file within the document's allowed media root and hand it to the OS default file handler using a native API or desktop portal. Use a chooser if there is no default, or offer reveal/export if no handler is available. Do not build a shell command from a filename. BigThoughts never executes attachments internally; for executable files, scripts or shortcuts offer explicit file reveal/export rather than a direct launch.
- **Android:** use `ACTION_OPEN_DOCUMENT` to pick a file. To open an attached document, use `ACTION_VIEW`, the file's MIME type when available and a temporary read-only `content://` grant. Use a scoped `FileProvider` for app-owned or staged files, not `file://` or public paths. Use Android's default handler or system resolver, and offer export if there is no handler. No silent external edit round-trip is promised.
- Never open files during load, import, hover or preview. Missing attachments remain visible as recoverable references; do not fetch a replacement or search outside the media root. Opening an ordinary Markdown link to a GIF opens its external handler; embedding a GIF on the canvas uses the player below.

## GIF playback on the map

A GIF placed as a topic graphic or a floating image displays its first frame at rest. **Mouse or hovering pen:** entering the image starts animation; leaving stops it and restores the first frame. **Touchscreen:** tapping the image starts animation; tapping the same image again stops it and restores the first frame. A tap on the graphic toggles playback without entering text edit; use the topic label or surrounding body to select the node. Dragging or pinching over it never counts as a tap. A keyboard action on a focused GIF provides the same play/stop toggle. Keep any play/stop affordance icon-only with an accessible label.

Respect GIF frame timing, transparency and disposal. Loop while active, using the GIF loop count if specified (otherwise play once and hold the last frame until stopped). Stop when the graphic is folded away, leaves the visible canvas, is removed, the document switches or the app suspends. In reduced-motion mode suppress hover playback but preserve explicit tap/keyboard playback. Playback is view state: it is not stored or added to undo and never changes topic measurements. Decode and composite frames natively with bounded byte, pixel, frame and cache budgets; upload only active frames, and schedule redraws only when due. A malformed or oversized GIF displays a poster or missing-media fallback, not an unbounded decode.

## Acceptance checks

- On physical arm64 Android and a desktop touchscreen, navigate solely by touch, create and edit topics, pinch over a selected branch without moving it, and rotate with an active draft. Verify the system keyboard doesn't create siblings while composing text.
- Copy a PDF and an unknown file type from the OS picker, link both in a note, move the map and its media together and verify the link still resolves. Test default-app, chooser and no-handler cases; opening one file must not grant access to the rest of the document folder.
- Hover a placed GIF and move the pointer away; on touch tap it twice, then try a drag and pinch starting over the same image. Only hover or explicit toggles should change playback. Check reduced motion, offscreen suspension and a malformed GIF.
