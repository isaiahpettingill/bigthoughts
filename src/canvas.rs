use crate::document::{Document, Topic};
use eframe::{
    egui::{self, Color32, Pos2, Rect, Vec2, pos2, vec2},
    egui_wgpu::RenderState,
    wgpu,
};
use std::collections::HashMap;
use vello::{
    Scene,
    kurbo::{Affine, BezPath, Circle, RoundedRect, Shape as _, Stroke},
    peniko::Color,
    peniko::Fill,
};

mod geometry;
pub(crate) mod graph;
mod layouts;
mod relations;
pub use geometry::{boundary, connector, content, outline, shape};
pub use layouts::matches;
pub use relations::FoldedLink;

pub const PALETTE: [&str; 6] = [
    "#A36E47", "#726C91", "#637E68", "#4E817C", "#547C9E", "#A67663",
];
pub fn parse_color(s: &str) -> Option<Color32> {
    let h = s.strip_prefix('#')?;
    let n = u32::from_str_radix(h, 16).ok()?;
    match h.len() {
        6 => Some(Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)),
        8 => Some(Color32::from_rgba_unmultiplied(
            (n >> 24) as u8,
            (n >> 16) as u8,
            (n >> 8) as u8,
            n as u8,
        )),
        _ => None,
    }
}
pub fn color(value: &serde_json::Value, default: Color32) -> Color32 {
    value.as_str().and_then(parse_color).unwrap_or(default)
}
pub fn hex(c: Color32) -> String {
    format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b())
}
fn vc(c: Color32) -> Color {
    let [r, g, b, a] = c.to_srgba_unmultiplied();
    Color::from_rgba8(r, g, b, a)
}
pub fn style<'a>(doc: &'a Document, t: &'a Topic, key: &str) -> Option<&'a serde_json::Value> {
    doc.style
        .get("rules")
        .and_then(|v| v.as_array())
        .and_then(|rules| {
            rules.iter().rev().find_map(|rule| {
                let value = rule.get("set")?.get(key)?;
                matches(t, rule.get("when")?.as_str()?).then_some(value)
            })
        })
        .or_else(|| t.fields.get("style").and_then(|v| v.get(key)))
        .or_else(|| doc.style.get("levels")?.get(t.depth.to_string())?.get(key))
}
#[cfg(test)]
#[test]
fn shape_is_independent_at_each_depth() {
    let mut d = Document::new();
    for depth in 1..=11 {
        d.insert(depth, depth, "Topic");
    }
    assert_eq!(shape(&d, &d.topics[2]), "rounded");
    d.style.insert(
        "levels".into(),
        serde_json::json!({
            "2": {"shape": "underline"}, "9": {"shape": "square"}, "10": {"shape": "diamond"}
        }),
    );
    for (depth, expected) in [
        (2, "underline"),
        (3, "rounded"),
        (9, "square"),
        (10, "diamond"),
        (11, "rounded"),
    ] {
        assert_eq!(shape(&d, &d.topics[depth]), expected);
    }
}

pub fn text_size(doc: &Document, t: &Topic) -> f32 {
    let size = match t.depth {
        0 => 23.,
        1 => 16.,
        _ => 15.,
    };
    let factor = style(doc, t, "fontScale")
        .and_then(|v| v.as_f64())
        .unwrap_or(1.) as f32;
    (factor
        * style(doc, t, "fontSize")
            .and_then(|v| v.as_f64())
            .map(|n| n as f32)
            .unwrap_or(size))
    .clamp(9., 88.)
}
pub fn image_size(t: &Topic) -> Vec2 {
    if t.string("graphic").is_none() {
        return Vec2::ZERO;
    }
    let w = t
        .fields
        .get("imageWidth")
        .or_else(|| t.fields.get("style")?.get("imageWidth"))
        .and_then(|v| v.as_f64())
        .unwrap_or(if t.depth == 0 { 140. } else { 112. })
        .clamp(32., 960.) as f32;
    let ratio = t
        .fields
        .get("imageRatio")
        .and_then(|v| v.as_f64())
        .unwrap_or(if t.depth == 0 { 0.44 } else { 0.69 })
        .clamp(0.1, 5.) as f32;
    if matches!(t.string("crop"), Some("circle" | "square")) {
        Vec2::splat(w)
    } else {
        vec2(w, w * ratio)
    }
}
pub fn image_rect(t: &Topic, body: &mut Rect, z: f32) -> Rect {
    let s = image_size(t) * z;
    let center = body.center();
    let center = if t.title.is_empty() && t.checked.is_none() && t.string("icon").is_none() {
        center
    } else {
        match t.string("imagePosition") {
            Some("left") => {
                let x = body.left() + s.x / 2.;
                body.min.x += s.x + 7. * z;
                pos2(x, center.y)
            }
            Some("right") => {
                let x = body.right() - s.x / 2.;
                body.max.x -= s.x + 7. * z;
                pos2(x, center.y)
            }
            Some("bottom") => {
                let y = body.bottom() - s.y / 2.;
                body.max.y -= s.y + 4. * z;
                pos2(center.x, y)
            }
            _ => {
                let y = body.top() + s.y / 2.;
                body.min.y += s.y + 4. * z;
                pos2(center.x, y)
            }
        }
    };
    Rect::from_center_size(center, s)
}
pub fn document_heading(body: &str) -> Option<String> {
    use pulldown_cmark::{Event, Parser};
    let line = body.lines().find(|s| !s.trim().is_empty())?;
    let mut text = String::new();
    for e in Parser::new(line) {
        if let Event::Text(s) | Event::Code(s) = e {
            text.push_str(&s);
        }
    }
    if text.trim().is_empty() {
        return None;
    }
    let mut chars = text.trim().chars();
    let mut title: String = chars.by_ref().take(48).collect();
    if chars.next().is_some() {
        title.push('…');
    }
    Some(title)
}
fn size(
    doc: &Document,
    t: &Topic,
    title: &str,
    formula: Option<&crate::formula::LineBox>,
    rich: Option<&crate::topic_markdown::Rich<'_>>,
    face: Option<&crate::map_font::Metrics<'_>>,
    drawing: Option<&crate::topic_markdown::DrawingMeasure<'_>>,
    text_width: Option<&crate::formula::TextWidth<'_>>,
) -> (Vec2, Option<f32>) {
    let image = image_size(t);
    let root = t.depth == 0;
    let font = text_size(doc, t);
    let widths = title.split('\n').map(|line| {
        face.map_or_else(|| line.chars().count() as f32 * 0.56, |m| m.width(line)) * font
    });
    let preferred_width = widths.clone().fold(1.68 * font, f32::max);
    let extra = if t.string("icon").is_some() { 26. } else { 0. }
        + if t.checked.is_some() { 22. } else { 0. }
        + if t.attachments().next().is_some() {
            22.
        } else {
            0.
        };
    let max_width: f32 = if root {
        185.
    } else if t.depth == 1 {
        215.
    } else {
        220.
    };
    let custom = style(doc, t, "textWidth")
        .and_then(|v| v.as_f64())
        .map(|v| v.clamp(48., 1200.) as f32);
    let tw = custom.unwrap_or_else(|| {
        if let Some(rich) = rich {
            return if rich.has_drawing() {
                rich.drawing_width(max_width, font, drawing)
            } else if rich.has_table() {
                max_width.max(360.)
            } else {
                max_width
            };
        }
        formula.map_or_else(
            || preferred_width.clamp(56., max_width),
            |l| l.size.x.max(56.),
        )
    });
    let width = (tw + extra + 30.).max(if root {
        165.
    } else if t.depth == 1 {
        128.
    } else {
        110.
    });
    let height = if root {
        56.
    } else if t.depth == 1 {
        42.
    } else {
        32.
    };
    let line_height = font * face.map_or(1.25, |m| m.line_height());
    let lines = widths
        .map(|w| {
            (w * if face.is_some() { 1. } else { 0.53 / 0.56 } / tw)
                .ceil()
                .max(1.)
        })
        .sum::<f32>()
        .min(256.);
    let height = if let Some(rich) = rich {
        (height as f32).max(rich.height_measured(tw, font, face, drawing, text_width) + 22.)
    } else if let Some(l) = formula {
        (height as f32).max(l.size.y + 16.)
    } else {
        (height as f32).max(line_height + 12.)
            + (lines - 1.)
                * if face.is_some() {
                    line_height
                } else {
                    font * 1.2
                }
    };
    let size = if image == Vec2::ZERO {
        vec2(width, height)
    } else if title.is_empty() && extra == 0. {
        image + Vec2::splat(16.)
    } else if matches!(t.string("imagePosition"), Some("left" | "right")) {
        vec2(width + image.x + 7., height.max(image.y + 14.))
    } else {
        vec2(width.max(image.x + 14.), height + image.y + 4.)
    };
    let player = crate::media::player_height(t);
    let size = if player > 0. {
        vec2(size.x.max(240.), size.y + player)
    } else {
        size
    };
    (size, rich.filter(|rich| rich.has_drawing()).map(|_| tw))
}
pub(crate) const TABLE_ICON_SPACE: f32 = 26.;
#[derive(Clone, Debug)]
pub struct Node {
    pub i: usize,
    pub parent: Option<usize>,
    pub rect: Rect,
    pub side: f32,
    pub color: Color32,
    pub children: bool,
    pub preview: Option<String>,
    pub formula: Option<crate::formula::LineBox>,
    pub rich_title: bool,
    pub drawing_width: Option<f32>,
    pub rib: Option<Pos2>,
    pub vertical: bool,
}
impl Node {
    pub fn fold_center(&self) -> Pos2 {
        self.rect.center() + vec2(self.side * (self.rect.width() / 2. + 7.), 0.)
    }
}
pub struct Layout {
    pub nodes: Vec<Node>,
    connector_bends: Vec<[Option<f32>; 2]>,
    pub decorations: Vec<layouts::Decoration>,
    pub relations: Vec<relations::Relation>,
    pub folded_links: std::collections::BTreeMap<usize, Vec<relations::FoldedLink>>,
    pub bounds: Rect,
}
// A single even-length cycle interleaved between left and right gives each
// side only half the colors. Interleave two full, offset cycles instead.
fn branch_palette_slot(ordinal: usize, colors: usize, two_sides: bool) -> usize {
    if two_sides && colors > 1 {
        let offset = if colors > 2 && ordinal % 2 == 1 {
            colors / 2
        } else {
            0
        };
        (ordinal / 2 + offset) % colors
    } else {
        ordinal % colors
    }
}

