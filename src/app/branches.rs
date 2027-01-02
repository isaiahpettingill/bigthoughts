use super::placement::{match_side, parent};
use super::*;
use crate::document::Topic;
use std::ops::Range;

pub(super) struct Clip {
    text: String,
    forest: Document,
    source: Option<crate::workspace::MediaSource>,
    page: String,
    project: Value,
}
pub(super) fn roots(d: &Document, main: usize, extra: &HashSet<String>) -> Vec<Range<usize>> {
    let mut ranges = Vec::new();
    let mut i = 1;
    while i < d.topics.len() {
        if main == i || extra.contains(d.topics[i].id()) {
            let end = d.branch_end(i);
            ranges.push(i..end);
            i = end;
        } else {
            i += 1;
        }
    }
    ranges
}
pub(super) fn tree_text(forest: &Document) -> String {
    let mut text = String::new();
    let mut guides: Vec<&str> = Vec::new();
    for (i, topic) in forest.topics.iter().enumerate() {
        if i != 0 {
            text.push('\n');
        }
        guides.truncate(topic.depth.saturating_sub(1));
        if topic.depth > 0 {
            let more = forest
                .topics
                .get(forest.branch_end(i))
                .is_some_and(|next| next.depth == topic.depth);
            text.extend(guides.iter().copied());
            text.push_str(if more { "├── " } else { "└── " });
            guides.push(if more { "│   " } else { "    " });
        }
        let mut lines = topic.title.split('\n');
        text.push_str(lines.next().unwrap());
        for line in lines {
            text.push('\n');
            text.extend(guides.iter().copied());
            text.push_str(line);
        }
    }
    text.replace("\r\n", "\n")
}

fn capture(d: &Document, ranges: &[Range<usize>]) -> Clip {
    let mut forest = Document::default();
    let mut ids = HashSet::new();
    for range in ranges {
        for topic in &d.topics[range.clone()] {
            let mut t = topic.clone();
            t.depth -= d.topics[range.start].depth;
            ids.insert(topic.id());
            forest.topics.push(t);
        }
    }
    forest.notes = d
        .notes
        .iter()
        .filter(|n| ids.contains(n.id.as_str()))
        .cloned()
        .collect();
    forest.links = d
        .links
        .iter()
        .filter(|l| {
            ["from", "to"]
                .iter()
                .all(|&k| l[k].as_str().is_some_and(|s| ids.contains(s)))
        })
        .cloned()
        .collect();
    Clip {
        text: tree_text(&forest),
        forest,
        source: None,
        page: String::new(),
        project: Value::Null,
    }
}
fn insert(
    d: &mut Document,
    mut forest: Document,
    at: usize,
    depth: usize,
    destinations: Option<(&str, &str, bool)>,
) {
    let mut ids = HashMap::new();
    for t in &mut forest.topics {
        let new = format!("n{:016x}", getrandom::u64().expect("topic id"));
        ids.insert(t.id().to_string(), new.clone());
        t.fields.insert("id".into(), json!(new));
        // Copies get new automatic colors; explicit style overrides travel with them.
        t.fields.remove("branchOrder");
        t.fields.remove("nextBranchOrder");
        if t.depth == 0 {
            for k in [
                "pos",
                "posSide",
                "pinned",
                "frozen",
                "side",
                "sideLocked",
                "reverseSide",
            ] {
                t.fields.remove(k);
            }
        }
        t.depth += depth;
    }
    let mut groups = HashMap::new();
    for t in &mut forest.topics {
        if let Some(group) = t.string("group") {
            let fresh = groups
                .entry(group.to_owned())
                .or_insert_with(|| format!("g{:016x}", getrandom::u64().expect("group id")));
            t.fields.insert("group".into(), json!(fresh));
        }
        if let Some(link) = t
            .string("link")
            .and_then(|s| s.strip_prefix('#'))
            .and_then(|id| ids.get(id))
        {
            t.fields.insert("link".into(), json!(format!("#{link}")));
        }
        if let Some((source_page, dest_page, same_project)) = destinations
            && let Some(jumps) = t.fields.get_mut("jumpLinks").and_then(Value::as_array_mut)
        {
            jumps.retain_mut(|jump| {
                if jump["page"] == source_page
                    && let Some(id) = jump["topic"].as_str().and_then(|id| ids.get(id))
                {
                    jump["page"] = json!(dest_page);
                    jump["topic"] = json!(id);
                    true
                } else {
                    same_project
                }
            });
        }
        if let Some(members) = t.fields.get_mut("members").and_then(Value::as_array_mut) {
            for item in members {
                if let Some(id) = item.as_str().and_then(|k| ids.get(k)) {
                    *item = json!(id);
                }
            }
        }
    }
    for mut n in forest.notes {
        if let Some(id) = ids.get(&n.id) {
            n.id = id.clone();
            d.notes.push(n);
        }
    }
    for mut l in forest.links {
        l["id"] = json!(format!("r{:016x}", getrandom::u64().expect("link id")));
        for k in ["from", "to"] {
            l[k] = json!(ids[l[k].as_str().unwrap()]);
        }
        d.links.push(l);
    }
    d.topics.splice(at..at, forest.topics);
    if depth == 1 {
        d.pin_branch_colors();
    }
}
// Recover the hierarchy even after a trip through a plain-text editor.
fn tree_line(mut line: &str) -> Option<(usize, &str)> {
    let mut depth = 1;
    while let Some(rest) = line
        .strip_prefix("│   ")
        .or_else(|| line.strip_prefix("    "))
    {
        depth += 1;
        line = rest;
    }
    let title = line
        .strip_prefix("├── ")
        .or_else(|| line.strip_prefix("└── "))?;
    Some((depth, title))
}

