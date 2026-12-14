use super::*;

#[derive(Default)]
struct MapView {
    camera: View,
    focus: usize,
    selected: usize,
    dark: bool,
    reduced: bool,
}

impl MapView {
    fn store(&self, doc: &mut Document) {
        let mut settings = doc
            .style
            .get("view")
            .and_then(Value::as_object)
            .cloned()
            .unwrap_or_default();
        settings.insert("dark".into(), json!(self.dark));
        settings.insert("reduceMotion".into(), json!(self.reduced));
        settings.insert(
            "focus".into(),
            json!(doc.topics.get(self.focus).map(|t| t.id())),
        );
        settings.insert(
            "selected".into(),
            json!(doc.topics.get(self.selected).map(|t| t.id())),
        );
        settings.insert("fit".into(), json!(self.camera.fit));
        // Fit is relative to the receiving window. Never bake in its pixel dimensions.
        if self.camera.fit {
            settings.remove("zoom");
            settings.remove("pan");
        } else {
            settings.insert("zoom".into(), json!(self.camera.zoom));
            settings.insert("pan".into(), json!([self.camera.pan.x, self.camera.pan.y]));
        }
        doc.style.insert("view".into(), Value::Object(settings));
    }

    fn load(doc: &Document) -> Self {
        let Some(v) = doc.style.get("view") else {
            return Self::default();
        };
        let topic = |key: &str| {
            let id = v[key].as_str()?;
            doc.topics.iter().position(|t| t.id() == id)
        };
        let focus = topic("focus").unwrap_or(0);
        let mut selected = topic("selected")
            .filter(|&i| (focus..doc.branch_end(focus)).contains(&i))
            .unwrap_or(focus);
        // A merged or externally edited map can hide the previous selection.
        let mut depth = doc.topics[selected].depth;
        for i in (focus..selected).rev() {
            let t = &doc.topics[i];
            if t.depth < depth {
                depth = t.depth;
                if t.folded() {
                    selected = i;
                }
            }
        }
        let mut camera = View::default();
        if v["fit"] == false
            && (focus != 0 || topic("focus") == Some(0))
            && let (Some(z), Some(x), Some(y)) = (
                v["zoom"].as_f64(),
                v["pan"][0].as_f64(),
                v["pan"][1].as_f64(),
            )
            && (0.05..=4.).contains(&z)
            && x.abs() <= 1e8
            && y.abs() <= 1e8
        {
            camera = View {
                fit: false,
                zoom: z as f32,
                pan: vec2(x as f32, y as f32),
            };
        }
        Self {
            camera,
            focus,
            selected,
            dark: v["dark"] == true,
            reduced: v["reduceMotion"] == true,
        }
    }
}

impl BigThoughts {
    pub(super) fn store_view(&mut self) {
        MapView {
            camera: self.view,
            focus: self.focus,
            selected: self.selected,
            dark: self.dark,
            reduced: self.reduced,
        }
        .store(&mut self.work.doc);
    }
    pub(super) fn restore_view(&mut self, ctx: &egui::Context) {
        let saved = MapView::load(&self.work.doc);
        self.view = saved.camera;
        self.focus = saved.focus;
        self.selected = saved.selected;
        self.dark = saved.dark;
        self.reduced = saved.reduced;
        self.reveal = false;
        self.theme(ctx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn saved_settings_survive_save_as() {
        let tmp = tempfile::tempdir().unwrap();
        let mut w = Workspace::open(Path::new("docs/examples/estuary.bigthoughts")).unwrap();
        w.doc
            .style
            .insert("view".into(), json!({"futureOption":"kept"}));
        w.doc
            .style
            .insert("levels".into(), json!({"2":{"shape":"pill","fontSize":21}}));
        w.doc.style.insert(
            "layout".into(),
            json!({"balanced":false,"direction":"left","alignLevels":true}),
        );
        w.doc.topics[2].fields.insert("folded".into(), json!(true));
        w.doc.topics[1].fields.insert("pinned".into(), json!(true));
        w.doc.topics[1]
            .fields
            .insert("pos".into(), json!([-325, 12]));
        w.manifest.as_mut().unwrap()["metadata"] = json!({"owner":"Survey team"});
        MapView {
            focus: 1,
            selected: 2,
            dark: true,
            reduced: true,
            camera: View {
                fit: false,
                zoom: 1.75,
                pan: vec2(-95., 75.),
            },
        }
        .store(&mut w.doc);
        let first = tmp.path().join("first.bigthoughts");
        let second = tmp.path().join("second.bts");
        w.save_as(&first).unwrap();
        let mut copy = Workspace::open(&first).unwrap();
        copy.save_as(&second).unwrap();
        let saved = Workspace::open(&second).unwrap();
        assert_eq!(saved.doc, w.doc);
        assert_eq!(saved.manifest, w.manifest);
        assert_eq!(saved.doc.style["view"]["futureOption"], "kept");
        let v = MapView::load(&saved.doc);
        assert!(v.dark && v.reduced && !v.camera.fit);
        assert_eq!((v.focus, v.selected), (1, 2));
        assert_eq!(v.camera.zoom, 1.75);
        assert_eq!(v.camera.pan, vec2(-95., 75.));
    }
    #[test]
    fn restore_uses_ids_and_respects_folds() {
        let mut d = Document::new();
        d.insert(1, 1, "Parent");
        d.insert(2, 2, "Child");
        MapView {
            focus: 1,
            selected: 2,
            ..Default::default()
        }
        .store(&mut d);
        d.insert(1, 1, "New branch");
        let v = MapView::load(&d);
        assert_eq!((v.focus, v.selected), (2, 3));
        assert!(v.camera.fit);
        d.topics[2].fields.insert("folded".into(), json!(true));
        assert_eq!(MapView::load(&d).selected, 2);
        d.topics.truncate(1);
        let v = MapView::load(&d);
        assert_eq!((v.focus, v.selected), (0, 0));
    }
}
