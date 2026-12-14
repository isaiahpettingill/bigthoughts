# BigThoughts map format

The default extension is `.bts`. Both `.bts` and `.bigthoughts` use the same self-contained ZIP container. Its `bigthoughts.json` manifest is `{"format":"bigthoughts","version":2,"document":"map.records"}`. The `map.records` stream uses the record schema below; `map.media/` contains embedded files. Project identity and metadata live in the map record. Saving replaces the complete package via a temporary sibling. [Example](examples/estuary.bigthoughts).

Protected maps wrap the whole ZIP in the binary age v1 passphrase format (`age-encryption.org/v1`), without changing the filename extension. Temporary working copies are not encrypted. Standard Save As and native branch exports retain protection. Other exports do not.

`style.layout.mode` accepts `horizontal`, `up`, `down`, `vertical`, `topDown`, `fishbone` or `outline`. Topic `layoutMode` overrides it for descendants. `style.slides` stores ordered topic IDs; `style.filter` stores view conditions. `style.rules` is a list of `{when, set}` objects, later matches override individual properties. `group` identifies a selection group, `boundary` encloses a subtree, and a summary topic references sibling `members` by stable ID. Numbering is derived, never prepended to the stored title.

`style.layout.alignLevels` aligns column centers by visible depth independently on each side. It defaults to false. `style.layout.balanced` controls branch balancing separately.

`style.view` stores the last explicitly saved view: `dark`, `reduceMotion`, `focus` and `selected` topic IDs, and `fit`. Manual views also store `zoom` and a two-number `pan` relative to the canvas center. Fit mode recomputes bounds for the receiving window. Navigation by itself does not mark a map as modified. Window chrome, open panels, shortcut bindings and library preferences remain outside the document.

## Legacy Markdown import (v1)

BigThoughts stores a UTF-8 `.md` file and adjacent media. They can stand alone or travel in a project folder or ZIP archive. In a Markdown viewer the map reads as a heading and an ordered-by-position outline; only the optional links/style blocks and notes follow it. A text editor or LLM can add a bullet, change a note, or link two topics without recomputing layout. The [Estuary example](examples/estuary.md) is a complete design fixture, with its [adjacent SVG](examples/estuary.media/estuary-section.svg).

## Project envelope v1

Legacy maps may use `.zip`. A folder and its `.zip` or legacy `.bigthoughts` archive have identical relative paths, with **no enclosing directory** in the ZIP. In addition to the files below, the root contains `bigthoughts.json`. Example:

```json
{"format":"bigthoughts","version":1,"projectId":"7e24e412834524fa9c82662a","document":"estuary.md","title":"Estuary restoration","lastEditor":"0.1.0","metadata":{}}
```

`version` identifies the envelope schema. `lastEditor` is the writing app version. Saving a project preserves its identity, metadata and unknown manifest fields. `document` names a single root file. Other archive files must be below its matching media directory. The reader limits the manifest to 64 KiB, Markdown to 16 MiB, each attachment to 128 MiB, and the expanded archive to 256 MiB and 10,000 entries.

The legacy test writer patches topic lines when the topic count, notes, relationships and map style are unchanged. It assigns missing IDs and preserves unchanged lines, including CRLF. Other edits can still reformat the document. Before writing, it parses the result and checks for semantic changes, ignoring surrounding blank lines in note bodies. `literalTaskPrefix:true` distinguishes a title beginning with `[x] ` or `[ ] ` from a task. The ZIP contains no parallel JSONL document.

## Git working format

A dedicated Git working repository stores the unpacked `map.records` and optional `map.media/` for readable diffs. File → Save writes this working copy; Git → Commit records a revision. Save As creates a portable `.bts` package by default. Older `map.jsonl` files can be imported via File → Open.

The first line is a `map` record (`bigthoughts:1`, root ID, map style and project metadata). Sorted `node` records contain `id`, `parentId`, ordered `children`, Markdown `text`, `checked` and `fields`. Notes and relationships have their own records. Newly created topics and relationships use random IDs. A rename changes one record. This is BigThoughts JSONL, **not** Mindroot's native schema.