fn outline(text: &str) -> Document {
    let mut d = Document::default();
    let mut last = 0;
    for line in text.lines().filter(|l| !l.trim().is_empty()).take(10000) {
        let (indent, line) = tree_line(line).unwrap_or_else(|| {
            let indent = line
                .chars()
                .take_while(|c| c.is_whitespace())
                .map(|c| if c == '\t' { 2 } else { 1 })
                .sum::<usize>()
                / 2;
            (indent, line)
        });
        let depth = indent.min(last).min(120);
        last = depth + 1;
        let title = line.trim();
        let title = title
            .strip_prefix("- ")
            .or_else(|| title.strip_prefix("* "))
            .unwrap_or(title);
        d.topics.push(Topic {
            depth,
            title: title.into(),
            checked: None,
            fields: serde_json::Map::from_iter([("id".into(), json!(d.topics.len().to_string()))]),
        });
    }
    d
}
fn previous(d: &Document, i: usize) -> Option<usize> {
    (0..i)
        .rev()
        .find(|&j| d.topics[j].depth <= d.topics[i].depth)
        .filter(|&j| d.topics[j].depth == d.topics[i].depth)
}
fn rearrange(d: &mut Document, i: usize, cmd: &str) -> Option<usize> {
    if i == 0 {
        return None;
    }
    let end = d.branch_end(i);
    let len = end - i;
    match cmd {
        "Move up in list" => {
            let j = previous(d, i)?;
            d.topics[j..end].rotate_right(len);
            Some(j)
        }
        "Move down in list" => {
            if d.topics.get(end)?.depth != d.topics[i].depth {
                return None;
            }
            let next = d.branch_end(end);
            d.topics[i..next].rotate_left(len);
            Some(next - len)
        }
        "Indent" => {
            let j = previous(d, i)?;
            if d.topics[i..end].iter().any(|t| t.depth >= 127) {
                return None;
            }
            d.topics[j].fields.remove("folded");
            for t in &mut d.topics[i..end] {
                t.depth += 1;
            }
            Some(i)
        }
        "Outdent" => {
            let p = parent(d, i);
            if p == 0 {
                return None;
            }
            let next = d.branch_end(p);
            for t in &mut d.topics[i..end] {
                t.depth -= 1;
            }
            d.topics[i..next].rotate_left(len);
            Some(next - len)
        }
        _ => None,
    }
}
// Inspector controls read from the primary topic. Propagate just the changed
// keys, not its unrelated style overrides or task metadata.
pub(super) fn patch_properties(
    t: &mut Topic,
    field: &str,
    before: &serde_json::Map<String, Value>,
    after: &serde_json::Map<String, Value>,
) {
    let value = t.fields.entry(field).or_insert_with(|| json!({}));
    if let Some(map) = value.as_object_mut() {
        for k in before.keys().filter(|k| !after.contains_key(*k)) {
            map.remove(k);
        }
        for (k, v) in after {
            if before.get(k) != Some(v) {
                map.insert(k.clone(), v.clone());
            }
        }
        if map.is_empty() {
            t.fields.remove(field);
        }
    }
}

