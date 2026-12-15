use super::*;
use egui::{
    Shape, Stroke,
    epaint::{BandPoint, BandShape},
};
use kurbo::{ParamCurve, PathEl, PathSeg, Shape as _};

// Map paths go through the same egui render pass as their labels. Only cache
// visible geometry, never a second framebuffer or a compute renderer's buffers.
pub(super) struct Paths {
    pub shapes: Vec<Shape>,
    view: View,
    rect: Rect,
    tolerance: f64,
}
impl Paths {
    pub fn new(view: View, rect: Rect, ppp: f32) -> Self {
        Self {
            shapes: vec![],
            view,
            rect,
            tolerance: 0.25 / f64::from(view.zoom * ppp),
        }
    }
    fn point(&self, p: kurbo::Point) -> Pos2 {
        self.view.pos(self.rect, pos2(p.x as f32, p.y as f32))
    }
    pub fn path(&mut self, path: &BezPath, fill: Color32, stroke: Stroke, dash: Option<f32>) {
        if path.is_empty() {
            return;
        }
        let b = path.bounding_box();
        let bounds = Rect::from_two_pos(self.point(b.origin()), self.point((b.x1, b.y1).into()));
        let z = self.view.zoom;
        let stroke = Stroke::new(stroke.width * z, stroke.color);
        if !bounds.expand(stroke.width + 1.).intersects(self.rect) {
            return;
        }
        let mut points = Vec::new();
        let mut emit = |mut points: Vec<Pos2>, closed| {
            if points.len() < 2 {
                return;
            }
            if let Some(dash) = dash {
                if closed {
                    points.push(points[0]);
                }
                Shape::dashed_line_many(&points, stroke, dash * z, 4. * z, &mut self.shapes);
            } else if closed {
                if points.first() == points.last() {
                    points.pop();
                }
                self.shapes
                    .push(Shape::convex_polygon(points, fill, stroke));
            } else {
                self.shapes.push(Shape::line(points, stroke));
            }
        };
        let to_screen = |p: kurbo::Point| self.view.pos(self.rect, pos2(p.x as f32, p.y as f32));
        kurbo::flatten(path.iter(), self.tolerance, |el| match el {
            PathEl::MoveTo(p) => {
                emit(std::mem::take(&mut points), false);
                points.push(to_screen(p));
            }
            PathEl::LineTo(p) => points.push(to_screen(p)),
            PathEl::ClosePath => emit(std::mem::take(&mut points), true),
            _ => unreachable!(),
        });
        emit(points, false);
    }
    pub fn stroke(&mut self, path: &BezPath, color: Color32, width: f64, dash: Option<f32>) {
        self.path(
            path,
            Color32::TRANSPARENT,
            Stroke::new(width as f32, color),
            dash,
        );
    }
    pub fn fill(&mut self, path: &BezPath, color: Color32) {
        self.path(path, color, Stroke::NONE, None);
    }
    // A tapered S-curve isn't convex. Sample its two opposing cubic edges at
    // matching parameters and join them as an antialiased strip instead.
    pub fn taper(&mut self, path: &BezPath, color: Color32) {
        let mut curves = path.segments().filter_map(|s| match s {
            PathSeg::Cubic(c) => Some(c),
            _ => None,
        });
        let (Some(a), Some(b)) = (curves.next(), curves.next()) else {
            return;
        };
        let vertical = a.p0.x != b.p3.x;
        let sample = |a, b| {
            let (a, b) = (self.point(a), self.point(b));
            if vertical {
                BandPoint::new(a.y, -b.x..=-a.x)
            } else {
                BandPoint::new(a.x, a.y..=b.y)
            }
        };
        let steps = (((a.p3 - a.p0).hypot() / self.tolerance).sqrt().ceil() as usize).clamp(4, 96);
        let mut points: Vec<_> = (0..=steps)
            .map(|i| {
                let t = i as f64 / steps as f64;
                sample(a.eval(t), b.eval(1. - t))
            })
            .collect();
        // Aligned siblings may have an extra straight section at the tip.
        if let [_, _, PathEl::LineTo(end), PathEl::LineTo(other), ..] = path.elements() {
            points.push(sample(*end, *other));
        }
        if points[0].x > points.last().unwrap().x {
            points.reverse();
        }
        let mut band = BandShape::filled(points, color);
        if vertical {
            band.angle = std::f32::consts::FRAC_PI_2;
        }
        self.shapes.push(Shape::Band(band));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_outlines_and_tapers_produce_filled_geometry() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(800., 600.));
        let mut paths = Paths::new(View::default(), rect, 1.5);
        let node = Rect::from_center_size(Pos2::ZERO, vec2(180., 70.));
        for kind in ["oval", "pill", "rectangle", "diamond"] {
            let (body, _) = outline(kind, node, true);
            paths.fill(&body, Color32::BLUE);
            assert!(
                matches!(paths.shapes.pop(), Some(Shape::Path(p)) if p.closed && p.fill == Color32::BLUE && p.points.len() >= 3)
            );
        }
        let mut path = BezPath::new();
        path.move_to((0., -4.));
        path.curve_to((-40., -4.), (-40., 48.), (-80., 48.));
        path.line_to((-100., 48.));
        path.line_to((-100., 52.));
        path.line_to((-80., 52.));
        path.curve_to((-40., 52.), (-40., 4.), (0., 4.));
        path.close_path();
        paths.taper(&path, Color32::BLUE);
        let Some(Shape::Band(band)) = paths.shapes.pop() else {
            panic!()
        };
        assert_eq!(band.points[0].x, rect.center().x - 100.);
        assert!(band.points.windows(2).all(|pair| pair[0].x <= pair[1].x));
        assert!(band.points.iter().all(|point| point.y.min < point.y.max));
    }
}
