use crate::{
    document::{Document, Result, safe_id},
    records,
};
use serde_json::{Value, json};
use std::collections::HashSet;

pub const LIMIT: usize = 64;

#[derive(Clone)]
pub struct Page {
    pub id: String,
    pub name: String,
    // The active page is edited directly through Workspace::doc.
    pub doc: Option<Document>,
}
#[derive(Clone)]
pub struct Pages {
    pub items: Vec<Page>,
    pub active: usize,
}
impl Default for Pages {
    fn default() -> Self {
        Self {
            items: vec![Page {
                id: "page-1".into(),
                name: "Page 1".into(),
                doc: None,
            }],
            active: 0,
        }
    }
}
impl Pages {
    pub fn is_book(&self) -> bool {
        self.items.len() != 1 || self.items[0].name != "Page 1" || self.items[0].id != "page-1"
    }
    pub fn id(&self) -> &str {
        &self.items[self.active].id
    }
    pub fn find(&self, id: &str) -> Option<usize> {
        self.items.iter().position(|p| p.id == id)
    }
    pub fn get<'a>(&'a self, active: &'a Document, i: usize) -> Option<&'a Document> {
        self.items.get(i).map(|p| p.doc.as_ref().unwrap_or(active))
    }
    pub fn get_mut<'a>(
        &'a mut self,
        active: &'a mut Document,
        i: usize,
    ) -> Option<&'a mut Document> {
        self.items
            .get_mut(i)
            .map(|p| p.doc.as_mut().unwrap_or(active))
    }
    pub fn add(&mut self, doc: Document) -> Result<usize> {
        if self.items.len() == LIMIT {
            return Err("Page limit reached".into());
        }
        let number = (1..)
            .find(|n| !self.items.iter().any(|p| p.name == format!("Page {n}")))
            .unwrap();
        let id = format!("p{:016x}", getrandom::u64().map_err(|e| e.to_string())?);
        self.items.push(Page {
            id,
            name: format!("Page {number}"),
            doc: Some(doc),
        });
        Ok(self.items.len() - 1)
    }
    pub fn turn(&mut self, doc: &mut Document, to: usize) -> bool {
        let Some(next) = self.items.get_mut(to).and_then(|p| p.doc.take()) else {
            return false;
        };
        self.items[self.active].doc = Some(std::mem::replace(doc, next));
        self.active = to;
        true
    }
    pub fn docs<'a>(&'a self, current: &'a Document) -> impl Iterator<Item = &'a Document> {
        self.items.iter().map(|p| p.doc.as_ref().unwrap_or(current))
    }
    pub fn encode(&self, current: &Document, project: Option<&Value>) -> Result<String> {
        let first = self.get(current, 0).ok_or("Missing first page")?;
        let text = records::encode_project(first, project)?;
        if !self.is_book() {
            return Ok(text);
        }
        let (head, rest) = text.split_once('\n').ok_or("Missing map header")?;
        let mut head: Value = serde_json::from_str(head).map_err(|e| e.to_string())?;
        let rows = self
            .items
            .iter()
            .enumerate()
            .map(|(i, p)| -> Result<Value> {
                let mut row = json!({"id": p.id, "name": p.name});
                if i != 0 {
                    row["records"] = json!(records::encode_project(
                        p.doc.as_ref().unwrap_or(current),
                        None
                    )?);
                }
                Ok(row)
            })
            .collect::<Result<Vec<_>>>()?;
        // An older writer must reject this file instead of dropping the other pages on save.
        head["bigthoughts"] = json!(2);
        head["book"] = json!({"selected": self.id(), "pages": rows});
        Ok(format!("{head}\n{rest}"))
    }
    pub fn decode(mut first: Document, header: &Value) -> Result<(Document, Self)> {
        let Some(book) = header.get("book") else {
            if header["bigthoughts"] == 2 {
                return Err("Missing workbook pages".into());
            }
            return Ok((first, Self::default()));
        };
        let input = book["pages"]
            .as_array()
            .filter(|p| !p.is_empty() && p.len() <= LIMIT)
            .ok_or("Invalid page list")?;
        let mut ids = HashSet::new();
        let mut items = vec![];
        for (i, p) in input.iter().enumerate() {
            let id = p["id"]
                .as_str()
                .filter(|s| safe_id(s) && ids.insert(*s))
                .ok_or("Invalid or duplicate page ID")?;
            let name = p["name"]
                .as_str()
                .filter(|s| !s.trim().is_empty() && s.chars().count() <= 80)
                .ok_or("Invalid page name")?;
            let doc = if i == 0 {
                None
            } else {
                Some(records::parse(
                    p["records"].as_str().ok_or("Missing page map")?,
                )?)
            };
            items.push(Page {
                id: id.into(),
                name: name.into(),
                doc,
            });
        }
        let mut output = Self { items, active: 0 };
        if let Some(index) = book["selected"].as_str().and_then(|id| output.find(id)) {
            output.turn(&mut first, index);
        }
        Ok((first, output))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workspace::Workspace;

    #[test]
    fn workbook_round_trip_keeps_page_ids_media_fonts_and_jump_targets() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("two-pages.bts");
        let mut w = Workspace::fresh(Document::new()).unwrap();
        let mut second = Document::new();
        second.topics[0].title = "Second map".into();
        second.insert(1, 1, "Target topic");
        let to = second.topics[1].id().to_owned();
        let font = crate::map_font::Import::preset(&crate::map_font::PRESETS[7]).unwrap();
        w.doc
            .style
            .insert(crate::map_font::KEY.into(), font.store(&w.path).unwrap());
        let i = w.pages.add(second).unwrap();
        let id = w.pages.items[i].id.to_owned();
        w.pages.items[i].name = "Research".into();
        w.doc.topics[0]
            .fields
            .insert("jumpLinks".into(), json!([{"page":id,"topic":to}]));
        assert!(w.pages.turn(&mut w.doc, i));
        w.save_as(&path).unwrap();
        let mut reopened = Workspace::open(&path).unwrap();
        assert_eq!(reopened.pages.id(), id);
        assert_eq!(reopened.pages.items[1].name, "Research");
        assert_eq!(reopened.doc.topics[1].id(), to);
        assert!(reopened.pages.turn(&mut reopened.doc, 0));
        assert_eq!(reopened.doc.topics[0].fields["jumpLinks"][0]["page"], id);
        assert_eq!(
            crate::map_font::Embedded::for_map(&reopened).unwrap().woff2,
            font.embedded.woff2
        );
        let (_, _, manifest) = crate::project::unpack(&path).unwrap();
        assert_eq!(manifest["version"], 3);
    }
}