fn rearrange_selection(
    d: &mut Document,
    main: usize,
    extra: &HashSet<String>,
    cmd: &str,
) -> Option<usize> {
    if extra.is_empty() {
        return rearrange(d, main, cmd);
    }
    let id = d.topics[main].id().to_owned();
    let mut ranges = roots(d, main, extra);
    // Never invalidate an unprocessed index. A block already against the
    // edge must not rotate its selected siblings through each other.
    if matches!(cmd, "Move down in list" | "Outdent") {
        ranges.reverse();
    }
    let mut moved = false;
    for r in ranges {
        let neighbor = match cmd {
            "Move up in list" | "Indent" => previous(d, r.start),
            "Move down in list" => Some(r.end),
            _ => None,
        };
        if neighbor
            .and_then(|j| d.topics.get(j))
            .is_some_and(|t| t.id() == id || extra.contains(t.id()))
        {
            continue;
        }
        moved |= rearrange(d, r.start, cmd).is_some();
    }
    if moved {
        d.topics.iter().position(|t| t.id() == id)
    } else {
        None
    }
}

fn extend_selection(
    d: &Document,
    active: &mut usize,
    extra: &mut HashSet<String>,
    index: usize,
    range: bool,
    toggle: bool,
    visible: impl Iterator<Item = usize>,
) {
    let depth = d.topics[index].depth;
    if range && d.topics[*active].depth == depth {
        // Keep the anchor fixed so another Shift-click can shrink the range.
        if !toggle {
            extra.clear();
        }
        let span = index.min(*active)..=index.max(*active);
        for j in
            visible.filter(|&j| span.contains(&j) && j != *active && d.topics[j].depth == depth)
        {
            extra.insert(d.topics[j].id().to_owned());
        }
    } else if toggle {
        if index == *active {
            if let Some(j) = d.topics.iter().position(|t| extra.contains(t.id())) {
                extra.remove(d.topics[j].id());
                *active = j;
            }
        } else if !extra.remove(d.topics[index].id()) {
            extra.insert(d.topics[*active].id().to_owned());
            *active = index;
        }
    } else {
        extra.clear();
        *active = index;
    }
}