pub(crate) fn branch_color(
    palette: Option<&Vec<serde_json::Value>>,
    topic: &Topic,
    ordinal: usize,
    two_sides: bool,
) -> Color32 {
    let ordinal = topic
        .fields
        .get("branchOrder")
        .and_then(|v| v.as_u64())
        .map_or(ordinal, |n| n as usize);
    palette
        .filter(|p| !p.is_empty())
        .and_then(|p| p[branch_palette_slot(ordinal, p.len(), two_sides)].as_str())
        .and_then(parse_color)
        .unwrap_or_else(|| {
            parse_color(PALETTE[branch_palette_slot(ordinal, PALETTE.len(), two_sides)]).unwrap()
        })
}

pub(crate) type TopicTextWidth<'a> = dyn Fn(&Topic, &str, f32, crate::inline::Style) -> f32 + 'a;

impl Layout {
    #[cfg(test)]
    pub fn build(doc: &Document, focus: usize) -> Self {
        Self::with_draft(doc, focus, None)
    }
    #[cfg(test)]
    pub fn with_draft(doc: &Document, focus: usize, draft: Option<(usize, &str)>) -> Self {
        Self::with_typeface(doc, focus, draft, None, None)
    }
    pub fn with_typeface(
        doc: &Document,
        focus: usize,
        draft: Option<(usize, &str)>,
        reveal: Option<usize>,
        typeface: Option<&crate::map_font::Typeface>,
    ) -> Self {
        Self::with_measurements(doc, focus, draft, reveal, typeface, None, None)
    }
    pub(crate) fn with_measurements(
        doc: &Document,
        focus: usize,
        draft: Option<(usize, &str)>,
        reveal: Option<usize>,
        typeface: Option<&crate::map_font::Typeface>,
        text_width: Option<&TopicTextWidth<'_>>,
        drawing: Option<&crate::topic_markdown::DrawingMeasure<'_>>,
    ) -> Self {
        let face = typeface.and_then(|font| font.metrics());
        let root = focus.min(doc.topics.len() - 1);
        let end = reveal
            .unwrap_or_else(|| doc.branch_end(root))
            .min(doc.topics.len());
        let filter = if reveal.is_none() && draft.is_none() {
            layouts::visible(doc, root, end)
        } else {
            None
        };
        let numbering = layouts::numbering(doc);
        let balanced = doc
            .style
            .get("layout")
            .and_then(|v| v["balanced"].as_bool())
            .unwrap_or(true);
        let nested_side = |parent: f32, t: &Topic| {
            if t.fields.get("reverseSide") == Some(&serde_json::Value::Bool(true)) {
                -parent
            } else {
                parent
            }
        };
        let compact = doc
            .style
            .get("layout")
            .is_some_and(|v| v["compact"] == true);
        let mut nodes: Vec<Node> = vec![];
        let mut graph_members = Vec::new();
        let mut stack: Vec<usize> = vec![];
        let mut hidden = None;
        let mut which = 0;
        let mut branch_ordinal = 0;
        let arrangement = doc
            .style
            .get("layout")
            .and_then(|v| v["direction"].as_str())
            .unwrap_or("balanced");
        let mode = doc.topics[root]
            .string("layoutMode")
            .or_else(|| doc.style.get("layout").and_then(|v| v["mode"].as_str()))
            .unwrap_or("horizontal");
        let color_tracks = arrangement == "balanced" && mode == "horizontal";
        let mut children: Vec<Vec<usize>> = vec![];
        let mut span = vec![];
        let palette = doc.style.get("palette").and_then(|v| v.as_array());
        let notes: HashMap<_, _> = doc
            .notes
            .iter()
            .map(|note| (note.id.as_str(), note.body.as_str()))
            .collect();
        for i in root..end {
            let t = &doc.topics[i];
            let d = t.depth - doc.topics[root].depth;
            let ordinal = branch_ordinal;
            // Filtered branches still occupy their color slot.
            branch_ordinal += usize::from(d == 1);
            if filter.as_ref().is_some_and(|v| !v[i]) || hidden.is_some_and(|depth| d > depth) {
                continue;
            }
            hidden = if t.collection()
                || (t.graph() && t.folded())
                || (reveal.is_none()
                    && t.folded()
                    && !doc
                        .style
                        .get("filter")
                        .is_some_and(|v| v["query"].as_str().is_some_and(|q| !q.trim().is_empty())))
            {
                Some(d)
            } else {
                None
            };
            stack.truncate(d);
            let parent = stack.last().copied();
            let graph_parent = parent.filter(|&p| doc.topics[nodes[p].i].graph_open());
            let idx = nodes.len();
            let (side, c) = match parent {
                None => (
                    1.,
                    themed_color(doc, "accent").unwrap_or(Color32::from_rgb(83, 123, 104)),
                ),
                Some(0) => {
                    let side = match t.string("side") {
                        Some("left") => -1.,
                        Some("right") => 1.,
                        _ => {
                            // Manual layouts never derive a side from the insertion or display order.
                            if !balanced || which % 2 == 0 { 1. } else { -1. }
                        }
                    };
                    let c = branch_color(palette, t, ordinal, color_tracks);
                    which += 1;
                    (side, c)
                }
                Some(p) => {
                    let parent: &Node = &nodes[p];
                    (parent.side, parent.color)
                }
            };
            let color = if t.embedded()
                && let Some(p) = parent
            {
                nodes[p].color
            } else {
                style(doc, t, "stroke").map(|v| color(v, c)).unwrap_or(c)
            };
            let mut preview = if t.title.trim().is_empty() {
                notes.get(t.id()).and_then(|body| document_heading(body))
            } else {
                None
            };
            if let Some(num) = numbering.get(&i) {
                preview = Some(format!("{num} {}", preview.as_deref().unwrap_or(&t.title)));
            }
            let title = draft
                .filter(|(index, _)| *index == i)
                .map_or(preview.as_deref().unwrap_or(&t.title), |(_, s)| s);
            let face = face
                .as_ref()
                .filter(|_| !style(doc, t, "family").is_some_and(|v| v == "mono"));
            let editing = draft.is_some_and(|(idx, _)| i == idx);
            let rich = if editing {
                None
            } else {
                crate::topic_markdown::parse(&t.title)
            };
            let measure = text_width.map(|width| move |s: &str, f, st| width(t, s, f, st));
            let measure = measure
                .as_ref()
                .map(|m| m as &crate::formula::TextWidth<'_>);
            // Rich Markdown owns the block geometry and typesets each line/cell.
            let formula = if rich.is_some() || editing {
                None
            } else {
                let width = style(doc, t, "textWidth")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(220.)
                    .clamp(48., 1200.) as f32;
                if measure.is_some() {
                    crate::formula::typeset_measured(title, text_size(doc, t), width, face, measure)
                } else {
                    crate::formula::typeset(title, text_size(doc, t), width, face)
                }
            };
            let (size, drawing_width) = size(
                doc,
                t,
                title,
                formula.as_ref(),
                rich.as_ref(),
                face,
                drawing,
                measure,
            );
            let size = if t.graph_open() {
                graph::size(t)
            } else if t.embedded() {
                vec2(690., 335.)
            } else if t.collection() || t.graph() {
                geometry::outer(
                    vec2(size.x + TABLE_ICON_SPACE, size.y.max(34.)),
                    shape(doc, t),
                )
            } else {
                geometry::outer(size, shape(doc, t))
            };
            let rect = Rect::from_center_size(Pos2::ZERO, size);
            let has = doc.topics.get(i + 1).is_some_and(|n| n.depth > t.depth);
            let node = Node {
                i,
                parent,
                rect,
                side,
                color,
                children: graph_parent.is_none() && (has || t.collection() || t.graph()),
                preview,
                formula,
                rich_title: rich.is_some(),
                drawing_width,
                rib: None,
                vertical: false,
            };
            if let Some(p) = graph_parent {
                // The tree layout only sees the enclosing frame. Member positions
                // and relationship edges are resolved once that frame has settled.
                let frame = nodes[p]
                    .rect
                    .size()
                    .max(size + vec2(44., graph::HEADER + 44.));
                nodes[p].rect = Rect::from_center_size(Pos2::ZERO, frame);
                span[p] = frame.y + if compact { 7. } else { 16. };
                graph_members.push(node);
                continue;
            }
            nodes.push(node);
            if let Some(parent) = parent {
                children[parent].push(idx);
            }
            children.push(Vec::new());
            span.push(
                if matches!(t.string("kind"), Some("floating" | "callout" | "summary")) {
                    0.
                } else {
                    size.y + if compact { 7. } else { 16. }
                },
            );
            stack.push(idx);
        }
        for i in (0..nodes.len()).rev() {
            if !children[i].is_empty() && span[i] > 0. {
                let s = children[i].iter().map(|&j| span[j]).sum::<f32>();
                span[i] = span[i].max(
                    s + if i != 0 && nodes[i].parent == Some(0) {
                        42.
                    } else {
                        0.
                    },
                );
            }
        }
        let mut loads = [0f32; 2];
        let mut free = vec![];
        // Measure visible subtrees first. Place locked branches before allocating free ones.
        for &j in &children[0] {
            let t = &doc.topics[nodes[j].i];
            if matches!(t.string("kind"), Some("floating" | "callout" | "summary")) {
                continue;
            }
            let pinned = t.fields.get("pinned").and_then(|v| v.as_bool()) == Some(true);
            if pinned {
                if let Some(x) = t.fields.get("pos").and_then(|v| v[0].as_f64()) {
                    nodes[j].side = if x < 0. { -1. } else { 1. };
                }
            } else if arrangement == "left" {
                nodes[j].side = -1.;
            } else if arrangement == "right" {
                nodes[j].side = 1.;
            } else if balanced && !t.fields.get("sideLocked").is_some_and(|v| v == true) {
                free.push(j);
                continue;
            }
            loads[usize::from(nodes[j].side > 0.)] += span[j];
        }
        let mut original = loads;
        for &j in &free {
            original[usize::from(nodes[j].side > 0.)] += span[j];
        }
        free.sort_by(|a, b| span[*b].total_cmp(&span[*a]));
        let mut proposed = Vec::with_capacity(free.len());
        for j in free {
            let preferred = usize::from(nodes[j].side > 0.);
            let other = 1 - preferred;
            // Preserve the existing side whenever it costs no meaningful vertical space.
            let side = if loads[preferred] > loads[other] + 1. {
                other
            } else {
                preferred
            };
            proposed.push((j, side));
            loads[side] += span[j];
        }
        // Don't shuffle equally good layouts or move a branch for a small label edit.
        if (loads[0] - loads[1]).abs() + 12. < (original[0] - original[1]).abs() {
            for (j, side) in proposed {
                nodes[j].side = if side == 0 { -1. } else { 1. };
            }
        }
        // Share the connector-facing edge of each column. Its widest topic
        // reserves space for the next column without moving manual subtrees.
        let align = doc
            .style
            .get("layout")
            .is_some_and(|v| v["alignLevels"] == true);
        let mut columns = vec![[nodes[0].rect.width(); 2]];
        let mut gaps = vec![[0_f32; 2]];
        let note_width = |t: &Topic| {
            t.string("connectorNote")
                .filter(|s| !s.is_empty())
                .map_or(0., |s| s.chars().take(32).count() as f32 * 7. + 34.)
        };
        let mut grid = vec![align; nodes.len()];
        if align {
            for i in 1..nodes.len() {
                let parent = nodes[i].parent.unwrap();
                let t = &doc.topics[nodes[i].i];
                if parent != 0 {
                    nodes[i].side = nested_side(nodes[parent].side, t);
                }
                grid[i] = grid[parent]
                    && (parent == 0 || nodes[i].side == nodes[parent].side)
                    && !(t.fields.get("pinned").is_some_and(|v| v == true)
                        || matches!(t.string("kind"), Some("floating" | "callout" | "summary")));
                if grid[i] {
                    let depth = t.depth - doc.topics[root].depth;
                    if depth == columns.len() {
                        columns.push([0.; 2]);
                        gaps.push([0.; 2]);
                    }
                    let gap = &mut gaps[depth][usize::from(nodes[i].side > 0.)];
                    *gap = gap.max(note_width(t));
                    let width = &mut columns[depth][usize::from(nodes[i].side > 0.)];
                    *width = width.max(nodes[i].rect.width());
                }
            }
        }
        for i in 0..nodes.len() {
            let p = nodes[i].rect;
            let parent_side = nodes[i].side;
            if i != 0 {
                for &j in &children[i] {
                    nodes[j].side = nested_side(parent_side, &doc.topics[nodes[j].i]);
                }
            }
            for side in [-1., 1.] {
                let sum = children[i]
                    .iter()
                    .filter(|&&j| nodes[j].side == side)
                    .map(|&j| span[j])
                    .sum::<f32>();
                let mut y = p.center().y - sum / 2.;
                for &j in &children[i] {
                    let n = &mut nodes[j];
                    if n.side != side {
                        continue;
                    }
                    let label_space = if grid[j] {
                        gaps[doc.topics[n.i].depth - doc.topics[root].depth][usize::from(side > 0.)]
                    } else {
                        note_width(&doc.topics[n.i])
                    };
                    let gap = label_space.max(if compact {
                        if i == 0 { 60. } else { 28. }
                    } else if i == 0 {
                        112.
                    } else {
                        50.
                    });
                    let parent_extent = if grid[j] {
                        let d = doc.topics[n.i].depth - doc.topics[root].depth;
                        columns[d - 1][usize::from(side > 0.)] - p.width() / 2.
                    } else {
                        p.width() / 2.
                    };
                    let x = p.center().x + (parent_extent + n.rect.width() / 2. + gap) * side;
                    let mut center = pos2(x, y + span[j] / 2.);
                    let t = &doc.topics[n.i];
                    if (t
                        .fields
                        .get("pinned")
                        .and_then(|v| v.as_bool())
                        .unwrap_or(false)
                        || matches!(t.string("kind"), Some("floating" | "callout")))
                        && let Some(a) = t.fields.get("pos").and_then(|v| v.as_array())
                        && a.len() == 2
                    {
                        let x = a[0].as_f64().unwrap_or(0.) as f32;
                        let reference_side = match t.string("posSide") {
                            Some("left") => -1.,
                            Some("right") => 1.,
                            _ => x.signum(),
                        };
                        let x = if i != 0 && t.string("kind") != Some("floating") {
                            x * reference_side * parent_side
                        } else {
                            x
                        };
                        center = p.center() + vec2(x, a[1].as_f64().unwrap_or(0.) as f32);
                    }
                    let manual_position = t.fields.get("pinned")
                        == Some(&serde_json::Value::Bool(true))
                        && !matches!(t.string("kind"), Some("floating" | "callout" | "summary"));
                    if (i == 0 || !balanced && manual_position) && center.x != p.center().x {
                        n.side = (center.x - p.center().x).signum();
                    }
                    n.rect = Rect::from_center_size(center, n.rect.size());
                    y += span[j];
                }
            }
        }
        layouts::arrange(doc, &mut nodes, &children);
        if balanced && matches!(arrangement, "left" | "right") {
            layouts::balance_one_side(doc, &mut nodes, &children[0], compact);
        }
        layouts::separate_subtrees(doc, &mut nodes, &children);
        let (decorations, extra) = layouts::decorate(doc, &mut nodes);
        graph::place(doc, &mut nodes, graph_members);
        let connector_bends = geometry::sibling_bends(doc, &nodes);
        let mut bounds = nodes.iter().fold(extra, |b, n| b.union(n.rect));
        let relations = relations::build(doc, &nodes, &mut bounds);
        let folded_links = relations::folded_links(doc, &nodes);
        Self {
            nodes,
            folded_links,
            connector_bends,
            decorations,
            relations,
            bounds,
        }
    }
}
#[derive(Clone, Copy)]
pub struct View {
    pub zoom: f32,
    pub pan: Vec2,
    pub fit: bool,
}
impl Default for View {
    fn default() -> Self {
        Self {
            zoom: 1.,
            pan: Vec2::ZERO,
            fit: true,
        }
    }
}
impl View {
    pub fn frame(&mut self, r: Rect, b: Rect) {
        let pad = if r.width() < 640. { 32. } else { 105. };
        self.zoom = ((r.width() - pad) / b.width())
            .min((r.height() - pad) / b.height())
            .clamp(0.08, 1.15);
        self.pan = -b.center().to_vec2() * self.zoom;
    }
    pub fn pos(&self, r: Rect, p: Pos2) -> Pos2 {
        r.center() + self.pan + p.to_vec2() * self.zoom
    }
    pub fn rect(&self, r: Rect, n: Rect) -> Rect {
        Rect::from_center_size(self.pos(r, n.center()), n.size() * self.zoom)
    }
    pub fn zoom_at(&mut self, r: Rect, p: Pos2, mul: f32) {
        let before = self.zoom;
        self.zoom = (self.zoom * mul).clamp(0.05, 4.);
        let delta = p - r.center();
        self.pan = delta - (delta - self.pan) * (self.zoom / before);
        self.fit = false;
    }
}
pub fn themed_color(doc: &Document, key: &str) -> Option<Color32> {
    parse_color(doc.style.get("canvas")?.get(key)?.as_str()?)
}
pub fn dark_appearance(doc: &Document, fallback: bool) -> bool {
    doc.style
        .get("canvas")
        .and_then(|v| v["dark"].as_bool())
        .unwrap_or(fallback)
}
pub fn background(doc: &Document, dark: bool) -> Color32 {
    if dark && themed_color(doc, "surface").is_none() {
        Color32::from_rgb(25, 33, 32)
    } else {
        themed_color(doc, "fill").unwrap_or(Color32::from_rgb(244, 242, 233))
    }
}
fn pt(p: Pos2) -> (f64, f64) {
    (p.x as f64, p.y as f64)
}
pub fn scene(doc: &Document, layout: &Layout, view: View, r: Rect, ppp: f32, dark: bool) -> Scene {
    let mut scene = Scene::new();
    let tr = Affine::scale(ppp as f64)
        * Affine::translate(pt(r.center() + view.pan - r.min.to_vec2()))
        * Affine::scale(view.zoom as f64);
    let pattern = doc.style.get("canvas").and_then(|v| v["pattern"].as_str());
    if matches!(pattern, Some("grid" | "linen" | "ruled")) {
        let linen = pattern == Some("linen");
        let step = if linen { 4. } else { 22. };
        let mut path = BezPath::new();
        for i in 0..=(r.height() / step) as i32 {
            let y = (view.pan.y.rem_euclid(step) + i as f32 * step) as f64;
            path.move_to((0., y));
            path.line_to((r.width() as f64, y));
        }
        if pattern != Some("ruled") {
            for i in 0..=(r.width() / step) as i32 {
                let x = (view.pan.x.rem_euclid(step) + i as f32 * step) as f64;
                path.move_to((x, 0.));
                path.line_to((x, r.height() as f64));
            }
        }
        let shade = if dark { 235 } else { 49 };
        let c = Color::from_rgba8(shade, shade, shade, if linen { 12 } else { 25 });
        scene.stroke(&Stroke::new(0.8), Affine::scale(ppp as f64), c, None, &path);
    }
    if pattern == Some("dots") {
        let bg = background(doc, dark);
        let luminance =
            0.2126 * f32::from(bg.r()) + 0.7152 * f32::from(bg.g()) + 0.0722 * f32::from(bg.b());
        let shade = if luminance > 128. { 0 } else { 255 };
        let dot = Color::from_rgba8(shade, shade, shade, 89);
        let step = 16.;
        let x0 = view.pan.x.rem_euclid(step);
        let y0 = view.pan.y.rem_euclid(step);
        let mut dots = BezPath::new();
        for x in 0..=(r.width() / step).ceil() as i32 {
            for y in 0..=(r.height() / step).ceil() as i32 {
                let center = ((x0 + x as f32 * step) as f64, (y0 + y as f32 * step) as f64);
                dots.extend(Circle::new(center, 1.25).path_elements(0.1));
            }
        }
        scene.fill(Fill::NonZero, Affine::scale(ppp as f64), dot, None, &dots);
    }
    for n in &layout.nodes {
        if doc.topics[n.i].graph_open() && view.rect(r, n.rect).intersects(r) {
            let (path, _) = outline("rounded", n.rect, false);
            scene.fill(
                Fill::NonZero,
                tr,
                vc(n.color.gamma_multiply(0.085)),
                None,
                &path,
            );
            scene.stroke(
                &Stroke::new(1.6).with_dashes(0., [7., 5.]),
                tr,
                vc(n.color),
                None,
                &path,
            );
        }
    }
    for a in &layout.decorations {
        let mut stroke = Stroke::new(1.8);
        if a.dashed {
            stroke = stroke.with_dashes(0., [6., 4.]);
        }
        scene.stroke(&stroke, tr, vc(a.color), None, &a.path);
    }
    for n in &layout.nodes {
        let Some(parent) = n.parent else { continue };
        if doc.topics[n.i].string("kind") == Some("floating") {
            continue;
        }
        let p = layout.nodes[parent].rect;
        if !view.rect(r, p.union(n.rect)).expand(8.).intersects(r) {
            continue;
        }
        let Some(edge) = connector(doc, layout, n) else {
            continue;
        };
        let mut paint = n.color;
        if let Some(cfg) = doc.style.get("connectors") {
            paint = color(&cfg["color"], paint)
                .gamma_multiply(cfg["opacity"].as_f64().unwrap_or(1.).clamp(0., 1.) as f32);
        }
        if edge.filled {
            let paint = if edge.tail {
                node_fill(doc, n, dark)
            } else {
                paint
            };
            scene.fill(Fill::NonZero, tr, vc(paint), None, &edge.path);
        } else {
            let mut stroke = Stroke::new(edge.width);
            if edge.dashed {
                stroke = stroke.with_dashes(0., [5., 4.]);
            }
            scene.stroke(&stroke, tr, vc(paint), None, &edge.path);
        }
    }
    for link in &layout.relations {
        let mut stroke = Stroke::new(link.width);
        if link.dashed {
            stroke = stroke.with_dashes(0., [5., 4.]);
        }
        scene.stroke(&stroke, tr, vc(link.color), None, &link.path);
        scene.fill(Fill::NonZero, tr, vc(link.color), None, &link.markers);
    }
    for n in &layout.nodes {
        let t = &doc.topics[n.i];
        let rc = n.rect;
        if !view.rect(r, rc).expand(3.).intersects(r) {
            continue;
        }
        let root = n.parent.is_none();
        let k = shape(doc, t);
        if k == "none" || t.graph_open() {
            continue;
        }
        let (body, filled) = outline(k, rc, root);
        if !filled
            || doc
                .style
                .get("canvas")
                .is_some_and(|v| v["wireframe"] == true)
                && t.string("kind") != Some("callout")
        {
            scene.stroke(&Stroke::new(1.2), tr, vc(n.color), None, &body);
            continue;
        }
        let fill = if t.embedded()
            && let Some(parent) = n.parent
        {
            table_background(node_fill(doc, &layout.nodes[parent], dark))
        } else {
            node_fill(doc, n, dark)
        };
        scene.fill(Fill::NonZero, tr, vc(fill), None, &body);
        if root {
            scene.stroke(
                &Stroke::new(1.2),
                tr,
                vc(mix(n.color, fill, 0.5)),
                None,
                &body,
            );
        }
    }
    scene
}
/// Keep the parent color on the cells and recess the surrounding surface.
pub(crate) fn table_background(fill: Color32) -> Color32 {
    let luma = (54 * fill.r() as u16 + 183 * fill.g() as u16 + 19 * fill.b() as u16) / 256;
    if luma >= 150 {
        Color32::from_rgb(228, 235, 244)
    } else {
        Color32::from_rgb(19, 26, 38)
    }
}
pub fn node_fill(doc: &Document, n: &Node, dark: bool) -> Color32 {
    topic_fill(doc, &doc.topics[n.i], n.color, n.parent.is_none(), dark)
}
pub(crate) fn topic_fill(
    doc: &Document,
    topic: &Topic,
    branch: Color32,
    root: bool,
    dark: bool,
) -> Color32 {
    let default = if let Some(surface) = themed_color(doc, "surface") {
        mix(branch, surface, if root { 0.22 } else { 0.12 })
    } else if dark {
        mix(branch, Color32::from_rgb(22, 29, 28), 0.25)
    } else if root {
        Color32::from_rgb(229, 238, 226)
    } else {
        mix(branch, Color32::from_rgb(255, 254, 250), 0.21)
    };
    style(doc, topic, "fill").map_or(default, |v| color(v, default))
}
pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let f = |x: u8, y: u8| (x as f32 * t + y as f32 * (1. - t)) as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub struct GpuCanvas {
    state: RenderState,
    renderer: vello::Renderer,
    target: Option<([u32; 2], wgpu::TextureView, egui::TextureId)>,
}
impl GpuCanvas {
    pub fn new(state: RenderState) -> Result<Self, String> {
        let renderer = vello::Renderer::new(
            &state.device,
            vello::RendererOptions {
                antialiasing_support: vello::AaSupport::area_only(),
                num_init_threads: std::num::NonZeroUsize::new(2),
                ..Default::default()
            },
        )
        .map_err(|e| e.to_string())?;
        Ok(Self {
            state,
            renderer,
            target: None,
        })
    }
    pub fn render(
        &mut self,
        scene: &Scene,
        size: [u32; 2],
        bg: Color32,
    ) -> Result<egui::TextureId, String> {
        let [width, height] = size;
        let state = &self.state;
        if self.target.as_ref().is_none_or(|(s, _, _)| s != &size) {
            if let Some((_, _, id)) = self.target.take() {
                state.renderer.write().free_texture(&id);
            }
            let texture = state.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("BigThoughts canvas"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            let v = texture.create_view(&Default::default());
            let id = state.renderer.write().register_native_texture(
                &state.device,
                &v,
                wgpu::FilterMode::Linear,
            );
            self.target = Some((size, v, id));
        }
        let (_, v, id) = self.target.as_ref().unwrap();
        self.renderer
            .render_to_texture(
                &state.device,
                &state.queue,
                scene,
                v,
                &vello::RenderParams {
                    base_color: vc(bg),
                    width,
                    height,
                    antialiasing_method: vello::AaConfig::Area,
                },
            )
            .map_err(|e| e.to_string())?;
        Ok(*id)
    }
}
impl Drop for GpuCanvas {
    fn drop(&mut self) {
        if let Some((_, _, id)) = self.target.take() {
            self.state.renderer.write().free_texture(&id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagram_aspect_ratio_changes_node_height_and_branch_layout() {
        let mut doc = Document::new();
        doc.insert(
            1,
            1,
            "Dependencies\n\n```mermaid\nflowchart LR\n A --> B --> C\n```\n",
        );
        doc.insert(2, 1, "Next topic");
        doc.style
            .insert("layout".into(), serde_json::json!({"direction":"right"}));
        let wide = Layout::with_measurements(
            &doc,
            0,
            None,
            None,
            None,
            None,
            Some(&|_, _| Some(vec2(500., 50.))),
        );
        let tall = Layout::with_measurements(
            &doc,
            0,
            None,
            None,
            None,
            None,
            Some(&|_, _| Some(vec2(100., 250.))),
        );
        assert!(wide.nodes[1].rect.height() < 100.);
        assert!(tall.nodes[1].rect.height() > 250.);
        assert!((wide.nodes[2].rect.center().y - tall.nodes[2].rect.center().y).abs() > 20.);
        assert!(wide.nodes[1].drawing_width.unwrap() > tall.nodes[1].drawing_width.unwrap());
    }
    #[test]
    fn filtered_layout_rules_and_numbering_are_nondestructive() {
        use serde_json::json;
        let mut d = Document::new();
        d.insert(1, 1, "Parent");
        d.insert(2, 2, "Source");
        d.insert(3, 1, "Other");
        d.topics[0]
            .fields
            .insert("numbering".into(), json!("decimal"));
        d.topics[1].fields.insert("folded".into(), json!(true));
        d.topics[2]
            .fields
            .insert("task".into(), json!({"priority":2}));
        d.style.insert(
            "rules".into(),
            json!([{"when":"priority=2","set":{"fontScale":1.5,"shape":"oval"}}]),
        );
        d.style
            .insert("filter".into(), json!({"query":"priority=2 !done=true"}));
        let l = Layout::build(&d, 0);
        assert_eq!(l.nodes.len(), 3);
        assert_eq!(l.nodes[2].preview.as_deref(), Some("1.1 Source"));
        assert_eq!(text_size(&d, &d.topics[2]), 22.5);
        assert_eq!(shape(&d, &d.topics[2]), "oval");
        d.style.clear();
        assert!(d.topics[1].folded());
        assert_eq!(text_size(&d, &d.topics[2]), 15.);
    }
    #[test]
    fn layout_modes_annotations_and_relations() {
        use serde_json::json;
        let mut d = Document::new();
        for (depth, name) in [
            (1, "One"),
            (2, "Child"),
            (1, "Two"),
            (1, "Three"),
            (1, "Summary"),
        ] {
            d.insert(d.topics.len(), depth, name);
        }
        d.topics[1].fields.insert("boundary".into(), json!(true));
        for i in [1, 3] {
            d.topics[i].fields.insert("group".into(), json!("a"));
        }
        let members = json!([d.topics[1].id(), d.topics[3].id()]);
        d.topics[5].fields.insert("members".into(), members);
        d.topics[5].fields.insert("kind".into(), json!("summary"));
        d.links.push(json!({"from":d.topics[1].id(),"to":d.topics[3].id(),"start":"ball","end":"arrow","bend":[23,17]}));
        for mode in [
            "horizontal",
            "vertical",
            "topDown",
            "fishbone",
            "up",
            "down",
            "outline",
        ] {
            d.style
                .insert("layout".into(), json!({"mode":mode,"direction":"right"}));
            let l = Layout::build(&d, 0);
            assert!(l.bounds.is_finite());
            assert!(l.decorations.len() >= 3);
            let edge = &l.relations[0];
            assert!(edge.near(edge.mid, 1.));
            assert!(!edge.markers.elements().is_empty());
            if mode == "fishbone" {
                assert!(l.nodes[1].rib.is_some());
            }
            if mode == "topDown" {
                assert!(l.nodes[2].rect.top() > l.nodes[1].rect.bottom());
            }
        }
    }
    #[test]
    fn callout_tail_and_document_survive_round_trip() {
        use serde_json::json;
        let mut d = Document::new();
        d.insert(1, 1, "");
        d.insert(2, 2, "Fresh water");
        d.topics[1].fields.insert(
            "style".into(),
            json!({"shape":"diamond","connector":"elbow"}),
        );
        d.topics[1]
            .fields
            .insert("connectorNote".into(), json!("contains"));
        d.topics[2].fields.insert("kind".into(), json!("callout"));
        d.topics[2]
            .fields
            .insert("style".into(), json!({"shape":"pill","fill":"#F6E6AA"}));
        d.notes.push(crate::document::Note {
            id: d.topics[1].id().to_string(),
            title: String::new(),
            body: "# **Fish**\n\n$$x^2$$".into(),
        });
        let mut d = crate::records::parse(&crate::records::encode(&d).unwrap()).unwrap();
        assert_eq!(d.topics[1].string("connectorNote"), Some("contains"));
        for pos in [[180, -120], [-180, 120], [0, 160], [220, 0]] {
            d.topics[2].fields.insert("pos".into(), json!(pos));
            let l = Layout::build(&d, 0);
            assert_eq!(l.nodes[1].preview.as_deref(), Some("Fish"));
            let main = connector(&d, &l, &l.nodes[1]).unwrap();
            assert!(!main.filled && !main.dashed);
            let edge = connector(&d, &l, &l.nodes[2]).unwrap();
            assert!(edge.tail && edge.filled && !edge.dashed);
            assert_eq!(edge.path.elements().len(), 4);
            assert_eq!(hex(node_fill(&d, &l.nodes[2], false)), "#F6E6AA");
            assert!(!l.nodes[1].rect.contains(edge.label));
            assert!(!l.nodes[2].rect.contains(edge.label));
        }
    }
    #[test]
    fn multiline_draft_reserves_blank_and_trailing_lines() {
        let mut d = Document::new();
        d.topics[0].title = "First line".into();
        let single = Layout::build(&d, 0).nodes[0].rect;
        let title = "First line\n\nSecond\n";
        let editing = Layout::with_draft(&d, 0, Some((0, title))).nodes[0].rect;
        assert_eq!(single.width(), editing.width());
        assert!(editing.height() >= single.height() + 3. * text_size(&d, &d.topics[0]));
        d.topics[0].title = title.into();
        let reopened = crate::records::parse(&crate::records::encode(&d).unwrap()).unwrap();
        assert_eq!(reopened.topics[0].title, title);
        assert_eq!(Layout::build(&reopened, 0).nodes[0].rect, editing);
    }
    #[test]
    fn align_levels_uses_widest_topic_and_keeps_pins() {
        let mut d = Document::new();
        for (depth, title) in [
            (1, "A"),
            (2, "A long child label for the grid"),
            (1, "A substantially wider parent topic"),
            (2, "B"),
            (1, "Pin"),
        ] {
            d.insert(d.topics.len(), depth, title);
        }
        d.topics[5].fields.insert("pinned".into(), true.into());
        d.topics[5]
            .fields
            .insert("pos".into(), serde_json::json!([432., 567.]));
        for direction in ["left", "right"] {
            d.style
                .insert("layout".into(), serde_json::json!({"direction":direction}));
            let loose = Layout::build(&d, 0);
            assert_ne!(
                loose.nodes[1].rect.center().x,
                loose.nodes[3].rect.center().x
            );
            d.style.get_mut("layout").unwrap()["alignLevels"] = true.into();
            d.style.get_mut("layout").unwrap()["curve"] = serde_json::json!(0.7);
            let l = Layout::build(&d, 0);
            let edge = |i: usize| {
                if direction == "left" {
                    l.nodes[i].rect.right()
                } else {
                    l.nodes[i].rect.left()
                }
            };
            assert_eq!(edge(1), edge(3));
            assert_eq!(edge(2), edge(4));
            assert!((edge(2) - edge(1)).abs() >= l.nodes[3].rect.width() + 49.);
            assert_eq!(l.nodes[5].rect.center(), pos2(432., 567.));
        }
    }
    #[test]
    fn vertical_alignment_reserves_rows_for_unequal_heights() {
        let mut d = Document::new();
        for (depth, title) in [
            (1, "A\nTall\nTopic"),
            (2, "A child"),
            (1, "B"),
            (2, "B child"),
        ] {
            d.insert(d.topics.len(), depth, title);
        }
        d.style.insert(
            "layout".into(),
            serde_json::json!({"mode":"topDown","alignLevels":true}),
        );
        let l = Layout::build(&d, 0);
        assert!((l.nodes[1].rect.top() - l.nodes[3].rect.top()).abs() < 0.001);
        assert!((l.nodes[2].rect.top() - l.nodes[4].rect.top()).abs() < 0.001);
        assert!(l.nodes[2].rect.top() > l.nodes[1].rect.bottom());
    }
    #[test]
    fn switching_to_both_sides_mirrors_nested_offsets() {
        let mut d = Document::new();
        for (depth, title) in [(1, "Right"), (1, "Other"), (2, "Child"), (3, "Grandchild")] {
            d.insert(d.topics.len(), depth, title);
        }
        d.topics[2].fields.insert("side".into(), "left".into());
        for i in [3, 4] {
            d.topics[i].fields.insert("pinned".into(), true.into());
            d.topics[i]
                .fields
                .insert("pos".into(), serde_json::json!([205, 20]));
        }
        d.style.insert(
            "layout".into(),
            serde_json::json!({"direction":"right","balanced":false}),
        );
        let right = Layout::build(&d, 0);
        d.style.get_mut("layout").unwrap()["direction"] = "balanced".into();
        let both = Layout::build(&d, 0);
        for i in [3, 4] {
            let x = |l: &Layout, j: usize| l.nodes[j].rect.center().x;
            assert!((x(&right, i) - x(&right, i - 1) - 205.).abs() < 0.001);
            assert!((x(&both, i) - x(&both, i - 1) + 205.).abs() < 0.001);
        }
    }
    #[test]
    fn nearby_subtrees_make_room_for_dragged_topics() {
        let mut d = Document::new();
        for (depth, title) in [(1, "Parent"), (2, "Moved"), (2, "Nearby"), (3, "Child")] {
            d.insert(d.topics.len(), depth, title);
        }
        for aligned in [false, true] {
            d.topics[2].fields.remove("pinned");
            d.topics[2].fields.remove("pos");
            d.style.insert(
                "layout".into(),
                serde_json::json!({"alignLevels":aligned,"lastMoved":d.topics[2].id()}),
            );
            let l = Layout::build(&d, 0);
            let center = l.nodes[3].rect.center();
            let p = center - l.nodes[1].rect.center();
            d.topics[2]
                .fields
                .insert("pos".into(), serde_json::json!([p.x, p.y]));
            d.topics[2].fields.insert("pinned".into(), true.into());
            let moved = Layout::build(&d, 0);
            assert_eq!(moved.nodes[2].rect.center(), center);
            assert!(!moved.nodes[2].rect.intersects(moved.nodes[3].rect));
            assert_eq!(moved.nodes[3].rect.center().x, center.x);
            assert_eq!(
                moved.nodes[4].rect.center() - moved.nodes[3].rect.center(),
                l.nodes[4].rect.center() - l.nodes[3].rect.center()
            );
        }
    }
    #[test]
    fn one_sided_balance_packs_visible_subtrees_without_moving_pins() {
        let mut d = Document::new();
        for (depth, title) in [
            (1, "A"),
            (2, "A child\nTall"),
            (2, "A second child"),
            (1, "B"),
            (1, "C"),
        ] {
            d.insert(d.topics.len(), depth, title);
        }
        for (direction, side) in [("left", -1.), ("right", 1.)] {
            d.style.insert(
                "layout".into(),
                serde_json::json!({"direction":direction,"balanced":true}),
            );
            let l = Layout::build(&d, 0);
            let a = l.nodes[1..=3]
                .iter()
                .fold(Rect::NOTHING, |r, n| r.union(n.rect));
            let b = l.nodes[4].rect;
            let c = l.nodes[5].rect;
            assert!(l.nodes[1..].iter().all(|n| n.side == side));
            assert!((b.top() - a.bottom() - 28.).abs() < 0.001);
            assert!((c.top() - b.bottom() - 28.).abs() < 0.001);
            assert!((a.top() + c.bottom()).abs() < 0.001);
            d.topics[5].fields.insert("pinned".into(), true.into());
            d.topics[5]
                .fields
                .insert("pos".into(), serde_json::json!([side * 300., 0.]));
            let l = Layout::build(&d, 0);
            assert_eq!(l.nodes[5].rect.center(), pos2(side * 300., 0.));
            assert!(
                l.nodes[1..=4]
                    .iter()
                    .all(|n| !n.rect.intersects(l.nodes[5].rect))
            );
            d.topics[5].fields.remove("pinned");
            d.topics[5].fields.remove("pos");
        }
    }
    #[test]
    fn palette_follows_creation_through_moves_deletion_and_reopening() {
        let mut d = Document::new();
        for name in ["A", "B", "C"] {
            d.insert(d.topics.len(), 1, name);
        }
        let colors = |d: &Document| {
            Layout::build(d, 0)
                .nodes
                .into_iter()
                .map(|n| (d.topics[n.i].title.clone(), n.color))
                .collect::<HashMap<_, _>>()
        };
        let original = colors(&d);
        d.topics[1..].rotate_left(1);
        assert_eq!(colors(&d), original);
        d.topics.remove(2);
        let mut d = Document::parse(&d.save_text(None).unwrap()).unwrap();
        d.insert(1, 1, "D");
        let after = colors(&d);
        assert_eq!(after["A"], original["A"]);
        assert_eq!(after["B"], original["B"]);
        assert_eq!(
            after["D"],
            parse_color(PALETTE[branch_palette_slot(3, PALETTE.len(), true)]).unwrap()
        );
        d.insert(2, 2, "Section");
        d.insert(3, 3, "Leaf");
        d.insert(4, 2, "Sibling");
        d.topics[2].fields.insert(
            "style".into(),
            serde_json::json!({"stroke":"#132547","fill":"#DCDAFA"}),
        );
        let layout = Layout::build(&d, 0);
        let nodes = &layout.nodes;
        assert_eq!(nodes[2].color, parse_color("#132547").unwrap());
        assert_eq!(nodes[3].color, nodes[2].color);
        assert_eq!(nodes[4].color, nodes[1].color);
        assert_eq!(
            node_fill(&d, &nodes[2], false),
            parse_color("#DCDAFA").unwrap()
        );
        assert_ne!(
            node_fill(&d, &nodes[3], false),
            node_fill(&d, &nodes[2], false)
        );
    }
    #[test]
    fn both_sides_get_the_full_palette_without_recoloring_filtered_neighbors() {
        let mut d = Document::new();
        d.style
            .insert("layout".into(), serde_json::json!({"balanced":false}));
        for i in 1..=12 {
            d.insert(i, 1, if i % 3 == 0 { "Hide" } else { "Keep" });
            d.topics[i].fields.insert(
                "side".into(),
                if i % 2 == 0 {
                    "left".into()
                } else {
                    "right".into()
                },
            );
        }
        let all = Layout::build(&d, 0);
        for side in [-1., 1.] {
            let colors: std::collections::HashSet<_> = all
                .nodes
                .iter()
                .filter(|n| n.parent == Some(0) && n.side == side)
                .map(|n| n.color)
                .collect();
            assert_eq!(colors.len(), PALETTE.len());
        }
        d.style
            .insert("filter".into(), serde_json::json!({"query":"Keep"}));
        let subset = Layout::build(&d, 0);
        assert_eq!(subset.nodes.len(), 9);
        for n in &subset.nodes {
            assert_eq!(
                n.color,
                all.nodes.iter().find(|a| a.i == n.i).unwrap().color
            );
        }
    }

    #[test]
    fn balance_uses_visible_subtrees_not_branch_count() {
        let mut d = Document::new();
        for k in 0..4 {
            let i = d.insert(d.topics.len(), 1, "Branch");
            d.topics[i].fields.insert("side".into(), "left".into());
            if k == 0 {
                for _ in 0..10 {
                    d.insert(d.topics.len(), 2, "Leaf");
                }
            }
        }
        let sides = |d: &Document| {
            Layout::build(d, 0)
                .nodes
                .into_iter()
                .filter(|n| n.parent == Some(0))
                .map(|n| n.side)
                .collect::<Vec<_>>()
        };
        assert_eq!(sides(&d), vec![-1., 1., 1., 1.]);
        d.topics[1].fields.insert("folded".into(), true.into());
        assert_eq!(sides(&d), vec![-1., 1., -1., 1.]);
        d.style
            .insert("layout".into(), serde_json::json!({"balanced":false}));
        assert_eq!(sides(&d), vec![-1.; 4]);
    }
    #[test]
    fn level_defaults_and_sides() {
        let mut doc = Document::parse(include_str!("../docs/examples/estuary.md")).unwrap();
        doc.style.get_mut("levels").unwrap()["1"]["fontSize"] = serde_json::json!(21);
        assert_eq!(text_size(&doc, &doc.topics[1]), 21.);
        doc.topics[1]
            .fields
            .insert("style".into(), serde_json::json!({"fontSize":17}));
        assert_eq!(text_size(&doc, &doc.topics[1]), 17.);
        for (direction, side) in [("left", -1.), ("right", 1.)] {
            doc.style.get_mut("layout").unwrap()["direction"] = direction.into();
            let l = Layout::build(&doc, 0);
            assert!(l.nodes[1..].iter().all(|n| n.side == side));
        }
    }
    #[test]
    fn large_illustrated_layout() {
        let mut doc = Document::new();
        for i in 0..10000 {
            doc.topics.push(Topic {
                depth: if i % 100 == 0 { 1 } else { 2 },
                title: format!("Site {i}"),
                checked: None,
                fields:
                    serde_json::json!({"id":format!("n{i}"),"graphic":format!("map.media/{i}.png")})
                        .as_object()
                        .unwrap()
                        .clone(),
            });
        }
        let start = std::time::Instant::now();
        let l = Layout::build(&doc, 0);
        eprintln!(
            "10,001 topics including 10,000 image slots: {:?}",
            start.elapsed()
        );
        assert_eq!(l.nodes.len(), 10001);
        assert!(l.bounds.is_finite());
        assert_eq!(
            l.nodes
                .iter()
                .filter(|n| n.parent == Some(0) && n.side < 0.)
                .count(),
            50
        );
    }
    #[test]
    fn fold_and_fit() {
        let mut doc = Document::parse(include_str!("../docs/examples/estuary.md")).unwrap();
        let l = Layout::build(&doc, 0);
        assert_eq!(l.nodes.len(), 23);
        for a in &l.nodes {
            for b in &l.nodes {
                if a.i != b.i {
                    assert!(!a.rect.intersects(b.rect));
                }
            }
        }
        doc.topics[1].fields.insert("folded".into(), true.into());
        assert_eq!(Layout::build(&doc, 0).nodes.len(), 20);
        let r = Rect::from_min_size(Pos2::ZERO, vec2(420., 720.));
        let mut v = View::default();
        v.frame(r, l.bounds);
        assert!(r.contains_rect(v.rect(r, l.bounds)));
        let p = pos2(200., 260.);
        let world = (p - r.center() - v.pan) / v.zoom;
        v.zoom_at(r, p, 1.5);
        assert!((v.pos(r, world.to_pos2()) - p).length() < 0.01);
    }
}
