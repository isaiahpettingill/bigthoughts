use super::{
    api_http::{Call, Error, Request, Result},
    *,
};

const STYLE_KEYS: &[&str] = &[
    "shape",
    "connector",
    "fill",
    "stroke",
    "textColor",
    "fontSize",
    "fontScale",
    "textWidth",
    "family",
    "align",
    "bold",
    "italic",
    "underline",
    "strike",
    "highlight",
];

struct Tree<'a> {
    doc: &'a Document,
    parents: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
    adjacent: Vec<[Option<usize>; 2]>,
    notes: HashMap<&'a str, &'a document::Note>,
    colors: Vec<Color32>,
    dark: bool,
}
impl<'a> Tree<'a> {
    fn new(doc: &'a Document, dark: bool) -> Self {
        let n = doc.topics.len();
        let mut tree = Self {
            doc,
            parents: vec![None; n],
            children: vec![vec![]; n],
            adjacent: vec![[None; 2]; n],
            colors: Vec::with_capacity(n),
            dark: canvas::dark_appearance(doc, dark),
            notes: doc
                .notes
                .iter()
                .map(|note| (note.id.as_str(), note))
                .collect(),
        };
        let mut ancestors = Vec::new();
        let palette = doc.style.get("palette").and_then(Value::as_array);
        let layout = doc.style.get("layout").unwrap_or(&Value::Null);
        let two_sides = layout["direction"].as_str().unwrap_or("balanced") == "balanced"
            && doc.topics[0]
                .string("layoutMode")
                .or_else(|| layout["mode"].as_str())
                .unwrap_or("horizontal")
                == "horizontal";
        for (i, topic) in doc.topics.iter().enumerate() {
            ancestors.truncate(topic.depth);
            let branch = match ancestors.last().copied() {
                None => {
                    canvas::themed_color(doc, "accent").unwrap_or(Color32::from_rgb(83, 123, 104))
                }
                Some(0) => canvas::branch_color(palette, topic, tree.children[0].len(), two_sides),
                Some(parent) => tree.colors[parent],
            };
            tree.colors.push(
                canvas::style(doc, topic, "stroke").map_or(branch, |v| canvas::color(v, branch)),
            );
            if let Some(&parent) = ancestors.last() {
                tree.parents[i] = Some(parent);
                if let Some(&prev) = tree.children[parent].last() {
                    tree.adjacent[prev][1] = Some(i);
                    tree.adjacent[i][0] = Some(prev);
                }
                tree.children[parent].push(i);
            }
            ancestors.push(i);
        }
        tree
    }
    fn node(&self, i: usize, full: bool) -> Value {
        let t = &self.doc.topics[i];
        let id = |i: usize| self.doc.topics[i].id();
        let mut style: document::Obj = STYLE_KEYS
            .iter()
            .filter_map(|&k| canvas::style(self.doc, t, k).map(|v| (k.to_owned(), v.clone())))
            .collect();
        style.insert("shape".into(), json!(canvas::shape(self.doc, t)));
        let note = self.notes.get(t.id());
        let branch = self.colors[i];
        let ink = if t.depth == 1 {
            branch
        } else {
            canvas::themed_color(self.doc, "ink").unwrap_or_else(|| tone(self.dark))
        };
        let text = canvas::style(self.doc, t, "textColor").map_or(ink, |v| canvas::color(v, ink));
        let colors = json!({"stroke": canvas::hex(branch), "fill": canvas::hex(canvas::topic_fill(self.doc,t,branch,i == 0,self.dark)), "text":canvas::hex(text)});
        let mut node = json!({
            "id": t.id(), "title": t.title, "depth": t.depth, "parent": self.parents[i].map(id),
            "previousSibling": self.adjacent[i][0].map(id), "nextSibling": self.adjacent[i][1].map(id),
            "firstChild": self.children[i].first().copied().map(id), "childCount": self.children[i].len(),
            "checked": t.checked, "folded": t.folded(), "style": style, "colors": colors,
            "fontSize": canvas::text_size(self.doc, t),
            "styleOverrides": t.fields.get("style"), "hasNote": note.is_some(),
            "jumpLinks": t.fields.get("jumpLinks"),
        });
        if full {
            node["fields"] = json!(&t.fields);
            node["note"] = note.map_or(Value::Null, |n| json!({"title":n.title,"body":n.body}));
        }
        node
    }
}
fn topic_index(doc: &Document, id: Option<&str>) -> Result<usize> {
    let id = id.ok_or(Error(400, "Specify a node id"))?;
    doc.topics
        .iter()
        .position(|t| t.id() == id)
        .ok_or(Error(404, "Node not found on this page"))
}
fn value<'a>(r: &'a Request, key: &str) -> Option<&'a str> {
    r.query.get(key).map(String::as_str)
}
fn number(r: &Request, key: &str, default: usize, max: usize) -> Result<usize> {
    match value(r, key) {
        None => Ok(default),
        Some(v) => v
            .parse::<usize>()
            .ok()
            .filter(|n| *n <= max)
            .ok_or(Error(400, "Numeric query parameter is out of range")),
    }
}
fn document_id(w: &Workspace) -> String {
    let project = w
        .manifest
        .as_ref()
        .and_then(|m| m["projectId"].as_str())
        .unwrap_or_default();
    media::digest(format!("{}\n{project}", w.destination().display()).as_bytes())
}
fn list_page(w: &Workspace, i: usize) -> Value {
    let page = &w.pages.items[i];
    let doc = w.pages.get(&w.doc, i).unwrap();
    json!({"id":page.id,"name":page.name,"root":doc.topics[0].id(),"nodeCount":doc.topics.len()})
}
fn search(w: &Workspace, page: Option<usize>, q: &str, offset: usize, limit: usize) -> Value {
    let q = q.to_lowercase();
    let mut hits = Vec::new();
    let mut count = 0;
    for (i, doc) in w
        .pages
        .docs(&w.doc)
        .enumerate()
        .filter(|(i, _)| page.is_none_or(|p| p == *i))
    {
        let notes: HashSet<_> = doc
            .notes
            .iter()
            .filter(|n| n.title.to_lowercase().contains(&q) || n.body.to_lowercase().contains(&q))
            .map(|n| n.id.as_str())
            .collect();
        for t in &doc.topics {
            let title = t.title.to_lowercase().contains(&q);
            let note = notes.contains(t.id());
            if title || note {
                if count >= offset && hits.len() < limit {
                    hits.push(json!({"page":w.pages.items[i].id,"id":t.id(),"title":t.title,"depth":t.depth,"matchedTitle":title,"matchedNote":note}));
                }
                count += 1;
            }
        }
    }
    json!({"results":hits,"total":count,"nextOffset":(offset.saturating_add(hits.len()) < count).then_some(offset.saturating_add(hits.len()))})
}
fn tree_json(w: &Workspace, i: usize, r: &Request, dark: bool) -> Result<Value> {
    let doc = w.pages.get(&w.doc, i).unwrap();
    let page = &w.pages.items[i].id;
    let root = value(r, "id").map_or(Ok(0), |id| topic_index(doc, Some(id)))?;
    let tree = Tree::new(doc, dark);
    if r.path == "/v1/node" {
        if value(r, "id").is_none() {
            return Err(Error(400, "Specify a node id"));
        }
        return Ok(json!({"page":page,"node":tree.node(root,true)}));
    }
    let offset = number(r, "offset", 0, usize::MAX)?;
    let limit = number(r, "limit", 50, 200)?.max(1);
    let depth = number(r, "depth", 2, 256)?;
    let begin = if r.path == "/v1/children" {
        root + 1
    } else {
        root
    };
    let max_depth = doc.topics[root].depth + if r.path == "/v1/children" { 1 } else { depth };
    let mut total = 0;
    let mut nodes = Vec::new();
    for n in (begin..doc.branch_end(root)).filter(|&n| doc.topics[n].depth <= max_depth) {
        if total >= offset && nodes.len() < limit {
            nodes.push(tree.node(n, false));
        }
        total += 1;
    }
    let next = offset.saturating_add(nodes.len());
    Ok(
        json!({"page":page,"root":doc.topics[root].id(),"nodes":nodes,"total":total,"nextOffset":(next < total).then_some(next)}),
    )
}

