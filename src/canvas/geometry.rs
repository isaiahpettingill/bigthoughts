use super::*;
use vello::kurbo::{Ellipse, Shape};

pub fn shape<'a>(doc: &'a Document, t: &'a Topic, root: bool) -> &'a str {
    style(doc, t, "shape")
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| {
            if t.depth > 1
                && !root
                && t.string("graphic").is_none()
                && t.string("kind") != Some("callout")
            {
                "underline"
            } else {
                "rounded"
            }
        })
}
pub(super) fn outer(s: Vec2, k: &str) -> Vec2 {
    match k {
        "circle" => Vec2::splat(s.max_elem() * std::f32::consts::SQRT_2),
        "square" => Vec2::splat(s.max_elem()),
        "oval" => s * std::f32::consts::SQRT_2,
        "diamond" => s * 2.,
        "triangle" => s * 2.,
        "parallelogram" => vec2(s.x * 1.4, s.y),
        "bracket" | "curvedBracket" => s + vec2(20., 0.),
        _ => s,
    }
}
pub fn content(r: Rect, k: &str, z: f32) -> Rect {
    let size = match k {
        "oval" | "circle" => r.size() / std::f32::consts::SQRT_2,
        "diamond" | "triangle" => r.size() / 2.,
        "parallelogram" => vec2(r.width() / 1.4, r.height()),
        "bracket" | "curvedBracket" => r.size() - vec2(20. * z, 0.),
        _ => r.size(),
    };
    let dy = if k == "triangle" {
        r.height() * 0.25
    } else {
        0.
    };
    Rect::from_center_size(r.center() + vec2(0., dy), size).shrink(7. * z)
}
pub fn outline(k: &str, r: Rect, root: bool) -> (BezPath, bool) {
    let mut path = BezPath::new();
    let at = |x: f32, y: f32| pt(r.min + r.size() * vec2(x, y));
    match k {
        "none" => return (path, false),
        "underline" => {
            path.move_to(at(0., 1.));
            path.line_to(at(1., 1.));
            return (path, false);
        }
        "bracket" | "curvedBracket" => {
            for (x, d) in [(0., 10.), (1., -10.)] {
                let top = r.min + vec2(r.width() * x, 0.);
                let bottom = top + vec2(0., r.height());
                let v = vec2(d, 0.);
                path.move_to(pt(top + v));
                if k == "bracket" {
                    path.line_to(pt(top));
                    path.line_to(pt(bottom));
                    path.line_to(pt(bottom + v));
                } else {
                    path.curve_to(pt(top - v * 0.33), pt(bottom - v * 0.33), pt(bottom + v));
                }
            }
            return (path, false);
        }
        "diamond" => {
            path.move_to(at(0., 0.5));
            path.line_to(at(0.5, 0.));
            path.line_to(at(1., 0.5));
            path.line_to(at(0.5, 1.));
            path.close_path();
        }
        "triangle" => {
            path.move_to(at(0.5, 0.));
            path.line_to(at(1., 1.));
            path.line_to(at(0., 1.));
            path.close_path();
        }
        "parallelogram" => {
            path.move_to(at(0.14, 0.));
            path.line_to(at(1., 0.));
            path.line_to(at(0.86, 1.));
            path.line_to(at(0., 1.));
            path.close_path();
        }
        "oval" | "circle" => {
            path = Ellipse::new(
                pt(r.center()),
                (r.width() as f64 / 2., r.height() as f64 / 2.),
                0.,
            )
            .to_path(0.1)
        }
        _ => {
            let radius = match k {
                "rectangle" | "square" => 0.,
                "pill" => r.height() as f64 / 2.,
                _ if root => 16.,
                _ => 8.,
            };
            path = RoundedRect::new(
                r.left() as f64,
                r.top() as f64,
                r.right() as f64,
                r.bottom() as f64,
                radius,
            )
            .to_path(0.1);
        }
    }
    (path, true)
}