impl BigThoughts {
    pub(super) fn is_selected(&self, i: usize) -> bool {
        i == self.selected || self.extra.contains(self.work.doc.topics[i].id())
    }
    pub(super) fn selected_indices(&self) -> Vec<usize> {
        if self.extra.is_empty() {
            return vec![self.selected];
        }
        (0..self.work.doc.topics.len())
            .filter(|&i| self.is_selected(i))
            .collect()
    }
    pub(super) fn snapshot_selection(&mut self) {
        let extra = std::mem::take(&mut self.extra);
        self.snapshot();
        self.extra = extra;
    }
    pub(super) fn edit_selected(&mut self, mut edit: impl FnMut(&mut Topic)) {
        let indices = self.selected_indices();
        self.snapshot_selection();
        for i in indices {
            edit(&mut self.work.doc.topics[i]);
        }
    }
    pub(super) fn click_topic(
        &mut self,
        i: usize,
        mods: egui::Modifiers,
        visible: impl Iterator<Item = usize>,
    ) {
        let toggle = mods.command || mods.ctrl;
        if self.link_from.is_some() || !(mods.shift || toggle) {
            self.select(i);
            return;
        }
        self.commit();
        self.connector_focus = false;
        extend_selection(
            &self.work.doc,
            &mut self.selected,
            &mut self.extra,
            i,
            mods.shift,
            toggle,
            visible,
        );
    }
    pub(super) fn focus_id(&self) -> Option<String> {
        (self.focus != 0).then(|| self.work.doc.topics[self.focus].id().to_owned())
    }
    // Structural edits can change indices. Stay in the focused branch
    // whenever it still contains the selection.
    pub(super) fn retain_focus(&mut self, id: Option<String>) {
        let doc = &self.work.doc;
        self.focus = id
            .and_then(|id| doc.topics.iter().position(|t| t.id() == id))
            .filter(|&i| (i..doc.branch_end(i)).contains(&self.selected))
            .unwrap_or(0);
        self.reveal = false;
    }
    pub(super) fn restructure(&mut self, cmd: &str) {
        let mut doc = self.work.doc.clone();
        let first_tier = self
            .selected_indices()
            .iter()
            .any(|&i| doc.topics[i].depth == 1);
        doc.pin_branch_colors();
        if let Some(i) = rearrange_selection(&mut doc, self.selected, &self.extra, cmd) {
            if cmd == "Outdent" {
                doc.pin_branch_colors();
            }
            let focus = self.focus_id();
            self.snapshot_selection();
            self.work.doc = doc;
            self.selected = i;
            self.retain_focus(focus);
            self.balance_after_move(first_tier);
        }
    }
    pub(super) fn remove_selected(&mut self) {
        let ranges = roots(&self.work.doc, self.selected, &self.extra);
        if ranges.is_empty() {
            return;
        }
        let focus = self.focus_id();
        let keep = self
            .layout_cache
            .as_ref()
            .and_then(|(_, layout)| layout.nodes.iter().rev().find(|n| n.i < ranges[0].start))
            .map_or(ranges[0].start - 1, |n| n.i);
        self.snapshot();
        let d = &mut self.work.doc;
        let mut removed = HashSet::new();
        for range in ranges.into_iter().rev() {
            for t in d.topics.drain(range) {
                removed.insert(t.id().to_string());
            }
        }
        d.notes.retain(|n| !removed.contains(&n.id));
        d.links.retain(|l| {
            !["from", "to"]
                .iter()
                .any(|&k| l[k].as_str().is_some_and(|s| removed.contains(s)))
        });
        self.selected = keep;
        self.retain_focus(focus);
    }
    pub(super) fn copy_branches(&mut self, ctx: &egui::Context, cmd: &str) {
        let d = &self.work.doc;
        let mut ranges = roots(d, self.selected, &self.extra);
        if cmd == "Copy" && (self.selected == 0 || self.extra.contains(d.topics[0].id())) {
            ranges.clear();
            ranges.push(0..d.topics.len());
        }
        if ranges.is_empty() {
            return;
        }
        if cmd == "Duplicate" {
            let at = ranges.first().unwrap().end;
            self.snapshot();
            let mut duplicates = HashSet::new();
            for range in ranges.into_iter().rev() {
                let depth = self.work.doc.topics[range.start].depth;
                let at = range.end;
                let clip = capture(&self.work.doc, &[range]);
                let page = self.work.pages.id();
                insert(
                    &mut self.work.doc,
                    clip.forest,
                    at,
                    depth,
                    Some((page, page, true)),
                );
                duplicates.insert(self.work.doc.topics[at].id().to_owned());
            }
            duplicates.remove(self.work.doc.topics[at].id());
            self.extra = duplicates;
            self.selected = at;
            self.reveal = true;
        } else {
            let mut clip = capture(d, &ranges);
            clip.source = Some(self.work.media_source());
            clip.page = self.work.pages.id().into();
            clip.project = self
                .work
                .manifest
                .as_ref()
                .map(|m| m["projectId"].clone())
                .unwrap_or_default();
            let _ = super::clip_packet::publish(&self.work, &clip.text, &clip.forest);
            ctx.copy_text(clip.text.clone());
            self.clip = Some(clip);
            if cmd == "Cut" {
                self.remove_selected();
            }
        }
    }
    pub(super) fn paste_branches(&mut self, text: &str, placement: Placement) {
        let mut origin = None;
        let project = self
            .work
            .manifest
            .as_ref()
            .map(|p| p["projectId"].clone())
            .unwrap_or_default();
        let forest = if let Some(clip) = self.clip.as_ref().filter(|c| c.text == text) {
            if let Some(source) = &clip.source
                && let Err(error) =
                    super::clip_packet::copy_media(&clip.forest, &source.path, &self.work.path)
            {
                self.notice = Some(error);
                return;
            }
            origin = Some((
                clip.page.clone(),
                clip.source
                    .as_ref()
                    .is_some_and(|s| s.path == self.work.path)
                    || (!project.is_null() && project == clip.project),
            ));
            clip.forest.clone()
        } else if let Some(packet) = super::clip_packet::receive(text) {
            if let Err(error) =
                super::clip_packet::copy_media(&packet.doc, &packet.path, &self.work.path)
            {
                self.notice = Some(error);
                return;
            }
            origin = packet
                .doc
                .style
                .get("clipboardPage")
                .and_then(Value::as_str)
                .map(|page| {
                    (
                        page.to_owned(),
                        !project.is_null() && packet.doc.style["clipboardProject"] == project,
                    )
                });
            packet.doc
        } else {
            if text.len() > 16 * 1024 * 1024
                || text
                    .lines()
                    .filter(|s| !s.trim().is_empty())
                    .nth(10000)
                    .is_some()
            {
                self.notice = Some("Clipboard outline exceeds the paste limit".into());
                return;
            }
            outline(text)
        };
        let page = self.work.pages.id().to_owned();
        self.paste_forest_with_links(
            forest,
            placement,
            origin
                .as_ref()
                .map(|(from, same)| (from.as_str(), page.as_str(), *same)),
        );
    }
    pub(super) fn paste_forest(&mut self, forest: Document, placement: Placement) {
        self.paste_forest_with_links(forest, placement, None);
    }
    fn paste_forest_with_links(
        &mut self,
        mut forest: Document,
        placement: Placement,
        destinations: Option<(&str, &str, bool)>,
    ) {
        if forest.topics.is_empty() {
            return;
        }
        let target = self.selected;
        let graph = self
            .graph_root(target)
            .filter(|&root| root != target || !placement.sibling());
        let slot = if let Some(root) = graph {
            if forest.topics.iter().any(|t| t.graph() || t.collection()) {
                self.notice = Some("A graph cannot contain another graph or table".into());
                return;
            }
            self.prepare_graph_paste(root, &mut forest);
            Placement::Child.slot(&self.work.doc, root)
        } else {
            placement.slot(&self.work.doc, target)
        };
        if forest.topics.iter().any(|t| t.depth + slot.depth > 256) {
            self.notice = Some("Branch is too deep".into());
            return;
        }
        let sides = if graph.is_none() && target != 0 && placement.sibling() {
            let layout = self.map_layout(0);
            layout
                .nodes
                .iter()
                .find(|n| n.i == target && !n.vertical)
                .and_then(|n| Some((n.side, layout.nodes[n.parent?].side)))
        } else {
            None
        };
        let len = forest.topics.len();
        self.snapshot();
        let d = &mut self.work.doc;
        d.topics[slot.parent].fields.remove("folded");
        insert(d, forest, slot.at, slot.depth, destinations);
        if let Some((side, parent_side)) = sides {
            for t in d.topics[slot.at..slot.at + len]
                .iter_mut()
                .filter(|t| t.depth == slot.depth)
            {
                match_side(t, side, parent_side);
            }
        }
        if self.focus == target && slot.parent != target {
            self.focus = slot.parent;
        }
        self.selected = slot.at;
        self.link_from = None;
        self.reveal = true;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pasted_jump_links_follow_remapped_topic_ids_and_drop_out_of_document_targets() {
        let mut forest = outline("Source\n\tTarget");
        let target = forest.topics[1].id().to_owned();
        forest.topics[0].fields.insert(
            "jumpLinks".into(),
            json!([
                {"page":"source-page", "topic":target},
                {"page":"other-page", "topic":"not-copied"}
            ]),
        );
        let mut doc = outline("Root");
        insert(
            &mut doc,
            forest,
            1,
            1,
            Some(("source-page", "dest-page", false)),
        );
        assert_eq!(
            doc.topics[1].fields["jumpLinks"],
            json!([
                {"page":"dest-page", "topic":doc.topics[2].id()}
            ])
        );
    }
    #[test]
    fn paste_places_the_forest_as_children_or_after_the_target_subtree() {
        for (mode, depth) in [(Placement::Child, 2), (Placement::After, 1)] {
            let mut doc = outline("R\n\tTarget\n\t\tExisting\n\tFollowing");
            let slot = mode.slot(&doc, 1);
            assert_eq!(slot.depth, depth);
            insert(
                &mut doc,
                outline("Pasted\n\tChild\nAnother"),
                slot.at,
                slot.depth,
                None,
            );
            let titles: Vec<_> = doc
                .topics
                .iter()
                .map(|t| (t.title.as_str(), t.depth))
                .collect();
            assert_eq!(
                titles,
                [
                    ("R", 0),
                    ("Target", 1),
                    ("Existing", 2),
                    ("Pasted", depth),
                    ("Child", depth + 1),
                    ("Another", depth),
                    ("Following", 1)
                ]
            );
            assert_eq!(
                Placement::After.slot(&doc, 0),
                Placement::Child.slot(&doc, 0)
            );
        }
    }

    #[test]
    fn range_selection_skips_hidden_nodes_and_ctrl_toggles_either_member() {
        let d = outline("R\n\tA\n\t\tChild\n\tHidden\n\tB\n\tC");
        let mut primary = 5;
        let mut extra = HashSet::new();
        let visible = [0, 1, 2, 4, 5];
        extend_selection(
            &d,
            &mut primary,
            &mut extra,
            1,
            true,
            false,
            visible.into_iter(),
        );
        assert_eq!(roots(&d, primary, &extra), [1..3, 4..5, 5..6]);
        assert_eq!(extra.len(), 2);
        extend_selection(
            &d,
            &mut primary,
            &mut extra,
            4,
            true,
            false,
            visible.into_iter(),
        );
        assert_eq!(extra, HashSet::from(["4".to_owned()]));
        extend_selection(
            &d,
            &mut primary,
            &mut extra,
            2,
            false,
            true,
            visible.into_iter(),
        );
        assert_eq!(primary, 2);
        extend_selection(
            &d,
            &mut primary,
            &mut extra,
            4,
            false,
            true,
            visible.into_iter(),
        );
        extend_selection(
            &d,
            &mut primary,
            &mut extra,
            2,
            false,
            true,
            visible.into_iter(),
        );
        assert_eq!(primary, 5);
        assert!(extra.is_empty());
    }
    #[test]
    fn selection_edits_only_change_the_requested_properties() {
        let mut d = outline("R\n\tA\n\tB");
        let before = json!({"fill":"red","bold":false,"shape":"ellipse"});
        let after = json!({"fill":"red","bold":true});
        d.topics[2].fields.insert(
            "style".into(),
            json!({"fill":"blue","shape":"box","fontSize":18}),
        );
        patch_properties(
            &mut d.topics[2],
            "style",
            before.as_object().unwrap(),
            after.as_object().unwrap(),
        );
        assert_eq!(
            d.topics[2].fields["style"],
            json!({"fill":"blue","bold":true,"fontSize":18})
        );
    }

    #[test]
    fn keyboard_moves_preserve_selected_order_and_children() {
        let mut d = outline("R\n\tA\n\tB\n\t\tLeaf\n\tC\n\tD");
        let extra = HashSet::from(["4".to_owned()]);
        let commands = [
            "Move down in list",
            "Move down in list",
            "Move up in list",
            "Indent",
            "Outdent",
        ];
        let mut i = 2;
        for (cmd, expected) in commands.into_iter().zip([3, 3, 2, 2, 2]) {
            i = rearrange_selection(&mut d, i, &extra, cmd).unwrap_or(i);
            assert_eq!(i, expected);
            assert_eq!(d.topics[i].title, "B");
            assert_eq!(d.topics[i + 1].title, "Leaf");
            assert_eq!(d.topics[i + 2].title, "C");
            assert_eq!(d.topics[i].depth, d.topics[i + 2].depth);
            assert_eq!(d.topics[i].depth, if cmd == "Indent" { 2 } else { 1 });
        }
    }

    #[test]
    fn clipboard_tree_tracks_ancestor_siblings_and_selected_roots() {
        let d = outline("Map\n\tA\n\t\tB\n\t\t\tC\n\t\tD\n\t\t\tE\n\tF\n\t\tG");
        let clip = capture(&d, &[1..6, 6..8]);
        assert_eq!(clip.text, "A\n├── B\n│   └── C\n└── D\n    └── E\nF\n└── G");
        assert_eq!(tree_text(&outline(&clip.text)), clip.text);
        assert_eq!(capture(&d, &[3..4]).text, "C");
        let mut d = d;
        d.topics[2].title = "B\r\ncontinued".into();
        assert!(
            capture(&d, &[1..6])
                .text
                .contains("├── B\n│   continued\n│   └── C")
        );
    }

    #[test]
    fn reorder_preserves_children() {
        let mut d = outline("R\n\tA\n\t\tLeaf\n\tB\n\tC");
        assert_eq!(rearrange(&mut d, 1, "Move down in list"), Some(2));
        assert_eq!(d.topics[3].title, "Leaf");
        assert_eq!(rearrange(&mut d, 2, "Indent"), Some(2));
        assert_eq!(d.topics[3].depth, 3);
        assert_eq!(rearrange(&mut d, 2, "Outdent"), Some(2));
        assert_eq!(d.topics[3].depth, 2);
    }
    #[test]
    fn duplicate_rekeys_notes_links_and_nested_selections() {
        let mut d = outline("R\n\tA\n\t\tB");
        d.notes.push(Note {
            id: "1".into(),
            title: "A".into(),
            body: "**note**".into(),
        });
        d.links.push(json!({"id":"r1","from":"1","to":"2"}));
        let rs = roots(&d, 1, &HashSet::from(["2".into()]));
        assert_eq!(rs.len(), 1);
        let c = capture(&d, &rs);
        insert(&mut d, c.forest, 3, 1, None);
        assert_eq!(d.topics[3].id(), d.notes[1].id);
        assert_eq!(d.links[1]["to"], d.topics[4].id());
        assert_ne!(d.topics[3].id(), d.topics[1].id());
        assert_eq!(d.topics.len(), 5);
    }
}