fn string(v: &Value, max: usize) -> bool {
    v.as_str()
        .is_some_and(|s| s.len() <= max && !s.contains('\0'))
}
fn number_between(v: &Value, lo: f64, hi: f64) -> bool {
    v.as_f64().is_some_and(|x| (lo..=hi).contains(&x))
}
fn choice(v: &Value, opts: &[&str]) -> bool {
    v.as_str().is_some_and(|s| opts.contains(&s))
}
fn enum_style(v: &Value, opts: &[(&str, &str)]) -> bool {
    v.as_str()
        .is_some_and(|s| opts.iter().any(|(k, _)| *k == s))
}
fn rgb(v: &Value) -> bool {
    v.as_str().is_some_and(|s| canvas::parse_color(s).is_some())
}
fn style_field(k: &str, v: &Value) -> bool {
    if !STYLE_KEYS.contains(&k) {
        return false;
    }
    v.is_null()
        || match k {
            "shape" => enum_style(v, levels::SHAPES),
            "connector" => enum_style(v, levels::CONNECTORS),
            "fill" | "stroke" | "textColor" => rgb(v),
            "fontSize" => number_between(v, 6., 144.),
            "fontScale" => number_between(v, 0.25, 5.),
            "textWidth" => number_between(v, 40., 1600.),
            "family" => choice(v, &["mono", "proportional"]),
            "align" => choice(v, &["left", "center", "right"]),
            _ => v.is_boolean(),
        }
}
fn valid_style(v: &Value) -> bool {
    v.is_null()
        || v.as_object()
            .is_some_and(|m| m.iter().all(|(k, v)| style_field(k, v)))
}
fn valid_patch(patch: &document::Obj) -> bool {
    patch.iter().all(|(k, v)| match k.as_str() {
        "title" => string(v, 16_384),
        "note" => v.is_null() || string(v, 98_304),
        "checked" | "folded" => v.is_null() || v.is_boolean(),
        "style" => valid_style(v),
        "connectorNote" => v.is_null() || string(v, 4096),
        _ => false,
    })
}
fn merge(dst: &mut document::Obj, patch: &document::Obj) {
    for (k, v) in patch {
        if v.is_null() {
            dst.shift_remove(k);
        } else if let Some(new) = v.as_object() {
            let old = dst.entry(k.clone()).or_insert_with(|| json!({}));
            if !old.is_object() {
                *old = json!({});
            }
            merge(old.as_object_mut().unwrap(), new);
        } else {
            dst.insert(k.clone(), v.clone());
        }
    }
}
fn apply_patch(doc: &mut Document, index: usize, patch: &document::Obj) {
    let t = &mut doc.topics[index];
    if let Some(title) = patch.get("title") {
        t.title = title.as_str().unwrap().to_owned();
    }
    if let Some(checked) = patch.get("checked") {
        t.checked = checked.as_bool();
    }
    for key in ["folded", "connectorNote", "style"] {
        if let Some(v) = patch.get(key) {
            if v.is_null() {
                t.fields.shift_remove(key);
            } else if let Some(p) = v.as_object() {
                let style = t.fields.entry(key.to_owned()).or_insert_with(|| json!({}));
                if !style.is_object() {
                    *style = json!({});
                }
                merge(style.as_object_mut().unwrap(), p);
            } else {
                t.fields.insert(key.into(), v.clone());
            }
        }
    }
    if let Some(note) = patch.get("note") {
        let id = t.id().to_owned();
        match note.as_str() {
            None => doc.notes.retain(|n| n.id != id),
            Some(body) => {
                if let Some(n) = doc.notes.iter_mut().find(|n| n.id == id) {
                    n.body = body.to_owned();
                } else {
                    doc.notes.push(document::Note {
                        id,
                        title: t.title.clone(),
                        body: body.to_owned(),
                    });
                }
            }
        }
    }
}
fn valid_map_style(patch: &document::Obj) -> bool {
    patch.iter().all(|(key, v)| match key.as_str() {
        "palette" => {
            v.is_null()
                || v.as_array()
                    .is_some_and(|a| !a.is_empty() && a.len() <= 18 && a.iter().all(rgb))
        }
        "levels" => v.as_object().is_some_and(|map| {
            map.iter().all(|(k, v)| {
                k.parse::<u16>()
                    .is_ok_and(|n| n <= 256 && n.to_string() == *k)
                    && valid_style(v)
            })
        }),
        "canvas" => v.as_object().is_some_and(|map| {
            map.iter().all(|(k, v)| match k.as_str() {
                "fill" | "surface" | "accent" | "ink" => v.is_null() || rgb(v),
                "dark" => v.is_null() || v.is_boolean(),
                "pattern" => v.is_null() || choice(v, &["grid", "linen", "ruled", "dots", "none"]),
                _ => false,
            })
        }),
        "layout" => v.as_object().is_some_and(|map| {
            map.iter().all(|(k, v)| match k.as_str() {
                "mode" => {
                    v.is_null()
                        || choice(
                            v,
                            &[
                                "horizontal",
                                "up",
                                "down",
                                "vertical",
                                "topDown",
                                "fishbone",
                                "outline",
                            ],
                        )
                }
                "direction" => v.is_null() || choice(v, &["balanced", "right", "left"]),
                "curve" => v.is_null() || number_between(v, -1., 1.),
                "compact" | "alignLevels" => v.is_null() || v.is_boolean(),
                _ => false,
            })
        }),
        "connectors" => v.as_object().is_some_and(|map| {
            map.iter().all(|(k, v)| match k.as_str() {
                "root" | "branch" | "callout" => v.is_null() || enum_style(v, levels::CONNECTORS),
                "width" => v.is_null() || number_between(v, 0.5, 6.),
                "opacity" => v.is_null() || number_between(v, 0., 1.),
                "color" => v.is_null() || rgb(v),
                _ => false,
            })
        }),
        _ => false,
    })
}
fn object(v: &Value) -> Result<&document::Obj> {
    v.as_object().ok_or(Error(400, "Expected a JSON object"))
}

