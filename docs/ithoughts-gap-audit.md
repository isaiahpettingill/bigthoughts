# iThoughts feature audit — BigThoughts ff82a19

**Follow-up.** This is the pre-implementation baseline, not the current backlog. After the changes described in the [README](../README.md), a second local test imported, saved as BTS, and reopened all five maps. All 302 topic records, 103 multiline titles, 19 graphics (byte-checked), 32 topic link fields, six notes, two relationships and seven image-width fields survived. All 27 icon assignments are represented; six unknown markers use a bookmark fallback with the original identifier retained. This tests native round trips, not re-export fidelity in iThoughts. Remaining limitations include unknown ITMZ style enums, legacy attributed strings, independent layout collision handling, exact task semantics, arbitrary system fonts, continuous rich-text editing, and print setup delegated to the desktop PDF viewer.

**Scope.** Compared the pushed desktop code with the archived iThoughts Windows 6.6 walkthrough, menu captures, conditional-format test, supplied maps, Mac 9.4 menu/inspector resources and iPad screenshots. I ran the current importer against the five original maps in a separate local harness. No reference documents or artwork are included here. A menu establishes that a command exists, not how every gesture or export behaves. Mac and iPad observations are not Windows runtime tests. This is a workflow assessment, not a percentage of parity.

## What already works

Keyboard-first creation and editing, undo/redo, folding and depth views, branch focus, multi-selection, branch clipboard operations, an editable outline, two-sided horizontal balancing, independent level alignment, pinned topics, per-topic and per-level shapes, tree connector styles and labels, movable callouts, Markdown documents, basic tasks, image and attachment packaging, and incremental presentation are present. Keep the current Enter conventions and configurable shortcuts. Do not replace the existing UI to close these gaps.

## Import evidence

Compared source XML (including XML inside the legacy plist) to the in-memory result of [itmz::read](../src/itmz.rs). Counts refer to topic records, not necessarily visible nodes. This checks conversion, not visual equivalence.

| Map | Topics in → out | What matters |
|---|---:|---|
| Meeting | 29 → 29 | Six graphics and three task records came through; all nine icon assignments were absent. |
| PESTLE | 25 → 25 | Six graphics came through; none of 18 icon assignments came through. One multiline title was flattened. |
| Queen Elizabeth II | 129 → 129 | All 100 multiline titles became single-line. The central image came through, but not its effective width. |
| German research | 6 → 6 | Four graphics and two relationships came through. Two multiline titles were flattened. Both source arrows specify a bend and type; the renderer uses a fixed curve. |
| Japanese legacy bookmarks | 113 → 113 | Six notes, two graphics and 32 link fields came through. No topic-link action exposes those fields. Legacy rich text was not decoded. |

**Result: 302/302 topic records, 0/103 multiline titles retained as multiline, 0/27 icon assignments.** Seven `image-width` attributes landed in `fields.style.imageWidth`, while [image sizing](../src/canvas.rs) reads `fields.imageWidth`. Imported text widths, connector color/opacity and relationship bends are examples of data present but not used. Map-level style parsing handles only a few attributes; level styles, conditional rules and original overall layout are not reconstructed. The generic import warning doesn't identify affected topics. See also [format evidence](itmz-format.md).

## Highest-impact gaps, in recommended order

| Priority | Workflow | Current behavior and next acceptance test |
|---|---|---|
| 1 | **Preserve existing maps** | Preserve line breaks, reconcile width fields, translate known icons using original equivalents and retain unknown IDs. Add specific loss warnings. Save the five imports to BTS, reopen and verify counts, line breaks, links, media, layout and style fields. Never rewrite the originals. |
| 2 | **Restructure without rebuilding branches** | [Branch operations](../src/app/branches.rs) support reorder, indent and outdent. Dragging generally pins or reorders main branches; it does not reparent onto an arbitrary topic. Add insert-parent, drag-to-reparent with an unambiguous drop target, delete-topic-but-keep-children, sort and auto-number. Verify order, IDs, notes and incoming links through undo and redo. |
| 3 | **Boundaries, groups and summaries** | No enclosing boundary, persistent multi-topic group or bracket spanning siblings with its own summary topic. A bracket-shaped node isn't a summary. Select three siblings, add a labeled summary, fold one, insert another and move the group; verify geometry, membership, save and export. |
| 4 | **Edit relationships and follow links** | Tree connectors are customizable. Independent cross-links can be created and labeled but lack direct selection, deletion, reversal, routing handles, endpoint markers and a full style editor. Imported topic URLs are distinct from Markdown links. Make topic links open explicitly, reveal folded internal targets, and provide back/forward navigation. Check desktop and Android separately: [HTTP opening](../src/app.rs) is desktop-only. |
| 5 | **Control layout by subtree** | [Arrangement](../src/app/arrangement.rs) supports sides, balance, columns, order and pins. Missing horizontal up/down, vertical, top-down/org chart, fishbone, true outline layout and branch-local layout choices. Also missing compact spacing, curvature, hugging, and distinct full/partial/manual reflow. Test one top-down branch within a horizontal map without moving pinned neighbors. |
| 6 | **Find, filter and conditionally style** | [Find](../src/app/commands.rs) searches titles, notes and metadata. No replace, structured query filters, hide-completed/callouts/adornments or ordered conditional-format rules. Share a query evaluator across filters and rules. Reproduce the Windows `priority=2` test: preview matches, make them bold at 1.5×, then remove the rule without overwriting explicit styles. |
| 7 | **Manage projects** | [Tasks](../src/app/tasks.rs) provide checkboxes, priority, progress, due date and resources. Add start date, effort with units, cost/currency, parent rollups and on-map progress/priority badges. Imported start/cost fields aren't editable. Verify child completion updates rollups without changing unrelated tasks. |
| 8 | **Read and format dense maps** | Add independent text-width handles, alignment, font family, highlight, super/subscript, multiple icon slots, image cropping, theme previews, reusable map styles, textures, wireframe and configurable rainbow modes. [Document math](../src/app/writer.rs) is typeset; canvas title math is styled text. Live editing remains block-based, not one continuous rich-text selection. [Outline](../src/app/outline.rs) lists every row without fold controls or branch-color guides; document-derived headings can be blank there. |
| 9 | **Present and deliver** | Current presentations reveal topics or branches in order. Missing authored slides and saved paths, fit-selection, print/page setup, selected-branch export, password-protected documents and ITMZ export. [Visual exports](../src/export.rs) share tree geometry but simplify independent arrows, rich text and adornments. Compare the same map on canvas, PDF and SVG before expanding format coverage. |

## Suggested first milestone

Fix import losses and add topic-link actions, then ship structural editing and summary brackets. These are the gaps that either discard information or force users to reconstruct work. Use synthetic fixtures for CI and keep the five supplied originals outside version control. Defer new themes and platform integrations until the underlying content survives an edit/save/reopen cycle.
