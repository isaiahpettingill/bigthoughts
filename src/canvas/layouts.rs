use super::*;
use serde_json::Value;

pub fn matches(t: &Topic, query: &str) -> bool {
    query.split_whitespace().all(|word| {
        let (negative, term) = word.strip_prefix('!').map_or((false, word), |v| (true, v));
        let term = term.to_lowercase();
        let task = t.fields.get("task");
        let hit = if let Some((key, value)) = term.split_once('=') {
            match key {
                "level" => value.parse::<usize>() == Ok(t.depth),
                "done" => t.checked == value.parse::<bool>().ok() && t.checked.is_some(),
                "tag" => t
                    .fields
                    .get("tags")
                    .and_then(Value::as_array)
                    .is_some_and(|a| {
                        a.iter()
                            .any(|x| x.as_str().is_some_and(|s| s.to_lowercase() == value))
                    }),
                "text" => t.title.to_lowercase().contains(value),
                "kind" => t.string("kind") == Some(value),
                _ => task
                    .and_then(|v| v.get(key))
                    .is_some_and(|v| v.to_string().trim_matches('"').to_lowercase() == value),
            }
        } else {
            t.title.to_lowercase().contains(&term)
                || ["tags", "task"].iter().any(|k| {
                    t.fields
                        .get(*k)
                        .is_some_and(|v| v.to_string().to_lowercase().contains(&term))
                })
        };
        hit != negative
    })
}
pub(super) fn visible(doc: &Document, root: usize, end: usize) -> Option<Vec<bool>> {
    let f = doc.style.get("filter")?;
    let q = f["query"].as_str().unwrap_or_default();
    let mut show = vec![false; end];
    let mut parent = vec![root; end];
    let mut stack = Vec::new();
    let mut hidden = None;
    for i in root..end {
        let t = &doc.topics[i];
        let d = t.depth - doc.topics[root].depth;
        if hidden.is_some_and(|h| d > h) {
            continue;
        }
        hidden = None;
        if i != root
            && ((f["completed"] == true && t.checked == Some(true))
                || (f["callouts"] == true && t.string("kind") == Some("callout")))
        {
            hidden = Some(d);
            continue;
        }
        stack.truncate(d);
        parent[i] = stack.last().copied().unwrap_or(root);
        stack.push(i);
        show[i] = i == root || matches(t, q);
    }
    for i in (root..end).rev() {
        if show[i] {
            show[parent[i]] = true;
        }
    }
    Some(show)
}
fn ordinal(style: &str, mut n: usize) -> String {
    let mut out = String::new();
    match style {
        "letters" => {
            while n > 0 {
                n -= 1;
                out.insert(0, (b'A' + (n % 26) as u8) as char);
                n /= 26;
            }
        }
        "roman" if n < 4000 => {
            for (v, t) in [
                (1000, "M"),
                (900, "CM"),
                (500, "D"),
                (400, "CD"),
                (100, "C"),
                (90, "XC"),
                (50, "L"),
                (40, "XL"),
                (10, "X"),
                (9, "IX"),
                (5, "V"),
                (4, "IV"),
                (1, "I"),
            ] {
                while n >= v {
                    out.push_str(t);
                    n -= v;
                }
            }
        }
        _ => return n.to_string(),
    }
    out
}
pub(super) fn numbering(doc: &Document) -> HashMap<usize, String> {
    let mut numbers = HashMap::new();
    if !doc
        .topics
        .iter()
        .any(|t| t.fields.contains_key("numbering"))
    {
        return numbers;
    }
    let mut counts = Vec::new();
    let mut modes = Vec::new();
    for (i, t) in doc.topics.iter().enumerate() {
        counts.resize(t.depth + 1, 0usize);
        modes.truncate(t.depth);
        counts[t.depth] += 1;
        if let Some(&(start, k)) = modes.last().unwrap_or(&None).as_ref() {
            let label = counts[start..]
                .iter()
                .map(|&n| ordinal(k, n))
                .collect::<Vec<_>>()
                .join(".");
            numbers.insert(i, label);
        }
        let mode = t
            .string("numbering")
            .map(|k| (t.depth + 1, k))
            .or_else(|| modes.last().copied().flatten());
        modes.push(mode);
    }
    numbers
}
fn free(t: &Topic) -> bool {
    t.fields.get("pinned") == Some(&Value::Bool(true))
        || matches!(t.string("kind"), Some("floating" | "callout" | "summary"))
}
pub(super) fn arrange(doc: &Document, nodes: &mut [Node], children: &[Vec<usize>]) {
    let cfg = doc.style.get("layout");
    let mode = cfg.and_then(|v| v["mode"].as_str()).unwrap_or("horizontal");
    let compact = cfg.is_some_and(|v| v["compact"] == true);
    let gap = if compact { 26. } else { 54. };
    let align = cfg.is_some_and(|v| v["alignLevels"] == true);
    let curve = if align {
        0.
    } else {
        cfg.and_then(|v| v["curve"].as_f64())
            .unwrap_or_default()
            .clamp(-1., 1.) as f32
    };
    if mode == "horizontal"
        && curve == 0.
        && !nodes
            .iter()
            .any(|n| doc.topics[n.i].fields.contains_key("layoutMode"))
    {
        return;
    }
    let old: Vec<_> = nodes.iter().map(|n| n.rect.center()).collect();
    let mut heights = HashMap::<usize, f32>::new();
    if align {
        for n in nodes.iter().filter(|n| !free(&doc.topics[n.i])) {
            let h = heights.entry(doc.topics[n.i].depth).or_default();
            *h = h.max(n.rect.height());
        }
    }
    let mut widths = vec![0_f32; nodes.len()];
    for i in (0..nodes.len()).rev() {
        if !free(&doc.topics[nodes[i].i]) {
            widths[i] =
                (nodes[i].rect.width() + 24.).max(children[i].iter().map(|&j| widths[j]).sum());
        }
    }
    let mut modes = vec![mode; nodes.len()];
    let mut outline_y = vec![0.; nodes.len()];
    let mut outline_root = vec![0; nodes.len()];
    let mut vertical = vec![1_f32; nodes.len()];
    for i in 0..nodes.len() {
        let t = &doc.topics[nodes[i].i];
        let k = t.string("layoutMode").unwrap_or(modes[i]);
        if i != 0 && modes[i] == "outline" && !free(t) {
            let root = outline_root[i];
            let r = nodes[root].rect;
            let size = nodes[i].rect.size();
            let left = r.left() + 32. * (t.depth - doc.topics[nodes[root].i].depth) as f32;
            nodes[i].rect = Rect::from_min_size(pos2(left, outline_y[root] + 14.), size);
            outline_y[root] = nodes[i].rect.bottom();
        }
        let p = nodes[i].rect;
        if k == "outline" && (i == 0 || t.string("layoutMode").is_some()) {
            outline_root[i] = i;
            outline_y[i] = p.bottom();
        }
        let mut x = p.left() - gap;
        let mut up = p.center().x;
        let mut down = up;
        let first = i == 0 || t.string("layoutMode").is_some();
        for (row, &j) in children[i].iter().enumerate() {
            let negative = if k == "vertical" && first {
                row % 2 != 0
            } else {
                k != "topDown" && vertical[i] < 0.
            };
            if negative {
                up -= widths[j] / 2.;
            } else {
                down -= widths[j] / 2.;
            }
        }
        for (row, &j) in children[i].iter().enumerate() {
            let n = &mut nodes[j];
            let topic = &doc.topics[n.i];
            modes[j] = k;
            outline_root[j] = outline_root[i];
            let shift = old[j] - old[i];
            let mut c = p.center() + shift;
            if !free(topic) {
                match k {
                    "fishbone" if first => {
                        let direction = if row % 2 == 0 { -1. } else { 1. };
                        vertical[j] = direction;
                        x -= widths[j] / 2.;
                        n.rib = Some(pos2(x, p.center().y));
                        c = pos2(
                            x - 72.,
                            p.center().y + direction * (gap + 75. + n.rect.height() / 2.),
                        );
                        x -= widths[j] / 2.;
                    }
                    "topDown" | "vertical" | "fishbone" => {
                        n.vertical = true;
                        let y = if k == "topDown" {
                            1.
                        } else if first {
                            if row % 2 == 0 {
                                1.
                            } else {
                                -1.
                            }
                        } else {
                            vertical[i]
                        };
                        vertical[j] = y;
                        let offset = if y < 0. { &mut up } else { &mut down };
                        c = pos2(
                            *offset + widths[j] / 2.,
                            p.center().y
                                + y * (if align && !first && k != "fishbone" {
                                    heights
                                        .get(&(topic.depth - 1))
                                        .copied()
                                        .unwrap_or(p.height())
                                        - p.height() / 2.
                                        + n.rect.height() / 2.
                                        + gap
                                } else {
                                    (p.height() + n.rect.height()) / 2. + gap
                                }),
                        );
                        *offset += widths[j];
                    }
                    "outline" => {}
                    "up" | "down" => {
                        c.y += if k == "up" { -1. } else { 1. } * (gap + p.height());
                    }
                    _ => {
                        if i == 0 {
                            c.x += n.side * curve * shift.y.abs().min(500.) * 0.4;
                        }
                    }
                }
            }
            n.rect = Rect::from_center_size(c, n.rect.size());
        }
    }
}