impl BigThoughts {
    pub(super) fn poll_api(&mut self, ctx: &egui::Context) {
        let Some(Call {
            request,
            deadline,
            reply,
        }) = self.api.take()
        else {
            return;
        };
        if std::time::Instant::now() < deadline {
            let _ = reply.send(self.api_request(&request, ctx));
        }
    }
    fn api_request(&mut self, r: &Request, ctx: &egui::Context) -> Result<Value> {
        if !matches!(
            r.path.as_str(),
            "/v1/state"
                | "/v1/page"
                | "/v1/node"
                | "/v1/tree"
                | "/v1/children"
                | "/v1/search"
                | "/v1/action"
        ) {
            return Err(Error(404, "Unknown endpoint"));
        }
        if r.post != (r.path == "/v1/action") {
            return Err(Error(405, "Use POST for action and GET for reads"));
        }
        let editing = self.tabs.editing();
        let w = &self.work;
        if r.path == "/v1/state" {
            return Ok(if editing {
                json!({"version":1,"document":document_id(w),"name":w.label(), "dirty":w.dirty,"unsaved":w.unsaved,
                "page":w.pages.id(),"selected":w.doc.topics.get(self.selected).map(|t| t.id()),
                "pages":(0..w.pages.items.len()).map(|i| list_page(w,i)).collect::<Vec<_>>(),"dark":ctx.theme() == egui::Theme::Dark})
            } else {
                json!({"version":1,"document":null,"pages":[]})
            });
        }
        if !editing {
            return Err(Error(409, "No active document"));
        }
        if value(r, "document") != Some(document_id(w).as_str()) {
            return Err(Error(409, "Active document changed; read /v1/state"));
        }
        let page = value(r, "page")
            .map(|id| w.pages.find(id).ok_or(Error(404, "Page not found")))
            .transpose()?;
        if r.path == "/v1/search" {
            let q = value(r, "q")
                .map(str::trim)
                .filter(|q| !q.is_empty() && q.len() <= 512)
                .ok_or(Error(400, "Specify a nonempty q of at most 512 bytes"))?;
            return Ok(search(
                w,
                page,
                q,
                number(r, "offset", 0, usize::MAX)?,
                number(r, "limit", 50, 200)?.max(1),
            ));
        }
        let i = page.ok_or(Error(400, "Specify a page id"))?;
        match r.path.as_str() {
            "/v1/page" => {
                let doc = w.pages.get(&w.doc, i).unwrap();
                Ok(
                    json!({"page":list_page(w,i),"style":doc.style,"links":doc.links,"defaultPalette":canvas::PALETTE,
                    "background":canvas::hex(canvas::background(doc, canvas::dark_appearance(doc,self.dark)))}),
                )
            }
            "/v1/node" | "/v1/tree" | "/v1/children" => tree_json(w, i, r, self.dark),
            "/v1/action" => self.api_action(i, r, ctx),
            _ => unreachable!(),
        }
    }
    fn api_action(&mut self, page: usize, r: &Request, ctx: &egui::Context) -> Result<Value> {
        if self.pending.is_some()
            || self.notice.is_some()
            || self.draft.is_some()
            || self.writer.is_some()
            || self.overlay.is_some()
            || self.tools.open.is_some()
            || self.show.is_some()
            || self.drag.is_some()
            || self.resize.is_some()
            || self.page_rename.is_some()
            || self.page_delete.is_some()
            || self.preferences.open
            || self.keys.open
            || self.fonts.open
            || self.closing
            || self.sync.busy()
            || self.link_from.is_some()
            || self.jump_source.is_some()
            || ctx.text_edit_focused()
        {
            return Err(Error(
                409,
                "Editor has an edit, dialog, or interaction in progress",
            ));
        }
        let payload = object(&r.body)?;
        let op = payload
            .get("op")
            .and_then(Value::as_str)
            .ok_or(Error(400, "Specify an action op"))?;
        let allowed: &[&str] = match op {
            "edit" | "add" | "style" => &["op", "patch"],
            "move" => &["op", "target", "placement"],
            "jumpLink" => &["op", "target", "targetPage", "remove"],
            "relation" => &["op", "target", "remove"],
            "select" | "delete" | "undo" | "redo" => &["op"],
            _ => return Err(Error(400, "Unknown action op")),
        };
        if payload.keys().any(|k| !allowed.contains(&k.as_str())) {
            return Err(Error(400, "Unexpected action field"));
        }
        let doc = self.work.pages.get(&self.work.doc, page).unwrap();
        let index = if matches!(op, "style" | "undo" | "redo")
            || (op == "select" && value(r, "id").is_none())
        {
            0
        } else {
            topic_index(doc, value(r, "id"))?
        };
        let patch = if matches!(op, "edit" | "add" | "style") {
            let patch = object(&r.body["patch"])?;
            let valid = if op == "style" {
                valid_map_style(patch)
            } else {
                valid_patch(patch)
            };
            if !valid || patch.is_empty() || (op == "add" && !patch.contains_key("title")) {
                return Err(Error(400, "Invalid patch; see /docs"));
            }
            Some(patch)
        } else {
            None
        };
        let add_slot = if op == "add" {
            let depth = doc.topics[index].depth + 1;
            if depth > 256 || doc.topics.len() >= 100_000 {
                return Err(Error(409, "Tree limit reached"));
            }
            Some((doc.branch_end(index), depth))
        } else {
            None
        };
        if index == 0 && matches!(op, "move" | "delete") {
            return Err(Error(409, "Cannot move or delete the central topic"));
        }
        let slot = if op == "move" {
            let target = topic_index(doc, r.body["target"].as_str())?;
            let placement = match r.body["placement"].as_str() {
                Some("child") => Placement::Child,
                Some("before") => Placement::Before,
                Some("after") => Placement::After,
                _ => return Err(Error(400, "Specify child, before, or after")),
            };
            Some(
                placement
                    .move_slot(doc, index, target)
                    .ok_or(Error(409, "Cannot move this branch there"))?,
            )
        } else {
            None
        };
        let link = if matches!(op, "jumpLink" | "relation") {
            let dest = payload
                .get("targetPage")
                .map(|v| v.as_str().ok_or(Error(400, "targetPage must be a page id")))
                .transpose()?
                .or_else(|| value(r, "page"))
                .unwrap();
            let i = self
                .work
                .pages
                .find(dest)
                .ok_or(Error(404, "Target page not found"))?;
            let t = self.work.pages.get(&self.work.doc, i).unwrap();
            let j = topic_index(t, r.body["target"].as_str())?;
            if (page, index) == (i, j) {
                return Err(Error(409, "Cannot link a topic to itself"));
            }
            let remove = payload
                .get("remove")
                .map(|v| v.as_bool().ok_or(Error(400, "remove must be Boolean")))
                .transpose()?
                .unwrap_or(false);
            let link = json!({"page":dest,"topic":t.topics[j].id()});
            if op == "jumpLink"
                && !remove
                && doc.topics[index]
                    .fields
                    .get("jumpLinks")
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.len() >= 16 && !a.contains(&link))
            {
                return Err(Error(409, "Outgoing jump-link limit reached"));
            }
            Some((link, remove))
        } else {
            None
        };
        self.turn_page(page, ctx);
        let mut answer = Some(index);
        match op {
            "select" => self.jump_to(index),
            "edit" => {
                self.snapshot();
                apply_patch(&mut self.work.doc, index, patch.unwrap());
            }
            "style" => {
                self.snapshot();
                merge(&mut self.work.doc.style, patch.unwrap());
                self.theme(ctx);
                answer = None;
            }
            "add" => {
                self.snapshot();
                let (at, depth) = add_slot.unwrap();
                self.work.doc.insert(at, depth, "");
                apply_patch(&mut self.work.doc, at, patch.unwrap());
                self.work.doc.topics[index].fields.shift_remove("folded");
                answer = Some(at);
            }
            "move" => {
                self.move_topic(index, slot.unwrap(), None);
                answer = Some(self.selected);
            }
            "delete" => {
                self.select(index);
                self.extra.clear();
                self.remove_selected();
                answer = None;
            }
            "undo" | "redo" => {
                self.history(ctx, op == "redo");
                answer = Some(self.selected);
            }
            "relation" => {
                let (link, remove) = link.unwrap();
                let from = self.work.doc.topics[index].id().to_owned();
                let to = link["topic"].as_str().unwrap();
                let matched = |v: &Value| v["from"] == from && v["to"] == to;
                if self.work.doc.links.iter().any(matched) == remove {
                    self.snapshot();
                    if remove {
                        self.work.doc.links.retain(|v| !matched(v));
                    } else {
                        let id = format!(
                            "r{:016x}",
                            getrandom::u64()
                                .map_err(|_| Error(503, "Could not generate link id"))?
                        );
                        self.work
                            .doc
                            .links
                            .push(json!({"id":id,"from":from,"to":to,"end":"arrow"}));
                    }
                }
            }
            "jumpLink" => {
                self.snapshot();
                let (link, remove) = link.unwrap();
                let links = self.work.doc.topics[index]
                    .fields
                    .entry("jumpLinks")
                    .or_insert_with(|| json!([]));
                if !links.is_array() {
                    *links = json!([]);
                }
                let links = links.as_array_mut().unwrap();
                if remove {
                    links.retain(|v| v != &link);
                } else if !links.contains(&link) {
                    links.push(link);
                }
            }
            _ => unreachable!(),
        }
        ctx.request_repaint();
        Ok(
            json!({"ok":true,"page":self.work.pages.id(),"id":answer.and_then(|i| self.work.doc.topics.get(i)).map(|t| t.id())}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn graph_keeps_parent_and_sibling_ids_across_paged_responses() {
        let mut doc = Document::new();
        for (depth, title) in [(1, "First"), (2, "Grandchild"), (1, "Second")] {
            doc.insert(doc.topics.len(), depth, title);
        }
        let w = Workspace::fresh(doc).unwrap();
        let r = Request {
            path: "/v1/children".into(),
            post: false,
            body: Value::Null,
            query: HashMap::from([("limit".into(), "1".into())]),
        };
        let data = tree_json(&w, 0, &r, false).unwrap();
        assert_eq!(data["total"], 2);
        assert_eq!(data["nextOffset"], 1);
        assert_eq!(data["nodes"][0]["nextSibling"], w.doc.topics[3].id());
        assert_eq!(data["nodes"][0]["firstChild"], w.doc.topics[2].id());
        assert_eq!(data["nodes"][0]["parent"], w.doc.topics[0].id());
    }
    #[test]
    fn style_merges_null_removal_and_search_reads_inactive_page_notes() {
        let mut w = Workspace::fresh(Document::new()).unwrap();
        let mut page = Document::new();
        page.insert(1, 1, "Backlog");
        let id = page.topics[1].id().to_owned();
        let patch = json!({"title":"Reviewed","style":{"fill":"#224466","bold":true},"note":"Need the résumé"});
        let patch = patch.as_object().unwrap();
        assert!(valid_patch(patch));
        apply_patch(&mut page, 1, patch);
        apply_patch(
            &mut page,
            1,
            json!({"style":{"bold":null,"shape":"oval"}})
                .as_object()
                .unwrap(),
        );
        assert_eq!(
            page.topics[1].fields["style"],
            json!({"fill":"#224466","shape":"oval"})
        );
        assert!(!valid_patch(json!({"id":"new-id"}).as_object().unwrap()));
        let i = w.pages.add(page).unwrap();
        let result = search(&w, None, "RÉSUMÉ", 0, 10);
        assert_eq!(result["results"][0]["page"], w.pages.items[i].id);
        assert_eq!(result["results"][0]["id"], id);
        assert_eq!(result["results"][0]["matchedNote"], true);
    }
}
