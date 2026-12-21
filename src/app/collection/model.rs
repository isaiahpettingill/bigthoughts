//! A collection is a projection of a normal branch. Only the schema and
//! coordinates are additional data. Descendants, links and notes retain their
//! normal topic IDs, including when the whole branch is duplicated or pasted.
use crate::document::{Document, Topic};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::collections::HashMap;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Column {
    pub id: u64,
    pub name: String,
    pub kind: String,
    #[serde(default)]
    pub sort: i8,
}
pub(super) struct Record {
    pub id: u64,
    pub cells: Vec<Option<usize>>,
}
pub(super) struct Grid {
    pub columns: Vec<Column>,
    pub rows: Vec<Record>,
}
fn topic_row(t: &Topic) -> u64 {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let mut h = DefaultHasher::new();
    t.id().hash(&mut h);
    h.finish()
}
fn key() -> u64 {
    getrandom::u64().unwrap_or_else(|_| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64
    })
}
impl Column {
    pub fn new(name: String) -> Self {
        Self {
            id: key(),
            name,
            kind: "Node".into(),
            sort: 0,
        }
    }
}
pub(super) fn initialize(doc: &mut Document, root: usize) {
    let columns: Vec<_> = (1..=4)
        .map(|n| Column::new(format!("Column {n}")))
        .collect();
    doc.topics[root]
        .fields
        .insert("collection".into(), json!({"columns":columns}));
    doc.topics[root].fields.remove("folded");
    let end = doc.branch_end(root);
    if end == root + 1 {
        add_row(doc, root, &columns);
    } else {
        // Existing direct children become records, not copies. Persist the row
        // key so duplicating the branch can remap topic IDs independently.
        let depth = doc.topics[root].depth + 1;
        for t in &mut doc.topics[root + 1..end] {
            if t.depth == depth {
                t.fields
                    .insert("cell".into(), json!({"row":key(),"column":columns[0].id}));
            }
        }
    }
}
pub(super) fn add_cell(doc: &mut Document, root: usize, row: u64, col: u64) -> usize {
    insert_cell(
        doc,
        doc.branch_end(root),
        doc.topics[root].depth + 1,
        row,
        col,
    )
}
fn insert_cell(doc: &mut Document, at: usize, depth: usize, row: u64, col: u64) -> usize {
    let i = doc.insert(at, depth, "");
    doc.topics[i]
        .fields
        .insert("cell".into(), json!({"row":row,"column":col}));
    i
}
pub(super) fn add_row(doc: &mut Document, root: usize, columns: &[Column]) -> usize {
    let row = key();
    let first = doc.branch_end(root);
    for (offset, col) in columns.iter().enumerate() {
        insert_cell(doc, first + offset, doc.topics[root].depth + 1, row, col.id);
    }
    first
}
pub(super) fn add_column(doc: &mut Document, root: usize, rows: &[Record], col: u64) {
    let at = doc.branch_end(root);
    let depth = doc.topics[root].depth + 1;
    for row in rows {
        insert_cell(doc, doc.topics.len(), depth, row.id, col);
    }
    doc.topics[at..].rotate_right(rows.len());
}
impl Grid {
    pub fn insert_after(&self, doc: &mut Document, root: usize, after: Option<usize>) -> usize {
        let first = add_row(doc, root, &self.columns);
        let at = after
            .map_or(self.rows.len(), |r| r + 1)
            .min(self.rows.len());
        let t = &doc.topics[root];
        if self.columns.iter().any(|c| c.sort != 0) || t.fields["collection"]["order"].is_array() {
            // Materialize the visible order before manual insertion, so a blank
            // record doesn't jump away from the row the user picked.
            let mut order: Vec<_> = self.rows.iter().map(|row| row.id).collect();
            order.insert(
                at,
                doc.topics[first].fields["cell"]["row"].as_u64().unwrap(),
            );
            let schema = doc.topics[root].fields.get_mut("collection").unwrap();
            schema["order"] = json!(order);
            for column in schema["columns"].as_array_mut().unwrap() {
                if column.is_object() {
                    column["sort"] = json!(0);
                }
            }
        } else if let Some(next) = self
            .rows
            .get(at)
            .and_then(|r| r.cells.iter().flatten().min())
            .copied()
        {
            doc.topics[next..first + self.columns.len()].rotate_right(self.columns.len());
            return next;
        }
        first
    }
    pub fn read(doc: &Document, root: usize) -> Self {
        let t = &doc.topics[root];
        let mut columns: Vec<Column> =
            serde_json::from_value(t.fields["collection"]["columns"].clone()).unwrap_or_default();
        if columns.is_empty() {
            columns.push(Column::new("Column 1".into()));
        }
        let by_id: HashMap<_, _> = columns.iter().enumerate().map(|(i, c)| (c.id, i)).collect();
        let mut rows: Vec<Record> = vec![];
        let mut lookup = HashMap::<u64, usize>::new();
        let mut i = root + 1;
        while i < doc.topics.len() && doc.topics[i].depth > t.depth {
            let cell = doc.topics[i].fields.get("cell");
            let col = cell
                .and_then(|v| v["column"].as_u64())
                .and_then(|id| by_id.get(&id).copied())
                .unwrap_or(0);
            // A regular child moved into a table becomes a new record. Never
            // hide either topic when a duplicate has the same coordinates.
            let row = cell
                .and_then(|v| v["row"].as_u64())
                .unwrap_or_else(|| topic_row(&doc.topics[i]));
            let index = lookup
                .get(&row)
                .copied()
                .filter(|&r| rows[r].cells[col].is_none())
                .unwrap_or_else(|| {
                    let r = rows.len();
                    let id = if lookup.contains_key(&row) {
                        topic_row(&doc.topics[i])
                    } else {
                        row
                    };
                    lookup.insert(id, r);
                    rows.push(Record {
                        id,
                        cells: vec![None; columns.len()],
                    });
                    r
                });
            rows[index].cells[col] = Some(i);
            i = doc.branch_end(i);
        }
        if let Some(order) = t.fields["collection"]["order"].as_array() {
            let rank: HashMap<_, _> = order
                .iter()
                .filter_map(|v| v.as_u64())
                .enumerate()
                .map(|(i, id)| (id, i))
                .collect();
            rows.sort_by_key(|r| rank.get(&r.id).copied().unwrap_or(usize::MAX));
        }
        // Sort the projection only. Nodes and their children stay in tree order.
        if let Some((c, col)) = columns.iter().enumerate().find(|(_, c)| c.sort != 0) {
            let topic = |row: &Record| row.cells[c].map(|i| &doc.topics[i]);
            let text = |row: &Record| topic(row).map_or("", |t| t.title.trim());
            let number = |row: &Record| text(row).parse::<f64>().unwrap_or(f64::NAN);
            rows.sort_by(|a, b| {
                let order = match col.kind.as_str() {
                    "Boolean" => topic(a)
                        .and_then(|t| t.checked)
                        .unwrap_or(false)
                        .cmp(&topic(b).and_then(|t| t.checked).unwrap_or(false)),
                    "Numeric" => number(a).total_cmp(&number(b)),
                    _ => text(a).cmp(text(b)),
                };
                if col.sort < 0 { order.reverse() } else { order }
            });
        }
        Self { columns, rows }
    }
    // Ordinary topics dragged into the table implicitly occupy the first
    // column. Bind them to its ID before changing the order of the schema.
    pub(super) fn pin_first_column(&self, doc: &mut Document) {
        let first = self.columns[0].id;
        for row in &self.rows {
            if let Some(i) = row.cells[0] {
                let fields = &mut doc.topics[i].fields;
                if fields.get("cell").is_none_or(|v| {
                    v["column"].as_u64() != Some(first) || v["row"].as_u64() != Some(row.id)
                }) {
                    fields.insert("cell".into(), json!({"column":first,"row":row.id}));
                }
            }
        }
    }
    pub fn locate(&self, i: usize) -> Option<(usize, usize)> {
        self.rows.iter().enumerate().find_map(|(r, row)| {
            row.cells
                .iter()
                .position(|&cell| cell == Some(i))
                .map(|c| (r, c))
        })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sorting_and_extending_the_projection_keep_records_and_siblings_intact() {
        let mut d = Document::new();
        let root = d.insert(1, 1, "Counts");
        initialize(&mut d, root);
        let mut cols = Grid::read(&d, root).columns;
        cols[1].kind = "Numeric".into();
        cols[1].sort = 1;
        d.topics[2].title = "First".into();
        d.topics[3].title = "12".into();
        let second = add_row(&mut d, root, &cols);
        d.topics[second + 1].title = "2".into();
        d.insert(d.topics.len(), 1, "Outside");
        d.topics[root].fields.get_mut("collection").unwrap()["columns"] = json!(cols);
        let grid = Grid::read(&d, root);
        assert_eq!(grid.rows[0].cells[0], Some(second));
        let column = Column::new("Notes".into());
        add_column(&mut d, root, &grid.rows, column.id);
        cols.push(column);
        d.topics[root].fields.get_mut("collection").unwrap()["columns"] = json!(cols);
        let grid = Grid::read(&d, root);
        assert_eq!(grid.rows.len(), 2);
        assert_eq!(grid.rows[0].cells[4], Some(10));
        assert_eq!(d.topics[d.branch_end(root)].title, "Outside");
        assert_eq!(d.topics[2].title, "First");
    }
    #[test]
    fn convert_in_place_preserves_title_identity_and_descendants() {
        let mut d = Document::new();
        let root = d.insert(1, 1, "Word List");
        let id = d.topics[root].id().to_owned();
        d.topics[root].fields.insert("folded".into(), json!(true));
        d.insert(2, 2, "Tener");
        d.insert(3, 3, "Tengo");
        d.insert(4, 2, "Hablar");
        d.insert(5, 1, "Outside");
        initialize(&mut d, root);
        assert_eq!(d.topics[root].title, "Word List");
        assert_eq!(d.topics[root].id(), id);
        assert!(d.topics[root].embedded());
        let grid = Grid::read(&d, root);
        assert_eq!(grid.rows.len(), 2);
        assert_eq!(grid.locate(2), Some((0, 0)));
        assert_eq!(grid.locate(4), Some((1, 0)));
        assert_eq!(d.branch_end(2), 4);
        assert_eq!(d.branch_end(root), 5);
    }
    #[test]
    fn inserting_before_implicit_cells_keeps_rows_and_descendants() {
        let mut d = Document::new();
        let root = d.insert(1, 1, "Projects");
        initialize(&mut d, root);
        let i = d.insert(d.branch_end(root), 2, "Dragged topic");
        d.insert(i + 1, 3, "Notes");
        let mut grid = Grid::read(&d, root);
        grid.pin_first_column(&mut d);
        let col = Column::new("Priority".into());
        add_column(&mut d, root, &grid.rows, col.id);
        grid.columns.insert(0, col);
        d.topics[root].fields.get_mut("collection").unwrap()["columns"] = json!(grid.columns);
        let result = Grid::read(&d, root);
        assert_eq!(result.rows.len(), 2);
        assert_eq!(result.locate(i), Some((1, 1)));
        assert!(result.rows.iter().all(|r| r.cells[0].is_some()));
        assert_eq!(d.branch_end(i), i + 2);
    }
    #[test]
    fn insert_below_keeps_cell_children_and_later_rows_intact() {
        let mut d = Document::new();
        let root = d.insert(1, 1, "Vocabulary");
        initialize(&mut d, root);
        d.insert(4, 3, "Conjugation");
        let cols = Grid::read(&d, root).columns;
        let second = add_row(&mut d, root, &cols);
        d.topics[second].title = "Next".into();
        d.insert(d.topics.len(), 1, "Outside");
        let grid = Grid::read(&d, root);
        let inserted = grid.insert_after(&mut d, root, Some(0));
        let grid = Grid::read(&d, root);
        assert_eq!(grid.locate(inserted), Some((1, 0)));
        assert_eq!(d.topics[grid.rows[2].cells[0].unwrap()].title, "Next");
        assert_eq!(d.topics[4].title, "Conjugation");
        assert_eq!(d.topics[d.branch_end(root)].title, "Outside");
    }
    #[test]
    fn collection_roundtrip_with_nested_topics() {
        let mut d = Document::new();
        let root = d.insert(1, 1, "Vocabulary");
        initialize(&mut d, root);
        let cols = Grid::read(&d, root).columns;
        d.topics[2].title = "To have".into();
        d.topics[3].title = "Tener".into();
        d.insert(4, 3, "Tengo");
        d.topics[5].title = "Ter".into();
        let second = add_row(&mut d, root, &cols);
        d.topics[second + 2].title = "Coração".into();
        let id = d.topics[5].id().to_owned();
        let d = crate::records::parse(&crate::records::encode(&d).unwrap()).unwrap();
        let g = Grid::read(&d, root);
        assert_eq!(g.rows.len(), 2);
        assert_eq!(g.locate(4), None);
        assert_eq!(d.topics[g.rows[0].cells[2].unwrap()].id(), id);
        assert_eq!(d.topics[g.rows[1].cells[2].unwrap()].title, "Coração");
    }
}