// One-sided maps keep document order and a fixed gap between visible subtrees.
pub(super) fn pack_one_side(doc: &Document, nodes: &mut [Node], branches: &[usize], compact: bool) {
    let root = &doc.topics[nodes[0].i];
    let cfg = doc.style.get("layout");
    let mode = root
        .string("layoutMode")
        .or_else(|| cfg.and_then(|v| v["mode"].as_str()))
        .unwrap_or("horizontal");
    if mode != "horizontal" {
        return;
    }
    let gap = if compact { 12. } else { 28. };
    let mut bounds: Vec<_> = nodes.iter().map(|n| n.rect).collect();
    for i in (1..nodes.len()).rev() {
        if !free(&doc.topics[nodes[i].i]) {
            let parent = nodes[i].parent.unwrap();
            bounds[parent] = bounds[parent].union(bounds[i]);
        }
    }
    let mut stack = branches
        .iter()
        .copied()
        .filter(|&j| !free(&doc.topics[nodes[j].i]))
        .peekable();
    let Some(&first) = stack.peek() else { return };
    let mut obstacles: Vec<_> = branches
        .iter()
        .copied()
        .filter(|&j| {
            nodes[j].side == nodes[first].side
                && doc.topics[nodes[j].i].fields.get("pinned") == Some(&Value::Bool(true))
        })
        .map(|j| bounds[j])
        .collect();
    obstacles.sort_by(|a, b| a.top().total_cmp(&b.top()));
    let mut obstacles = obstacles.into_iter().peekable();
    let height = stack.clone().map(|j| bounds[j].height() + gap).sum::<f32>() - gap;
    let mut y = nodes[0].rect.center().y - height / 2.;
    let mut offsets = vec![0.; nodes.len()];
    for j in stack {
        while let Some(obstacle) = obstacles.peek() {
            if obstacle.top() >= y + bounds[j].height() + gap {
                break;
            }
            y = y.max(obstacle.bottom() + gap);
            obstacles.next();
        }
        offsets[j] = y - bounds[j].top();
        y += bounds[j].height() + gap;
    }
    for i in 1..nodes.len() {
        offsets[i] += offsets[nodes[i].parent.unwrap()];
        let shift = vec2(0., offsets[i]);
        nodes[i].rect = nodes[i].rect.translate(shift);
        if let Some(rib) = &mut nodes[i].rib {
            *rib += shift;
        }
    }
}

