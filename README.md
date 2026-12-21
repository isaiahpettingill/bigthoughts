# BigThoughts

A clean-room mind-map editor in Rust, using egui and Vello over wgpu.

![Desktop editor showing the Estuary map](docs/screens/desktop.png)

## Desktop prototype

```sh
cargo run -- docs/examples/estuary.bigthoughts
cargo test
```

Inline audio (WAV, FLAC, Ogg Vorbis, Opus and MP3) and video (WebM and MP4) use Android’s media codecs or desktop FFmpeg (`ffplay` and `ffmpeg` on `PATH`).

Maps save as one **.bts** file including attachments. **.bigthoughts** remains supported for opening and saving. JSONL, Markdown, ZIP and unpacked legacy projects open as imports. [Try the Estuary example](docs/examples/estuary.bigthoughts).

**View → Align levels** or **Style → Map → Align levels** snaps same-depth topics into columns on each side. Pinned and floating subtrees keep their own positions.

The [desktop toolbar](docs/screens/manual-layout.png) and Layout menu offer **Left**, **Both sides**, **Right**, **Auto-balance**, and **Align levels**. Turn off auto-balancing to keep current sides. Drag main branches to reorder or move between sides, or select any descendant and use **Branch side**. Manual sides and alignment are saved independently.

**Git** uses a dedicated local repository with `map.records` and `map.media/`. Create a Git map in an empty folder, connect an `origin` or open an existing clone. Commit and sync uses the system Git identity and `main`. [Merge behavior and limitations](docs/bigthoughts-format.md#git-working-format).

**Import:** ITMZ, Mindroot v2/v3 JSONL and JSON trees, Markdown or indented outlines, FreeMind, OPML, XMind, and Obsidian Canvas. These are conversions, not lossless round trips. External vault assets, complex formatting, groups and some metadata are not mapped.

**Export:** Ctrl+E offers **Whole map** and **Selected branch**. You can also right-click a topic → **Export branch**. Choose BigThoughts, Typst, Markdown, JSON tree, OPML, SVG, PNG, PDF, standalone HTML or experimental ITMZ. The branch becomes the new root; internal relationships and notes stay with it. A branch `.bts` includes only referenced media. Visual branch exports expand descendants even when folded in the original. Print preview opens a PDF in the desktop system viewer. ITMZ export is a partial interchange format, not a lossless backup.

**Math:** Use `$…$` for inline LaTeX, `$$…$$` or `\[…\]` for display math, `%…%` for inline Typst math, and `%%…%%` for Typst math that can span multiple lines (display mode). LaTeX supports standalone environments such as `align*`, `gather*`, `cases`, and `pmatrix`. While editing, the formula renders outside its delimiters and shows its source with a live preview when the caret is inside. Typst math and free-form `typst` blocks use the embedded Typst compiler. **File → Document settings** stores the workbook’s Typst and LaTeX preambles. LaTeX previews support math macros, not arbitrary packages. Editable Typst (`.typ`) and LaTeX (`.tex`) outlines use [Tylax](https://docs.rs/tylax/) for conversion between languages. The [canvas also typesets equations](docs/screens/inline-math.png).

**Protection:** File → Set password encrypts the saved native map, including media, using passphrase-based age encryption. The password cannot be recovered. Decrypted working files and print previews use temporary storage. Other export formats, including ITMZ, are not encrypted. Git workspaces remain plaintext.

## Markup and drawings

**Help → Markup Reference…** lists the supported syntax. In topics and notes,
`<color "red">…</color>` accepts CSS color names or hex colors, `<sub>…</sub>`
and `<super>…</super>` set scripts, and `<size 48>…</size>` sets a text size in points.

Fenced `mermaid`, `pikchr`, `cetz`, and `typst` blocks render locally. Use `cetz`
for a canvas body (drawing functions and the `plot` and `chart` modules are
available), or `typst` for a document snippet with explicit imports. The
[bundled CeTZ and CeTZ-Plot packages](assets/typst/README.md) work offline.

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
| Child table, sibling table, convert to table | Ctrl+K, Ctrl+Shift+K, Ctrl+Alt+K |
| Commands, find, export, inspector | Ctrl+Shift+P, Ctrl+F, Ctrl+E, Ctrl+Alt+I |
| Fit, actual size, zoom | Ctrl+0, Ctrl+1, Ctrl++/− |
| Insert parent, delete topic but keep children | Shift+Insert, Ctrl+Delete |
| Group siblings, summarize sibling range | Ctrl+G, Ctrl+Shift+G |
| Hyperlink, back, forward | Ctrl+Shift+L, Ctrl+[, Ctrl+] |
| Find and replace, fit selection | Ctrl+Alt+F, Ctrl+Shift+0 |
| Focus, outline, callout, notes pane | Ctrl+., Ctrl+Shift+O, Ctrl+T, Ctrl+Shift+T |
| Present by topic or branch | F5, Shift+F5; arrows or Space to step, F for full screen, Esc to end |
| Quick capture in the active map | Alt+Shift+Space |
| Shortcut reference and remapping | F1, Ctrl+/, or ? |

Right-click a topic or use Style → Topic to change its shape or incoming connector and add a connector note. Click a connector note to edit it. Style → Levels sets depth defaults. **Ctrl+T** adds a [draggable callout](docs/screens/callout.png) with a triangular tail pointing to its owner. Callouts are separate from Markdown documents.

**Topic → Graph space** adds a free-form graph. Double-click empty space to place a node, drag to move it, and Shift-drag between nodes to connect them. On mobile, select a node, tap **Connect**, then tap the destination. The graph header switches new edges between directed and undirected. Drag the lower-right grip to resize. Jump arrows reveal connections hidden by folded branches.

Drag a branch onto a topic to reparent it; hold Alt to position instead. Topic → Structure includes boundaries, groups, summaries, sorting and numbering. Click a relationship to change its label, routing, markers, direction or color. Drag the line to adjust its bend. Layout includes map and subtree modes, spacing, curvature and reflow. Style → Map contains theme swatches and a reusable local style slot.

View → Filter and Conditional formatting share whitespace-separated conditions, e.g. `priority=2 !done=true`, `tag=research`, `level=2` or `text=todo`. All conditions must match. Later matching rules take precedence; removing one restores the underlying style. View → Slides stores an ordered list of branch views. The task inspector can summarize descendant progress, effort and cost by unit.

In Outline, double-click or type to edit, Enter creates a sibling, Tab/Shift+Tab indent/outdent, and Backspace removes an empty leaf. Double-click empty canvas for a floating idea, or Shift+double-click for a sticky note. View → Tasks and tags edits due dates, resources, progress, priority and tags. Find includes notes and task metadata.

Shortcuts follow [Mindroot’s keyboard workflow](https://github.com/falhad/mindroot#keyboard) with BigThoughts’ own Enter behavior. Quick capture is in-app, not a system-wide hotkey. Rich branch clipboard data stays within the current map; other applications receive indented text. This is not full feature parity: there is no shared library, real-time collaboration, plugin host, AI integration, or complete iThoughts format conversion.

## Local API

Enable the [localhost API](docs/local-api.md) in **Help → Settings → Local API**. It can read and navigate a map, search topics and notes, and apply edits. The listener also serves its documentation at `/docs`.

## Updates

Desktop release builds check the public GitHub Releases endpoint at startup. Help → Check for Updates runs a manual check. Updates require confirmation. Each push or manual run on `main` publishes a GitHub Release after all three signed packages pass verification. CI adds the workflow run number to the Cargo patch version (e.g. 0.1.0 + run 42 → v0.1.42) and embeds it in every package. A manually pushed version tag must match Cargo.toml. Rerunning a published build leaves its release intact. No credentials or map data are sent by the updater.

Desktop downloads are size- and SHA-256-checked against GitHub metadata. Linux verifies the detached signature with `gpgv` and the bundled public key. A running AppImage replaces itself atomically and restarts; other Linux builds offer a verified AppImage download. Windows verifies the detached signature against the bundled release key, then silently replaces the installed or portable app and restarts it. Both platforms reopen the current saved map. Android checks manually and hands the APK download to the system for installation.

## Platforms

The Android NativeActivity library can be checked with `cargo check --lib --target aarch64-linux-android`. The Android [NativeActivity bridge](android/src/main/java/app/bigthoughts/MapActivity.java) uses the system document picker for import and saving .bts packages. CI builds a signed ARM64 APK; physical-device validation is outstanding. On Android, **Google Drive → Sign in with Google** uses the system account picker and Google Play services. Native authorization is tied to the APK package and signing certificate. The browser flow remains available with a configured OAuth client.

## Design and formats

- [Design](docs/bigthoughts-design.md) · [Tablet](docs/mockups/04-tablet.png) · [Phone](docs/mockups/05-phone-focus.png) · [Phone style sheet](docs/mockups/06-phone-style.png)
- [Map format](docs/bigthoughts-format.md) · [Original example](docs/examples/estuary.bigthoughts)
- [Platform plans](docs/bigthoughts-platform.md) · [ITMZ input format](docs/itmz-format.md)
- [Lucide license](assets/LUCIDE-LICENSE.txt) · [STIX Two Math license](assets/STIX-OFL.txt) · [TeX renderer notices](assets/LATEX-RUST-NOTICE.txt)