pub struct Connector {
    pub path: BezPath,
    pub filled: bool,
    pub tail: bool,
    pub dashed: bool,
    pub label: Pos2,
    pub width: f64,
}
// Intersect the center ray with the actual outline rather than its bounding
// box. This keeps the pointer attached to diamonds and ellipses as well.
pub fn boundary(doc: &Document, n: &Node, toward: Pos2) -> Pos2 {
    let r = n.rect;
    let root = n.parent.is_none();
    let (path, filled) = outline(shape(doc, &doc.topics[n.i], root), r, root);
    let mut inside = r.center();
    let mut outside = toward;
    for _ in 0..14 {
        let mid = inside.lerp(outside, 0.5);
        let contains = if filled {
            path.contains(pt(mid).into())
        } else {
            r.contains(mid)
        };
        if contains {
            inside = mid;
        } else {
            outside = mid;
        }
    }
    outside
}
fn tail(doc: &Document, p: &Node, n: &Node) -> Option<Connector> {
    let direction = (n.rect.center() - p.rect.center()).normalized();
    let tip = boundary(doc, p, n.rect.center());
    let edge = boundary(doc, n, p.rect.center());
    let gap = (edge - tip).dot(direction);
    if gap <= 0.5 {
        return None;
    }
    // Hide both base corners inside the bubble so no notch appears at oblique angles.
    let base = n.rect.center();
    let half = vec2(-direction.y, direction.x) * (n.rect.size().min_elem() * 0.36).min(16.);
    let mut path = BezPath::new();
    path.move_to(pt(tip));
    path.line_to(pt(base - half));
    path.line_to(pt(base + half));
    path.close_path();
    Some(Connector {
        path,
        filled: true,
        tail: true,
        dashed: false,
        label: tip.lerp(edge, 0.5),
        width: 0.,
    })
}
fn anchor(r: Rect, k: &str, side: f32) -> Pos2 {
    let y = match k {
        "underline" => r.bottom(),
        "triangle" => r.center().y + r.height() * 0.5,
        _ => r.center().y,
    };
    let x = if k == "parallelogram" { 0.43 } else { 0.5 };
    pos2(r.center().x + r.width() * side * x, y)
}
pub fn connector(doc: &Document, layout: &Layout, n: &Node) -> Option<Connector> {
    let parent = n.parent?;
    let p = &layout.nodes[parent];
    let t = &doc.topics[n.i];
    if matches!(t.string("kind"), Some("floating" | "summary")) {
        return None;
    }
    let callout = t.string("kind") == Some("callout");
    let cfg = doc.style.get("connectors");
    let width = cfg
        .and_then(|v| v["width"].as_f64())
        .unwrap_or(1.5)
        .clamp(0.5, 8.);
    let k = if callout {
        t.fields.get("style").and_then(|v| v.get("connector"))
    } else {
        style(doc, t, "connector")
    }
    .and_then(|v| v.as_str())
    .or_else(|| {
        cfg?.get(if callout {
            "callout"
        } else if parent == 0 {
            "root"
        } else {
            "branch"
        })?
        .as_str()
    })
    .unwrap_or(if callout {
        "triangle"
    } else if parent == 0 {
        "tapered-curve"
    } else {
        "s-bend"
    });
    if k == "triangle" {
        return tail(doc, p, n);
    }
    if let Some(rib) = n.rib {
        let b = boundary(doc, n, rib);
        let mut path = BezPath::new();
        path.move_to(pt(rib));
        path.line_to(pt(b));
        return Some(Connector {
            path,
            filled: false,
            tail: false,
            dashed: k == "dashed",
            label: rib.lerp(b, 0.5),
            width,
        });
    }
    let k = if k == "tapered-curve" { "taper" } else { k };
    let side = if n.rect.center().x < p.rect.center().x {
        -1.
    } else {
        1.
    };
    let mut a = anchor(p.rect, shape(doc, &doc.topics[p.i], parent == 0), side);
    let mut b = anchor(n.rect, shape(doc, t, false), -side);
    let vertical = n.vertical || (b.x - a.x) * side < 0.;
    if vertical {
        (a, b) = if n.rect.center().y < p.rect.center().y {
            (p.rect.center_top(), n.rect.center_bottom())
        } else {
            (p.rect.center_bottom(), n.rect.center_top())
        };
    }
    let mid = a.lerp(b, 0.5);
    let mut label = mid;
    let (c, d) = if vertical {
        (pos2(a.x, mid.y), pos2(b.x, mid.y))
    } else {
        (pos2(mid.x, a.y), pos2(mid.x, b.y))
    };
    let mut path = BezPath::new();
    path.move_to(pt(a));
    let filled = matches!(k, "taper" | "reverseTaper");
    match k {
        "straight" | "dashed" => path.line_to(pt(b)),
        "elbow" => {
            path.line_to(pt(c));
            path.line_to(pt(d));
            path.line_to(pt(b));
        }
        "kinked" => {
            path.line_to(pt(a.lerp(c, 0.6)));
            path.line_to(pt(b.lerp(d, 0.6)));
            path.line_to(pt(b));
        }
        "curved" => {
            let control = if vertical {
                pos2(a.x, b.y)
            } else {
                pos2(b.x, a.y)
            };
            path.quad_to(pt(control), pt(b));
            label = mid.lerp(control, 0.5);
        }
        "taper" | "reverseTaper" => {
            let v = if vertical { Vec2::X } else { Vec2::Y } * width as f32;
            let (u, w) = if k == "taper" {
                (v * 2.1, v)
            } else {
                (v, v * 2.1)
            };
            path = BezPath::new();
            path.move_to(pt(a - u));
            path.curve_to(pt(c - u), pt(d - w), pt(b - w));
            path.line_to(pt(b + w));
            path.curve_to(pt(d + w), pt(c + u), pt(a + u));
            path.close_path();
        }
        _ => path.curve_to(pt(c), pt(d), pt(b)),
    }
    Some(Connector {
        path,
        filled,
        tail: false,
        dashed: k == "dashed",
        label,
        width,
    })
}