pub(super) fn separate_subtrees(doc: &Document, nodes: &mut [Node], children: &[Vec<usize>]) {
    use std::collections::BTreeMap;
    let moved_id = doc
        .style
        .get("layout")
        .and_then(|v| v["lastMoved"].as_str());
    let needs_room = |t: &Topic| free(t) || t.fields.get("reverseSide") == Some(&Value::Bool(true));
    if !nodes.iter().skip(1).any(|n| needs_room(&doc.topics[n.i]))
        || nodes.iter().any(|n| !n.rect.is_finite())
    {
        return;
    }
    let mut bounds: Vec<_> = nodes.iter().map(|n| n.rect).collect();
    let mut offsets = vec![Vec2::ZERO; nodes.len()];
    let mut manual: Vec<_> = nodes.iter().map(|n| needs_room(&doc.topics[n.i])).collect();
    let mut moved: Vec<_> = nodes
        .iter()
        .map(|n| Some(doc.topics[n.i].id()) == moved_id)
        .collect();
    for i in (0..nodes.len()).rev() {
        let siblings = &children[i];
        if siblings.iter().any(|&j| manual[j]) {
            let rows = siblings.iter().any(|&j| nodes[j].vertical);
            let near = |r: Rect| if rows { r.left() } else { r.top() };
            let far = |r: Rect| if rows { r.right() } else { r.bottom() };
            let shift = |d| if rows { vec2(d, 0.) } else { vec2(0., d) };
            let pad = 8.;
            let mut order: Vec<_> = siblings
                .iter()
                .copied()
                .filter(|&j| doc.topics[nodes[j].i].string("kind") != Some("summary"))
                .collect();
            order.sort_by_key(|&j| {
                (
                    if moved[j] {
                        0
                    } else if manual[j] {
                        1
                    } else {
                        2
                    },
                    j,
                )
            });
            let parent = nodes[i].rect;
            let mut placed = BTreeMap::from([(near(parent).floor() as i64, vec![parent])]);
            let mut max_span = far(parent) - near(parent);
            for j in order {
                let r = bounds[j];
                let fit = |sign: f32| {
                    let mut d = 0.;
                    loop {
                        let test = r.translate(shift(d));
                        let collisions = placed
                            .range(
                                (near(test) - pad - max_span).floor() as i64
                                    ..=(far(test) + pad).ceil() as i64,
                            )
                            .flat_map(|(_, boxes)| boxes.iter().copied())
                            .filter(|other| test.expand(pad - 0.01).intersects(*other));
                        let mut next = d;
                        for other in collisions {
                            next = if sign > 0. {
                                next.max(far(other) + pad - near(r))
                            } else {
                                next.min(near(other) - pad - far(r))
                            };
                        }
                        if (next - d).abs() < 0.001 {
                            break d;
                        }
                        d = next;
                    }
                };
                let down = fit(1.);
                let up = if down == 0. { 0. } else { fit(-1.) };
                let d = if down.abs() <= up.abs() { down } else { up };
                offsets[j] += shift(d);
                bounds[j] = r.translate(shift(d));
                max_span = max_span.max(far(r) - near(r));
                placed
                    .entry(near(bounds[j]).floor() as i64)
                    .or_default()
                    .push(bounds[j]);
            }
        }
        for &j in siblings {
            bounds[i] = bounds[i].union(bounds[j]);
            manual[i] |= manual[j];
            moved[i] |= moved[j];
        }
    }
    for i in 1..nodes.len() {
        let inherited = offsets[nodes[i].parent.unwrap()];
        offsets[i] += inherited;
        nodes[i].rect = nodes[i].rect.translate(offsets[i]);
        if let Some(rib) = &mut nodes[i].rib {
            *rib += offsets[i];
        }
    }
}

