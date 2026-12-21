use super::*;

pub const HEADER: f32 = 48.;
pub const MIN: Vec2 = vec2(330., 210.);
pub const MAX: Vec2 = vec2(6000., 6000.);
fn pair(v: &serde_json::Value) -> Option<Vec2> {
    Some(vec2(v[0].as_f64()? as f32, v[1].as_f64()? as f32))
}
pub fn size(t: &Topic) -> Vec2 {
    pair(&t.fields["graph"]["size"])
        .unwrap_or(vec2(560., 360.))
        .clamp(MIN, MAX)
}
pub fn point(t: &Topic) -> Option<Vec2> {
    pair(t.fields.get("graphPoint")?).map(|v| v.clamp(Vec2::ZERO, Vec2::splat(1.)))
}
// Points are fractions of the legal travel of each node's center. This keeps
// the whole shape inside the frame, even after resizing or editing the text.
pub fn travel(frame: Rect, node: Vec2) -> Rect {
    let start = frame.min + vec2(16., HEADER + 8.) + node * 0.5;
    Rect::from_min_max(start, (frame.max - vec2(16., 24.) - node * 0.5).max(start))
}
pub fn fraction(frame: Rect, node: Vec2, center: Pos2) -> Vec2 {
    let r = travel(frame, node);
    ((center - r.min) / r.size().max(Vec2::splat(1.))).clamp(Vec2::ZERO, Vec2::splat(1.))
}
pub fn slot(index: usize) -> Vec2 {
    // The first six slots form two rows. Subsequent nodes fill the gaps.
    if index < 6 {
        vec2(
            0.08 + 0.42 * (index % 3) as f32,
            0.18 + 0.64 * (index / 3) as f32,
        )
    } else {
        vec2(
            (index as f32 * 0.618034).fract(),
            (index as f32 * 0.414214).fract(),
        )
    }
}
pub(super) fn place(doc: &Document, nodes: &mut Vec<Node>, members: Vec<Node>) {
    let mut count = HashMap::<usize, usize>::new();
    for mut n in members {
        let parent = n.parent.unwrap();
        let area = &nodes[parent];
        let number = count.entry(parent).or_default();
        let at = point(&doc.topics[n.i]).unwrap_or_else(|| slot(*number));
        *number += 1;
        let range = travel(area.rect, n.rect.size());
        n.rect = Rect::from_center_size(range.min + range.size() * at, n.rect.size());
        n.side = area.side;
        nodes.push(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn graph_is_one_layout_branch_with_independent_vertices() {
        let mut d = Document::new();
        d.insert(1, 1, "Network");
        d.topics[1]
            .fields
            .insert("graph".into(), json!({"size":[640,400]}));
        for (i, (x, y)) in [(0., 0.), (1., 1.), (0.3, 0.85)].into_iter().enumerate() {
            let j = d.insert(i + 2, 2, "Vertex");
            d.topics[j]
                .fields
                .insert("graphPoint".into(), json!([x, y]));
        }
        d.topics[3]
            .fields
            .insert("style".into(), json!({"shape":"diamond"}));
        d.insert(5, 1, "Outside");
        for (a, b, marker) in [
            (2, 3, "arrow"),
            (3, 4, "none"),
            (4, 2, "arrow"),
            (5, 3, "arrow"),
        ] {
            d.links.push(json!({"id":format!("edge{a}"),"from":d.topics[a].id(),"to":d.topics[b].id(),"route":"straight","end":marker}));
        }
        let mut d = crate::records::parse(&crate::records::encode(&d).unwrap()).unwrap();
        for size in [vec2(640., 400.), vec2(830., 590.)] {
            d.topics[1].fields.get_mut("graph").unwrap()["size"] = json!([size.x, size.y]);
            let l = Layout::build(&d, 0);
            assert_eq!(l.nodes.len(), 6);
            assert_eq!(l.relations.len(), 4);
            assert!(l.folded_links.is_empty());
            let frame = l.nodes[1].rect;
            assert_eq!(frame.size(), size);
            assert!(connector(&d, &l, &l.nodes[1]).is_some());
            for n in l.nodes.iter().filter(|n| (2..5).contains(&n.i)) {
                assert!(frame.contains_rect(n.rect));
                assert!(connector(&d, &l, n).is_none());
                assert!(
                    (fraction(frame, n.rect.size(), n.rect.center())
                        - point(&d.topics[n.i]).unwrap())
                    .length()
                        < 0.0001
                );
            }
        }
        d.topics[1].fields.insert("folded".into(), json!(true));
        let l = Layout::build(&d, 0);
        assert_eq!(l.nodes.len(), 3);
        assert!(l.nodes[1].rect.width() < 330.);
        assert!(l.relations.is_empty());
        assert_eq!(l.folded_links.len(), 1);
        let (&anchor, jumps) = l.folded_links.first_key_value().unwrap();
        assert_eq!(l.nodes[anchor].i, 5);
        assert_eq!(jumps[0].target, 3);
        assert_eq!(d.links.len(), 4);
    }
}
