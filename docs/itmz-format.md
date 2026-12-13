# iThoughts `.itmz`: observed on-disk format

This is a sample-backed description, not a complete specification. Evidence comes from five unencrypted reference maps, the packaged Windows Welcome map extracted by the app at runtime, and a Windows 6.6 Save As. The format version is separate from the product version: four reference files use map XML **4.0**, one uses legacy XML **2.0** inside a plist, and contemporary styles have their own version **2**.

## ZIP package

All five reference files passed ZIP CRC verification. Paths are internal and case-preserving. Inspect the entries rather than guessing the variant from the `.itmz` suffix or ZIP timestamps (some of the sample ZIP dates are implausible).

| Entry | Role in observed files |
|---|---|
| `mapdata.xml` | v4 document: topic tree, relationships, and sometimes groups. UTF-8 with or without BOM and XML declaration. |
| `style.xml` | v4 map appearance: layout, canvas, connectors, colors and per-level defaults. Separate from topic content. |
| `assets/<attachment-id>/<name>` | Topic attachments. PNG and JPEG observed here; byte-for-byte media preserved in the PESTLE Save As. |
| `notes/<topic-uuid>/<name>` | Note attachments in the bundled Welcome map. Markdown inside `note` refers to filenames in this directory; examples include SVG, DOCX and PNG. |
| `preview.png` | Rendered thumbnail available without laying out the map. Present in the five references, but absent in the bundled Welcome map. Not the editable source. |
| `manifest.plist` | App ID/version, generation date, host/system metadata, map revision, and topic/note/word counts. The counts are summary metadata; parse the tree itself. |
| `preferences.plist` | Map behavior such as `HideCallouts`, `HideCompletedTasks`, `SnapToTopic`, when present. The Meeting reference has no such member. |
| `display_state.plist` | `zoom` (ratio; `1.0` = 100%), `visibleRect` such as `{{-729.28,-472.88},{1646.30,925.23}}`, optional `selected` topic UUID or empty string. Keep viewport state distinct from map geometry. |
| `map.itm` | Legacy alternative to the v4 XML and sidecar plists. See below. |

The supplied ZIPs used Deflate. ZIP member order varies by writer; use names, not offsets or order. The plists observed as package members are XML property lists.

## Map data v4

A small illustrative fragment (UUIDs and content invented):

```xml
<iThoughts version="4.0" app="com.toketaware.ithoughts.windows" app-version="6.6.0.0">
  <topics>
    <topic uuid="00000000-0000-4000-8000-000000000001" position="{0.00,0.00}" text="Central Idea">
      <topic uuid="00000000-0000-4000-8000-000000000002" position="{186,-56}"
             text="Collect examples" icon1="alert" folded="0" />
    </topic>
  </topics>
</iThoughts>
```

- **Hierarchy and identity.** Child `<topic>` elements are nested directly under their parent, not in a `<children>` wrapper. Preserve sibling order. Each sample had one outer topic, even when it also contained floating material. Topics, relationship endpoints and groups use UUID references. UUIDs appear in both upper and lower case; compare parsed UUIDs or normalized keys, but preserve spelling when writing and resolving ZIP paths. The root’s `app`, `app-version`, `author`, `modified` and `system-version` identify the producing app/session, not the schema.
- **Geometry and layout.** Topic `position` is a brace-delimited pair of decimals, with optional spaces and negative values. Nested coordinates are consistent with offsets relative to the parent in the PESTLE map: Political is at `{186,-168}` and its three children use y offsets `-56`, `0`, `56`; they render around Political, not around the root. Preserve offsets separately from computed bounds and let layout/style decide how to arrange auto-aligned branches. `text-width` and `image-width` are independent size hints observed in other maps. Distinguish `folded`, `floating`, `callout` and `boundary` from actual parentage. Flags can be omitted or explicitly `0`/`1`. In the 6.6 Save As, Windows emitted zeros for many previously absent flags.
- **Text and notes.** `text` is optional (image-only topics exist). Use an XML parser: the PESTLE root label contains `&#10;` (a newline), and Japanese/emoji content is valid Unicode. Some `text` strings contain Markdown syntax, including emphasis and links. Welcome stores Markdown in a `note` attribute, including reference links such as `[1]: xcc.svg`, image syntax and inline HTML such as `<u>`/`<del>`. Welcome also uses `link` on topics. Keep raw text for round-trip; rendering is a separate concern.
- **Appearance and assets.** Topics may override `shape`, `color`, `text-color`, `text-size`, `text-font`, `text-alignment`, `icon1` and other settings. `att-id` and `att-name` together resolve e.g. `assets/<id>/image.png`; keep the asset ID independent of the topic UUID. One Welcome topic has an `att-id` but no `att-name`; tolerate incomplete references. Shape codes are not mapped here. Observed icon identifiers include plain strings (`alert`, `question`, `view`) and an imported marker identifier (`!26!urn:mindjet:Marker4`); preserve both forms. Observed colors include `D6D6D6` and `FF0000` (unprefixed RGB) and `#FF000000` / `#FF007FFF` (hash-prefixed values consistent with ARGB). Do not require one color spelling or presume the eight-digit form is CSS RGBA.
- **Relationships are separate from hierarchy.** `<relationships>` can be omitted, empty, or contain `<relationship>` items. In the German sample, two type `0` records carry `uuid`, `end1-uuid`, `end2-uuid`, `end1-style="0"`, `end2-style="1"`, `b-offset`, `center-text` and `color`. They render as curved red arrows with labels. `b-offset` varies with curve geometry; its exact reference point is unverified. Welcome also uses types `1` and `2`; keep these distinct without assuming a complete enum.
- **Grouping and tasks.** Welcome has `<groups>` with a `type="-1"` empty record and a styled `type="0"` group referencing topic IDs as `member0`, `member1`. One topic has `summary1`/`summary2` UUIDs. Tasks are topic attributes, including `task-priority`, `task-progress`, `task-start`, `task-due`, `task-effort`, `cost-type`, `cost`, `resources`. Observed progress values include `25`, `50`, `101`; effort includes `3.00h` and `-1.00h`. Preserve sentinel-looking values rather than clamping or assigning unverified meanings.

