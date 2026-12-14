# BigThoughts

A clean-room mind-map editor in Rust, using egui and Vello over wgpu.

![Desktop editor showing the Estuary map](docs/screens/desktop.png)

## Desktop prototype

```sh
cargo run -- docs/examples/estuary.bigthoughts
cargo test
```

Maps save as one **.bts** file including attachments. **.bigthoughts** remains supported for opening and saving. JSONL, Markdown, ZIP and unpacked legacy projects open as imports. [Try the Estuary example](docs/examples/estuary.bigthoughts).

**View → Align levels** or **Style → Map → Align levels** snaps same-depth topics into columns on each side. Pinned and floating subtrees keep their own positions.

The [desktop toolbar](docs/screens/manual-layout.png) and Layout menu offer **Left**, **Both sides**, **Right**, **Auto-balance**, and **Align levels**. Turn off auto-balancing to keep current sides. Drag main branches to reorder or move between sides, or select any descendant and use **Branch side**. Manual sides and alignment are saved independently.

**Git** uses a dedicated local repository with `map.records` and `map.media/`. Create a Git map in an empty folder, connect an `origin` or open an existing clone. Commit and sync uses the system Git identity and `main`. [Merge behavior and limitations](docs/bigthoughts-format.md#git-working-format).

**Import:** ITMZ, Mindroot v2/v3 JSONL and JSON trees, Markdown or indented outlines, FreeMind, OPML, XMind, and Obsidian Canvas. These are conversions, not lossless round trips. External vault assets, complex formatting, groups and some metadata are not mapped.

**Export:** Markdown outline, JSON tree, OPML, SVG, PNG, PDF and standalone HTML. Visual exports use the visible layout with simplified text, shapes and connections. Keep the native map file for editing.

## Editing

**Ctrl+Enter** opens the [topic document editor](docs/screens/document.png). The heading is the topic title and the body is its existing Markdown note. A blank topic shows the first nonempty line of its document, and the document icon opens the full text. Click a line to edit it; Enter renders the completed line. Lists, fenced code, tables and display math stay together. The editor supports headings, emphasis, strikethrough, code, quotes, task lists, tables, links, and inline `$…$` and display `$$…$$` TeX. Source edits the whole note. Done or Escape applies the edits as one map change. Ctrl+S saves without closing the editor. Math is typeset locally with STIX Two Math, without a browser or JavaScript.

| Action | Keys |
| --- | --- |
| Child, sibling, sibling before | Tab, Enter, Ctrl+Shift+Enter |
| Inline title, new line, finish | F2, Shift+Enter, Escape |
| Move, extend selection, central topic | Arrows, Shift+arrows, Home |
| Reorder, indent, outdent | Alt+↑/↓, Alt+→, Alt+← |
| Copy, cut, paste, duplicate, select all | Ctrl+C/X/V/D/A |
| Delete, fold | Delete or Backspace, Space |
| Undo, redo | Ctrl+Z, Ctrl+Y or Ctrl+Shift+Z |
| Commands, find, export, inspector | Ctrl+K/F/E/I |
| Fit, actual size, zoom | Ctrl+0, Ctrl+1, Ctrl++/− |
| Focus, outline, callout, notes pane | Ctrl+., Ctrl+Shift+O, Ctrl+T, Ctrl+Shift+T |
| Present by topic or branch | F5, Shift+F5; arrows or Space to step, F for full screen, Esc to end |
| Quick capture in the active map | Alt+Shift+Space |
| Shortcut reference and remapping | F1, Ctrl+/, or ? |

Right-click a topic or use Style → Topic to change its shape or incoming connector and add a connector note. Click a connector note to edit it. Style → Levels sets depth defaults. **Ctrl+T** adds a [draggable callout](docs/screens/callout.png) with a triangular tail pointing to its owner. Callouts are separate from Markdown documents.

In Outline, double-click or type to edit, Enter creates a sibling, Tab/Shift+Tab indent/outdent, and Backspace removes an empty leaf. Double-click empty canvas for a floating idea, or Shift+double-click for a sticky note. View → Tasks and tags edits due dates, resources, progress, priority and tags. Find includes notes and task metadata.

Shortcuts follow [Mindroot’s keyboard workflow](https://github.com/falhad/mindroot#keyboard) with BigThoughts’ own Enter behavior. Quick capture is in-app, not a system-wide hotkey. Rich branch clipboard data stays within the current map; other applications receive indented text. This is not full feature parity: there is no shared library, real-time collaboration, plugin host, AI integration, or complete iThoughts format conversion.

## Updates

Desktop release builds check the public GitHub Releases endpoint at startup. File → Check for updates runs a manual check. Updates require confirmation. Each push or manual run on `main` publishes a GitHub Release after all three signed packages pass verification. CI adds the workflow run number to the Cargo patch version (e.g. 0.1.0 + run 42 → v0.1.42) and embeds it in every package. A manually pushed version tag must match Cargo.toml. Rerunning a published build leaves its release intact. No credentials or map data are sent by the updater.

Desktop downloads are size- and SHA-256-checked against GitHub metadata. Linux verifies the detached signature with `gpgv` and the bundled public key, replacing a running AppImage atomically for the next launch. Other Linux builds offer a verified AppImage download. Windows requires a trusted Authenticode signature matching the bundled certificate before starting the installer. Android checks manually and hands the APK download to the system for installation.

## Platforms

The Android NativeActivity library can be checked with `cargo check --lib --target aarch64-linux-android`. The Android [NativeActivity bridge](android/src/main/java/app/bigthoughts/MapActivity.java) uses the system document picker for import and saving .bts packages. APK packaging and device testing are outstanding. Browser and Google Drive integration are on the backlog.

## Design and formats

- [Design](docs/bigthoughts-design.md) · [Tablet](docs/mockups/04-tablet.png) · [Phone](docs/mockups/05-phone-focus.png) · [Phone style sheet](docs/mockups/06-phone-style.png)
- [Map format](docs/bigthoughts-format.md) · [Original example](docs/examples/estuary.bigthoughts)
- [Platform plans](docs/bigthoughts-platform.md) · [ITMZ input format](docs/itmz-format.md)
- [Lucide license](assets/LUCIDE-LICENSE.txt) · [STIX Two Math license](assets/STIX-OFL.txt) · [TeX renderer notices](assets/LATEX-RUST-NOTICE.txt)
