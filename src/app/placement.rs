use super::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Placement {
    #[default]
    Child,
    Before,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Slot {
    pub parent: usize,
    pub at: usize,
    pub depth: usize,
}

pub(super) fn parent(d: &Document, i: usize) -> usize {
    (0..i)
        .rev()
        .find(|&p| d.topics[p].depth < d.topics[i].depth)
        .unwrap_or(0)
}

impl Placement {
    pub fn sibling(self) -> bool {
        self != Self::Child
    }

    pub fn slot(self, doc: &Document, target: usize) -> Slot {
        if target == 0 || self == Self::Child {
            Slot {
                parent: target,
                at: doc.branch_end(target),
                depth: doc.topics[target].depth + 1,
            }
        } else {
            Slot {
                parent: parent(doc, target),
                at: if self == Self::Before {
                    target
                } else {
                    doc.branch_end(target)
                },
                depth: doc.topics[target].depth,
            }
        }
    }

    pub fn move_slot(self, doc: &Document, source: usize, target: usize) -> Option<Slot> {
        let topic = doc.topics.get(source)?;
        if source == 0 || target >= doc.topics.len() {
            return None;
        }
        let end = doc.branch_end(source);
        if (source..end).contains(&target) {
            return None;
        }
        let slot = self.slot(doc, target);
        doc.topics[source..end]
            .iter()
            .all(|t| t.depth - topic.depth + slot.depth <= 256)
            .then_some(slot)
    }
}

// A sibling dropped or pasted next to a topic belongs on the same visible side
// of its parent. In an automatic layout a top-level placement is an explicit lock.
pub(super) fn match_side(topic: &mut document::Topic, side: f32, parent_side: f32) {
    if topic.depth == 1 {
        topic.fields.insert(
            "side".into(),
            json!(if side < 0. { "left" } else { "right" }),
        );
        topic.fields.insert("sideLocked".into(), true.into());
    } else if side != parent_side {
        topic.fields.insert("reverseSide".into(), true.into());
    }
}

pub(super) struct DropZone<'a> {
    target: &'a canvas::Node,
    rect: Rect,
    pub placement: Placement,
    pub slot: Option<Slot>,
}

fn edge_size(rect: Rect, vertical: bool) -> f32 {
    let extent = if vertical {
        rect.width()
    } else {
        rect.height()
    };
    (extent * 0.25).clamp(5., 17.)
}
fn zone(rect: Rect, vertical: bool, pos: Pos2) -> Placement {
    let (start, cursor, end) = if vertical {
        (rect.left(), pos.x, rect.right())
    } else {
        (rect.top(), pos.y, rect.bottom())
    };
    let band = edge_size(rect, vertical).min((end - start) / 3.);
    if cursor <= start + band {
        Placement::Before
    } else if cursor >= end - band {
        Placement::After
    } else {
        Placement::Child
    }
}

impl<'a> DropZone<'a> {
    pub fn find(
        doc: &Document,
        layout: &'a Layout,
        view: View,
        canvas: Rect,
        source: usize,
        pointer: Pos2,
    ) -> Option<Self> {
        if !canvas.contains(pointer) {
            return None;
        }
        let nodes = || {
            layout
                .nodes
                .iter()
                .rev()
                .filter(|node| node.i != source)
                .map(|node| (node, view.rect(canvas, node.rect)))
        };
        // A real hit wins over the small edge targets outside neighboring nodes.
        let (target, rect) = nodes()
            .find(|(_, rect)| rect.contains(pointer))
            .or_else(|| {
                nodes()
                    .filter(|(_, rect)| rect.expand(7.).contains(pointer))
                    .min_by(|(_, a), (_, b)| {
                        a.distance_sq_to_pos(pointer)
                            .total_cmp(&b.distance_sq_to_pos(pointer))
                    })
            })?;
        let placement = if target.i == 0 {
            Placement::Child
        } else {
            zone(rect, target.vertical, pointer)
        };
        let slot = placement.move_slot(doc, source, target.i);
        Some(Self {
            target,
            rect,
            placement,
            slot,
        })
    }

    pub fn check_selection(&mut self, doc: &Document, ranges: &[std::ops::Range<usize>]) {
        if let Some(slot) = self.slot
            && ranges.iter().any(|r| {
                r.contains(&self.target.i)
                    || r.contains(&slot.parent)
                    || doc.topics[r.clone()]
                        .iter()
                        .any(|t| t.depth - doc.topics[r.start].depth + slot.depth > 256)
            })
        {
            self.slot = None;
        }
    }

