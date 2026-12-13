# BigThoughts

A clean-room mind-map editor in Rust, using egui and Vello over wgpu.

![Desktop editor showing the Estuary map](docs/screens/desktop.png)

## Desktop prototype

```sh
cargo run -- docs/examples/estuary.md
cargo test
```

Maps save as **JSONL** with an adjacent `<name>.media/` directory for attachments. Markdown, ZIP and unpacked legacy projects open as imports. [Try the Estuary example](docs/examples/estuary.jsonl).

Style → Map → Both sides enables **Auto-balance branches** by default. It balances visible subtree heights, respecting pinned and manually assigned branches. Turn it off to keep the current sides.

**Git** uses a dedicated local repository with `map.jsonl` and `map.media/`. Create a Git map in an empty folder, connect an `origin` or open an existing clone. Commit and sync uses the system Git identity and `main`. [Merge behavior and limitations](docs/bigthoughts-format.md#git-working-format).

**Import:** ITMZ, Mindroot v2/v3 JSONL and JSON trees, Markdown or indented outlines, FreeMind, OPML, XMind, and Obsidian Canvas. These are conversions, not lossless round trips. External vault assets, complex formatting, groups and some metadata are not mapped.

**Export:** Markdown outline, JSON tree, OPML, SVG, PNG, PDF and standalone HTML. Visual exports use the visible layout with simplified text, shapes and connections. Keep the JSONL and media directory together for editing.

 Tab adds a child, Enter adds a sibling, F2 edits, Space folds a branch, and the arrow keys navigate spatially. The [style inspector](docs/screens/style.png), notes, outline and vector library share the canvas.

## Platforms

The Android NativeActivity library can be checked with `cargo check --lib --target aarch64-linux-android`. The Android [NativeActivity bridge](android/src/main/java/app/bigthoughts/MapActivity.java) uses the system document picker for import and JSONL export. The picker does not yet transfer adjacent media. APK packaging and device testing are outstanding. Browser and Google Drive integration are on the backlog.

## Design and formats

- [Design](docs/bigthoughts-design.md) · [Tablet](docs/mockups/04-tablet.png) · [Phone](docs/mockups/05-phone-focus.png) · [Phone style sheet](docs/mockups/06-phone-style.png)
- [Markdown and projects](docs/bigthoughts-format.md) · [Original example](docs/examples/estuary.md)
- [Platform plans](docs/bigthoughts-platform.md) · [ITMZ input format](docs/itmz-format.md)
- [Lucide license](assets/LUCIDE-LICENSE.txt)
