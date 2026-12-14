use super::*;
use vello::kurbo::Shape;
pub struct Relation {
    pub index: usize,
    pub path: BezPath,
    pub markers: BezPath,
    pub mid: Pos2,
    pub center: Pos2,
    pub color: Color32,
    pub width: f64,
    pub dashed: bool,
    pub ends: [usize; 2],
    segments: Vec<Pos2>,
}
impl Relation {
    pub fn near(&self, pos: Pos2, radius: f32) -> bool {
        self.segments.windows(2).any(|p| {
            let d = p[1] - p[0];
            let at = ((pos - p[0]).dot(d) / d.length_sq().max(0.001)).clamp(0., 1.);
            pos.distance(p[0] + d * at) < radius
        })
    }
}
pub fn build(doc: &Document, nodes: &[Node], bounds: &mut Rect) -> Vec<Relation> {
    if doc.links.is_empty() {
        return Vec::new();
    }
    let lookup: HashMap<_, _> = nodes.iter().map(|n| (doc.topics[n.i].id(), n)).collect();
    doc.links
        .iter()
        .enumerate()
        .filter_map(|(index, l)| {
            let from = lookup.get(l["from"].as_str()?)?;
            let to = lookup.get(l["to"].as_str()?)?;
            let center = from.rect.center().lerp(to.rect.center(), 0.5);
            let axis = to.rect.center() - from.rect.center();
            let bend = if let Some(v) = l["bend"].as_array().filter(|v| v.len() == 2) {
                vec2(
                    v[0].as_f64().unwrap_or_default() as f32,
                    v[1].as_f64().unwrap_or_default() as f32,
                )
                .clamp(Vec2::splat(-50000.), Vec2::splat(50000.))
            } else {
                vec2(-axis.y, axis.x).normalized() * 45.
            };
            let route = l["route"].as_str().unwrap_or("curved");
            let mid = if route == "straight" {
                center
            } else {
                center + bend
            };
            let a = boundary(doc, from, mid);
            let b = boundary(doc, to, mid);
            let mut path = BezPath::new();
            path.move_to(pt(a));
            let mut segments = vec![a];
            match route {
                "straight" => {
                    path.line_to(pt(b));
                    segments.push(b);
                }
                "angled" => {
                    for p in [pos2(mid.x, a.y), mid, pos2(mid.x, b.y), b] {
                        path.line_to(pt(p));
                        segments.push(p);
                    }
                }
                _ => {
                    let control = mid + (mid - a.lerp(b, 0.5));
                    path.quad_to(pt(control), pt(b));
                    for i in 1..=32 {
                        let t = i as f32 / 32.;
                        segments.push(a.lerp(control, t).lerp(control.lerp(b, t), t));
                    }
                }
            }
            let mut markers = BezPath::new();
            for (key, p, other) in [
                ("start", a, segments[1]),
                ("end", b, segments[segments.len() - 2]),
            ] {
                match l[key].as_str() {
                    Some("ball") => markers.extend(Circle::new(pt(p), 3.5).path_elements(0.1)),
                    Some("arrow") => {
                        let dir = (other - p).normalized();
                        let offset = vec2(-dir.y, dir.x) * 4.5;
                        markers.move_to(pt(p));
                        markers.line_to(pt(p + dir * 10. + offset));
                        markers.line_to(pt(p + dir * 10. - offset));
                        markers.close_path();
                    }
                    _ => {}
                }
            }
            for p in &segments {
                bounds.extend_with(*p);
            }
            Some(Relation {
                index,
                path,
                markers,
                center,
                mid,
                ends: [from.i, to.i],
                segments,
                color: color(&l["color"], Color32::from_rgb(123, 147, 161)),
                width: l["width"].as_f64().unwrap_or(1.5).clamp(0.5, 8.),
                dashed: l["dashed"].as_bool().unwrap_or(l["stroke"] == "dashed"),
            })
        })
        .collect()
}