    pub fn sides(&self, layout: &Layout, pointer: Pos2, manual: bool) -> Option<(f32, f32)> {
        if self.placement.sibling() && !self.target.vertical {
            let parent_side = self
                .target
                .parent
                .map_or(self.target.side, |p| layout.nodes[p].side);
            Some((self.target.side, parent_side))
        } else if self.target.i == 0 && manual {
            Some((
                if pointer.x < self.rect.center().x {
                    -1.
                } else {
                    1.
                },
                1.,
            ))
        } else {
            None
        }
    }

    pub fn paint(&self, ctx: &egui::Context, p: &egui::Painter, accent: Color32, surface: Color32) {
        let rect = self.rect;
        if self.slot.is_none() {
            ctx.set_cursor_icon(egui::CursorIcon::NotAllowed);
            return;
        }
        ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        let vertical = self.target.vertical;
        if self.target.i != 0 {
            let band = edge_size(rect, vertical).min(
                if vertical {
                    rect.width()
                } else {
                    rect.height()
                } / 3.,
            );
            let guides = if vertical {
                [rect.left() + band, rect.right() - band]
                    .map(|x| [pos2(x, rect.top()), pos2(x, rect.bottom())])
            } else {
                [rect.top() + band, rect.bottom() - band]
                    .map(|y| [pos2(rect.left(), y), pos2(rect.right(), y)])
            };
            for guide in guides {
                p.extend(egui::Shape::dashed_line(
                    &guide,
                    Stroke::new(1., accent.gamma_multiply(0.5)),
                    3.,
                    3.,
                ));
            }
        }
        let (label, anchor) = match self.placement {
            Placement::Child => {
                p.rect_filled(rect, 5., accent.gamma_multiply(0.15));
                p.rect_stroke(
                    rect.expand(2.),
                    5.,
                    Stroke::new(2.5, accent),
                    egui::StrokeKind::Outside,
                );
                ("Child", rect.center_top() - vec2(0., 15.))
            }
            edge => {
                let before = edge == Placement::Before;
                let line = if vertical {
                    let x = if before {
                        rect.left() - 2.
                    } else {
                        rect.right() + 2.
                    };
                    [pos2(x, rect.top() - 4.), pos2(x, rect.bottom() + 4.)]
                } else {
                    let y = if before {
                        rect.top() - 2.
                    } else {
                        rect.bottom() + 2.
                    };
                    [pos2(rect.left() - 4., y), pos2(rect.right() + 4., y)]
                };
                p.line_segment(line, Stroke::new(3.5, accent));
                for end in line {
                    p.circle_filled(end, 3.5, accent);
                }
                let anchor = if !vertical && !before {
                    rect.center_bottom() + vec2(0., 16.)
                } else {
                    rect.center_top() - vec2(0., 16.)
                };
                (
                    if before {
                        "Sibling before"
                    } else {
                        "Sibling after"
                    },
                    anchor,
                )
            }
        };
        let text = p.layout_no_wrap(label.into(), FontId::proportional(13.), accent);
        let size = text.size() + vec2(14., 6.);
        let available = p.clip_rect().shrink2(size / 2. + Vec2::splat(3.));
        let anchor = if available.is_positive() {
            anchor.clamp(available.min, available.max)
        } else {
            anchor
        };
        let badge = Rect::from_center_size(anchor, size);
        p.rect_filled(badge, 5., surface);
        p.rect_stroke(
            badge,
            5.,
            Stroke::new(1., accent),
            egui::StrokeKind::Outside,
        );
        p.galley(badge.center() - text.size() / 2., text, accent);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zones_put_siblings_on_the_layout_axis_and_children_in_the_center() {
        let rect = Rect::from_min_size(Pos2::ZERO, vec2(120., 40.));
        assert_eq!(zone(rect, false, pos2(60., -4.)), Placement::Before);
        assert_eq!(zone(rect, false, rect.center()), Placement::Child);
        assert_eq!(zone(rect, false, pos2(60., 40.)), Placement::After);
        assert_eq!(zone(rect, true, pos2(5., 20.)), Placement::Before);
        assert_eq!(zone(rect, true, rect.center()), Placement::Child);
        assert_eq!(zone(rect, true, pos2(122., 20.)), Placement::After);
    }
}