pub struct Decoration {
    pub path: BezPath,
    pub color: Color32,
    pub dashed: bool,
}
pub(super) fn decorate(doc: &Document, nodes: &mut [Node]) -> (Vec<Decoration>, Rect) {
    let mut bounds = Rect::NOTHING;
    let mut out = Vec::new();
    let mut groups: HashMap<&str, Rect> = HashMap::new();
    let mut sub: Vec<_> = nodes.iter().map(|n| n.rect).collect();
    for i in (0..nodes.len()).rev() {
        if let Some(p) = nodes[i].parent {
            sub[p] = sub[p].union(sub[i]);
        }
    }
    let mut summaries = Vec::new();
    for (i, n) in nodes.iter().enumerate() {
        let t = &doc.topics[n.i];
        if let (Some(rib), Some(parent)) = (n.rib, n.parent) {
            let mut path = BezPath::new();
            path.move_to(pt(nodes[parent].rect.left_center()));
            path.line_to(pt(rib));
            out.push(Decoration {
                path,
                color: nodes[parent].color,
                dashed: false,
            });
        }
        if t.fields.get("boundary") == Some(&Value::Bool(true)) {
            let r = sub[i].expand(15.);
            bounds = bounds.union(r);
            out.push(Decoration {
                path: outline("rounded", r, true).0,
                color: n.color,
                dashed: false,
            });
        }
        if let Some(g) = t.string("group") {
            let r = groups.entry(g).or_insert(Rect::NOTHING);
            *r = r.union(sub[i]);
        }
        if t.string("kind") == Some("summary") && n.parent.is_some() {
            summaries.push(i);
        }
    }
    for r in groups.values() {
        let r = r.expand(11.);
        bounds = bounds.union(r);
        out.push(Decoration {
            path: outline("rounded", r, true).0,
            color: Color32::from_rgb(94, 140, 153),
            dashed: true,
        });
    }
    if !summaries.is_empty() {
        let lookup: HashMap<_, _> = nodes
            .iter()
            .enumerate()
            .map(|(j, n)| (doc.topics[n.i].id(), j))
            .collect();
        for i in summaries {
            let t = &doc.topics[nodes[i].i];
            let Some(ids) = t.fields.get("members").and_then(Value::as_array) else {
                continue;
            };
            let mut members: Vec<_> = ids
                .iter()
                .filter_map(|id| lookup.get(id.as_str()?).copied())
                .filter(|&j| nodes[j].parent == nodes[i].parent)
                .collect();
            members.sort_unstable();
            let (Some(&first), Some(&last)) = (members.first(), members.last()) else {
                continue;
            };
            let mut r = Rect::NOTHING;
            for j in first..=last {
                if j != i
                    && nodes[j].parent == nodes[i].parent
                    && doc.topics[nodes[j].i].string("kind") != Some("summary")
                {
                    r = r.union(sub[j]);
                }
            }
            let side = nodes[first].side;
            let x = r.center().x + side * (r.width() / 2. + 15.);
            let y = r.center().y;
            let tip = pos2(x + side * 17., y);
            let mut path = BezPath::new();
            for end in [r.top(), r.bottom()] {
                path.move_to(pt(pos2(x - side * 9., end)));
                path.quad_to(pt(pos2(x, end)), pt(pos2(x, end + (y - end) * 0.5)));
                path.quad_to(pt(pos2(x, y)), pt(tip));
            }
            let target = tip + vec2(side * (nodes[i].rect.width() / 2. + 8.), 0.);
            let off = target - nodes[i].rect.center();
            let end = doc.branch_end(nodes[i].i);
            for n in &mut nodes[i..] {
                if n.i >= end {
                    break;
                }
                n.rect = n.rect.translate(off);
            }
            out.push(Decoration {
                path,
                color: nodes[i].color,
                dashed: false,
            });
        }
    }
    (out, bounds)
}
