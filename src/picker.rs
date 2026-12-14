#[cfg(any(not(target_os = "android"), test))]
use crate::workspace::DEFAULT_EXT;
use crate::workspace::Workspace;
#[cfg(any(not(target_os = "android"), test))]
use std::path::{Path, PathBuf};
pub fn suggested_name(work: &Workspace, ext: &str) -> String {
    topic_name(&work.doc.topics[0].title, ext)
}
pub fn topic_name(title: &str, ext: &str) -> String {
    let title = title.trim();
    let clean: String = title
        .chars()
        .take(90)
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '-'
            } else {
                c
            }
        })
        .collect();
    let stem = clean.trim_matches([' ', '.']);
    format!(
        "{}.{ext}",
        if stem.is_empty() || stem == "Central Idea" {
            "Untitled"
        } else {
            stem
        }
    )
}
#[cfg(not(target_os = "android"))]
pub struct Picker {
    base: rfd::FileDialog,
    dir: Option<PathBuf>,
}
#[cfg(not(target_os = "android"))]
impl Picker {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        Self {
            base: rfd::FileDialog::new().set_parent(cc),
            dir: None,
        }
    }
    pub fn dialog(&self, title: &str) -> rfd::FileDialog {
        self.base.clone().set_title(title)
    }
    fn projects(&self, work: &Workspace, title: &str) -> rfd::FileDialog {
        let d = self.dialog(title);
        let parent = work
            .destination()
            .parent()
            .filter(|p| !work.unsaved && p.is_absolute());
        match parent.or(self.dir.as_deref()) {
            Some(p) => d.set_directory(p),
            None => d,
        }
    }
    pub fn open(&mut self, work: &Workspace, folder: bool) -> Option<PathBuf> {
        let path = if folder {
            self.projects(work, "Import project folder").pick_folder()
        } else {
            self.projects(work, "Open map")
                .add_filter(
                    "Mind maps",
                    &[
                        DEFAULT_EXT,
                        "bigthoughts",
                        "jsonl",
                        "zip",
                        "md",
                        "itmz",
                        "json",
                        "opml",
                        "mm",
                        "xmind",
                        "canvas",
                        "txt",
                    ],
                )
                .add_filter("BigThoughts", crate::workspace::MAP_EXTENSIONS)
                .add_filter(
                    "Outlines and mind maps",
                    &["opml", "mm", "xmind", "canvas", "txt", "md", "itmz"],
                )
                .pick_file()
        }?;
        self.dir = path.parent().map(Path::to_path_buf);
        Some(path)
    }
    pub fn destination(&mut self, work: &Workspace) -> Result<Option<PathBuf>, String> {
        let Some(mut path) = self
            .projects(work, "Save map")
            .set_file_name(suggested_name(work, DEFAULT_EXT))
            .add_filter("BigThoughts", crate::workspace::MAP_EXTENSIONS)
            .save_file()
        else {
            return Ok(None);
        };
        if path.extension().is_none() {
            path.set_extension(DEFAULT_EXT);
            if path.exists() {
                return Err(format!(
                    "{} already exists. Select it to replace it.",
                    path.display()
                ));
            }
        }
        self.dir = path.parent().map(Path::to_path_buf);
        Ok(Some(path))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_file() {
        let mut w = Workspace::open(Path::new("docs/examples/estuary.md")).unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(suggested_name(&w, DEFAULT_EXT));
        assert_eq!(path.file_name().unwrap(), "Estuary restoration.bts");
        w.save_as(&path).unwrap();
        let w = Workspace::open(&path).unwrap();
        assert_eq!(w.doc.topics.len(), 23);
        assert!(
            w.path
                .with_extension("media")
                .join("survey-log.csv")
                .exists()
        );
    }
}