The implementation draws on [Mindroot’s MIT-licensed merge design](https://github.com/falhad/mindroot/blob/eaed20a04c5420e9c0791790e3bc585b452802c3/src/sync/merge.ts) and [sync documentation](https://github.com/falhad/mindroot/blob/eaed20a04c5420e9c0791790e3bc585b452802c3/docs/sync.md). BigThoughts uses independently implemented Rust code and explicitly reviews conflicting fields rather than choosing by device time.

Commit and sync fetches `origin/main`, fast-forwards when possible and otherwise compares both versions to their common ancestor. Independent field edits combine. Concurrent child additions are retained, removals are respected, and local order breaks ties. Conflicting fields and delete-versus-edit cases are reviewable before committing. Parent IDs determine placement; unreachable topics are reattached and dangling relationships removed during repair. Conflicting binary files stop the merge. No force push. If the remote advances during a push, the local commit remains available for the next sync.

Sync is manual. Create the first map in an empty directory and connect it to an empty remote. On another device, clone that repository with Git and open the clone. Pre-existing Git identity and noninteractive authentication are required. History can restore map records or the selected topic from the last 40 map revisions into the editor. It does not roll back media files.

## Legacy Markdown reference: physical files

```text
estuary.md
estuary.media/
  estuary-section.svg
  survey-log.csv
  photos/
    station-03.webp
```

- The media root is the filename stem plus `.media/`. Omit it when no media is used. Use relative paths with `/`; normal Markdown link destinations use standard percent-encoding for spaces. JSON path values use literal paths. Resolve them relative to the Markdown file. Media-backed canvas, topic vectors, note images and attachments all follow these rules. Attachments can contain arbitrary document bytes; only explicitly embedded supported media is rendered in the map. Do not use absolute paths, UNC paths, `..`, symlink escapes or network URLs for embedded media. An ordinary external hyperlink is distinct from an embed; don't fetch it during parsing or preview.
- The Markdown file is authoritative. Never edit a shared-library SVG in place through a document. Insertions from the global imported library copy a sanitized SVG into the document media folder, deduping by content hash. The persisted reference is to that copy. `lucide:<slug>` is the exception: it resolves from the bundled versioned icon set. Preserve unresolved slugs and show a missing icon rather than a wrong substitute.
- Single file save: write media additions before referencing them, write Markdown to a temporary sibling, then atomically replace the document where supported. Never auto-delete unreferenced media on save. Save As can copy the media root and rewrite its prefix; a plain filesystem rename of a paired document requires renaming the folder and adjusting links too. Share the Markdown and its media together. The legacy Markdown format did not store the viewport or selection.

## Document grammar

Use the exact header marker `<!-- bigthoughts:1 -->` on line one (allow a UTF-8 BOM when reading; canonical output has none). Accept LF and CRLF; generate LF. After optional blank lines, read one level-one ATX heading as the root. Read the immediately following outline as `- ` bullets, with the root's children at column zero and exactly two spaces per deeper child level. An optional task marker `[ ] ` or `[x] ` follows the bullet; use lowercase `x` canonically. One physical line per topic. A `br` element or arbitrary HTML is **not** required to get wrapping: the renderer wraps titles to the measured or configured width. Rich blocks belong in notes.

Prefix sections with exact column-zero marker comments. The sections are optional and ordered: `<!-- bigthoughts:links -->`, `<!-- bigthoughts:style -->`, then `<!-- bigthoughts:notes -->`. No top-level prose is permitted between the outline and these markers in v1. Read structural markers only outside Markdown code/HTML blocks; within Notes, recognize a note owner heading only at top level, outside fenced code, block quotes, lists and HTML blocks. Use the parsed Markdown block context for Notes; don't rescan note text with a regex. To quote reserved marker spelling literally, put it in backticks or a fence. Blank lines between sections are recommended.

| Syntax | Meaning |
|---|---|
| `# River plan <!-- node: {"id":"river"} -->` | Root title plus metadata. The suffix is a reserved comment with one strict JSON object. |
| `- **Outfalls** <!-- node: {"id":"outfalls","side":"left"} -->` | Ordered root-level child. Title is Markdown inline content. |
| `  - [x] Inspect <!-- node: {"id":"inspect"} -->` | Child of `outfalls`, completed. Marks and nesting are content, not style. |
| `[inspection](#inspect)` | Internal link to a topic ID. Works as a stable BigThoughts target after rename or move. Generic Markdown viewers might not generate matching anchors; don't force visible ID text into the outline. Ordinary `[link](https://…)` is an external link. |
| `[Survey log](estuary.media/survey-log.csv)` | Ordinary relative link to an attachment. Explicit activation opens it in the system default application, not in a BigThoughts preview. |
| `![Station 03](estuary.media/photos/station-03.webp)` | Embedded media in a note; `graphic` is the separate topic-illustration field. In title lines, use links or graphic metadata instead of inline images. |
| `"graphic":"estuary.media/tide.gif"` | Native canvas GIF. Hover plays with a pointer; tapping toggles playback on touch. Playback state isn't serialized. See [GIF playback](bigthoughts-platform.md#gif-playback-on-the-map). |
| `## Inspector log <!-- note: inspect -->` | Owner heading inside the Notes section. The heading is a readability label, not the title source. The Markdown body runs until the next matching owner heading or EOF. A normal `##` heading without a note marker stays in the body. |
| Fence language `bigthoughts-links` | Optional Links section payload, one JSON object per nonblank line, preserving record order. |
| Fence language `bigthoughts-style` | Optional Style section payload, one strict JSON object. No executable expressions. |

The root and bullets have a canonical `id` in the trailing comment. IDs match `[a-z][a-z0-9_-]{0,63}`, are unique in one document, and aren't changed by renaming/moving a topic. For unannotated lines authored by hand, preview with ephemeral identities; assign stable, collision-safe IDs on the first explicit save that normalizes them. Don't invent links to a temporary ID or silently repair explicit duplicates. New maps use short readable slugs with suffixes as needed; imported UUIDs map to IDs such as `t-<lower-case-uuid>` in a deterministic pass. Keep source offsets and diagnostics so a bad explicit ID or malformed section never destroys text.

## v1 fields

Keys not listed below are preserved, not executed. Require finite numbers and strict JSON with no duplicate keys. Encode a literal `--` inside a JSON comment (for example as `\u002d\u002d`) so it cannot terminate or invalidate the Markdown HTML comment. Do not put bulky data in node comments.

| Record | Known fields and behavior |
|---|---|
| Topic | `id` (canonical required), `side` (`left`/`right` for first-level branches), `pos` (`[x,y]` offset in document units relative to parent; root-relative for any detached topic), `pinned` (boolean), `kind` (`topic`, `floating`, `callout`), `folded` (boolean), `icon` (`lucide:<slug>` or local SVG path), `graphic` (adjacent media path), `link` (one safe URL or `#id`), `attachments` (optional ordered array of adjacent file paths; accept the former singular `attachment` draft field on read and normalize to `attachments` when writing), `style` (local overrides), and `task` (optional object). Order and parentage are the bullets; don't duplicate them in JSON. Floating/callout are layout roles; preserve their outline owner. |
| Task | Completion is the bullet marker; optional `task` fields are `priority` (1–5), `progress` (0–100 or `"rollup"`), `start`/`due` (ISO date or ISO date-time), `effort` (`{"value":2,"unit":"h"}`), `cost` (decimal string with optional `currency` code), and `resources` (array of names). A completed checkbox displays completed even if a separately stored numeric estimate is below 100; keep both without guessing. |
| Relationship | Required `from` and `to` are topic IDs; optional `label`, `stroke` (`solid`/`dashed`), `end` (`none`/`arrow`/`dot`), `start` (same), `color`, `route` (`curve`/`straight`/`elbow`) and `bend` (`[dx,dy]` relative to the endpoints' midpoint). Multiple edges between the same topics are allowed; optional `id` can distinguish them. Style defaults apply to omitted fields. |
| Style | `canvas` (`fill`, optional `pattern` or local `texture`), `layout` (`mode`, `auto`, `balanced`, `alignLevels`, `density`), `palette` (hex colors), `connectors` (`root`, `branch`, `callout` and `width`; optional color/alpha/anchor), `levels` (depth-keyed topic style objects), `rules` (ordered `{when,set}` objects). Save resolved preset *defaults* here so another installation doesn't need the custom preset. Don't flatten the computed style of each topic. |
| Topic geometry | Topic `fields.style.shape` and `fields.style.connector` override level defaults. `fields.connectorNote` labels the incoming tree edge; cross-links use their own `label`. A `kind: "callout"` child stores a parent-relative `pos` and defaults to a `triangle` connector filled with the callout color. Document title previews are derived at display time, not stored as replacement topic text. |
| Topic style | `shape`: `rectangle`, `rounded`, `pill`, `square`, `oval`, `circle`, `diamond`, `triangle`, `parallelogram`, `underline`, `none`, `square-bracket` or `curved-bracket`. `fill`, `stroke`, `textColor`, `font`, `fontSize`, `textWidth`, `imageWidth`, `align`, `hug`, `border`, and optional `fontScale`, `bold`, `italic`, `underline`, `strike` (rule patches). Omitted field = inherit; a hex alpha of `00` = deliberately transparent; `shape:"none"` = deliberately no shape. Use sRGB `#RRGGBB` or `#RRGGBBAA`; don't reuse ITMZ's possible ARGB notation. |

Rules are declarative JSON. Example: `{"when":{"field":"task.priority","op":"eq","value":1},"set":{"fill":"#F6D9BC","bold":true}}`. Support `all`/`any`/`not` composition, safe fields, equality, numeric comparisons and case-folded text contains. Start without regex or arbitrary script. A later rule wins only for fields it sets. Unknown predicates are disabled with a diagnostic, not executed. Retain source queries from unsupported ITMZ rules as import evidence, not as active native rules.

## Inline Markdown and notes

Use CommonMark inline parsing for titles and notes. Add GFM-style strikethrough and task markers, and a math tokenizer layered outside code spans/fences and escaped characters. Titles support emphasis/strong, strike, inline code, links, Unicode, and inline math such as `$h_{max}-h_{min}$`. Notes also allow normal Markdown paragraphs, headings, block quotes, lists, fenced code, tables, images and standalone `$$`-delimited display math. For inline math, use unescaped single `$` delimiters on the same line, non-whitespace immediately inside both ends and no digit immediately after the closing delimiter. Use `\$` for a literal dollar. Don't interpret markup inside backticks. Parse a bounded LaTeX math subset; unknown commands display the source and produce a nonblocking diagnostic, never shell out to TeX. Inline HTML is inert except for format comments; unsupported markup stays as text/source, not executable content.

## Import/export and editing expectations

- **Markdown from elsewhere:** Plain `.md` without the marker can open in the generic text viewer or be explicitly imported from a heading/list outline. Do not treat an arbitrary Markdown document as an invalid BigThoughts file or inject a marker just by opening it.
- **LLM/editor use:** To add a child, insert a bullet with two more spaces than its parent and assign a unique readable ID; to attach notes, write an ownership heading using that ID; to add a cross-link, append a JSON record under Links. Rearranging a branch moves the contiguous nested block. Don't invent `pos` values for automatically laid-out nodes or emit opaque per-node state. An external save reloads a clean document; when locally dirty, show diff/reload/keep choices rather than overwriting either side.
- **Read/write fidelity:** Retain source spans, unknown fields and comments on untouched lines. Ordinary semantic edits should generate localized diffs. Canonical reformat is explicit. Missing media or dangling topic references are nonfatal and shown with a recoverable diagnostic. Duplicate IDs, impossible indentation, malformed JSON and unsupported versions should not trigger destructive saves; keep the source view editable. Preserve original ITMZ evidence separately from normalized native data when compatibility fidelity matters.