**Style:** The `<style version="2">` element can hold `mapLayout`, `mapViewStyle`, `radialLayout`, `layoutDensity`, `autoAlign`, `canvasStyle`, `topicHugging`, line/connector settings (`level1LinkStyle`, `levelNLinkStyle`, `linkThickness`), and inheritance/rainbow settings. Children include `<level n="…">` defaults for topic shape and font, sometimes `<canvas>` and `<conditionalFormats>`. Observed font strings contain pipe-separated components, e.g. `Helvetica | Helvetica |  | `; preserve unknown components. Style levels are numbered, not necessarily in display order. The reference XML contains an empty `<conditionalFormats />`. A controlled Windows 6.6 save populated it with `<conditionalFormat query="priority=2" fontSizeMultiplier="150" fontTraits="1" />` when a 1.5× Bold rule was added.

## Legacy package

The Japanese bookmark sample contains `map.itm`, two assets and a preview. `map.itm` is an Apple XML **plist dictionary**, not a topic XML document. Its string value `MapData` contains a second XML document rooted at `<iThoughtsRelative version="2.0" … appver="3.3">`. `MapStyle` is also XML inside a string. The outer plist contains older settings, revision/generation data, and fields including `MapLayout`, `MapViewStyle`, `CanvasStyle`, `Rainbow`, `HideCompletedTasks`.

The nested tree has 113 topics. Legacy attributes include `uuid`, `refid`, standalone `x` and `y`, `txt`, `note`, `topcol`, `fnt`, `shape`, `link`, `attID`, `attName`, and compact date strings. `txtPLIST` and `notePLIST` carry Base64-encoded binary plists; the decoded topic example has the `bplist00` signature and an `NSKeyedArchiver` attributed-string object graph. For an initial reader, use `txt`/`note` as fallback and preserve the archived forms without instantiating Objective-C objects. One Japanese asset name displays as mojibake in ZIP tools while `attName` in XML is readable Unicode: that entry lacks the ZIP UTF-8 flag. Match by directory ID and verify original filename bytes before applying any recovery; do not re-encode every member indiscriminately. Windows 6.6 opened the legacy file with a warning that conversion might lose information and edits would make it unreadable to app versions prior to v4.

## Sample corpus

| Reference (filename prefix) | Producer | Topics | Assets / distinguishing evidence |
|---|---|---:|---|
| `7pMtUUNn` Meeting Agenda | Windows 6.2.0.0 | 29 | Six images, nine `icon1` topics, three priority values; no preferences member. |
| `UXke7D42` PESTLE | iOS 7.25 | 25 | Six images, 18 icon topics, saved selection; round-trip source. |
| `9n3VMi0D` Queen Elizabeth II | iThoughtsX MAS 5.30 | 129 | One large JPEG, mixed formatting and folded sections. |
| `Op9qIk9i` German research | iOS 5.9 | 6 | Four JPEGs, two labeled relationships, one floating topic, image-only labels. |
| `HFhPDkxt` Japanese bookmarks | iThoughtsX MAS 3.3 (`MapData`) | 113 | Legacy `map.itm`, two JPEGs, rich text/notes and a non-ASCII ZIP member. |
| Bundled Welcome (runtime sample) | iThoughtsX 5.22 | 172 | 23 relationships, groups, Markdown note assets and fuller task examples. Not a sixth file in `Reference`. |

## Windows Save As experiment

Opened a copy of the archived iOS PESTLE template and used File > Save As in Windows 6.6 without deliberately changing the map content. Compared the ZIP members and parsed trees; reopened the archived saved fixture in Windows. Only `mapdata.xml` author and `manifest.plist` hostname have been redacted in the preserved fixture; they are not the original writer metadata.

- All **25 topic UUIDs and labels**, nesting/sibling order, and all **six attachment paths and payload hashes** were preserved.
- Windows re-emitted the topic attributes, added explicit flags, and omitted the previously empty `<relationships>` section. All position strings were reserialized to two decimal places; **24 of 25 pairs also changed numerically**, e.g. Political `{186,-168}` → `{187.52,-168.00}`. A round trip is not a proof of identical positioning.
- Style was rewritten, including `rainbowStartColor="007FFF"` → `"#FF007FFF"`. The preview was regenerated; the manifest recorded the Windows producer and a new revision. The viewport changed (stored zoom `0.693071…` → `1.0`), while selected topic UUID was retained.

## Compatibility priorities

Start with read-only import: identify the ZIP variant, load the ordered XML tree, index UUIDs, resolve attachments without extracting arbitrary paths, and preserve unknown attributes and members. Decode view state and styles independently. Test on all five references; do not infer a closed schema from one writer’s output. Read plists as data, never instantiate archived classes, and do not open or execute attachments or follow links while parsing. Bound archive sizes and reject unsafe member paths if extraction is required.

Not yet characterized: password-protected files, unopened standalone format variants, full task/shape/style enums, invalid or partial archive recovery, conditional-rule encoding beyond the tested fields, or layout parity with native Windows/macOS. A writer should be tested against original applications before it claims lossless compatibility.
