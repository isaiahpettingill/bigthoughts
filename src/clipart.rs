#[derive(Clone, Copy, Debug, Default, Hash, PartialEq, Eq)]
pub(crate) enum Category {
    #[default]
    All,
    Tech,
    Business,
}
impl Category {
    pub const OPTIONS: [(Self, &'static str); 3] = [
        (Self::All, "All"),
        (Self::Tech, "Tech & AI"),
        (Self::Business, "Business & Data"),
    ];
    fn includes(self, art: &Clipart) -> bool {
        match self {
            Self::All => true,
            Self::Tech => art.categories & 1 != 0,
            Self::Business => art.categories & 2 != 0,
        }
    }
}

pub(crate) struct Clipart {
    pub label: &'static str,
    pub keywords: &'static str,
    pub file: &'static str,
    pub bytes: &'static [u8],
    categories: u8,
}

include!(concat!(env!("OUT_DIR"), "/clipart.rs"));

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
}

pub(crate) fn matching(category: Category, query: &str) -> Vec<usize> {
    let terms: Vec<_> = words(query).collect();
    let mut matches: Vec<_> = ITEMS
        .iter()
        .enumerate()
        .filter(|(_, art)| {
            category.includes(art)
                && terms.iter().all(|term| {
                    words(art.keywords).any(|word| {
                        word == *term || term.chars().count() != 2 && word.starts_with(term)
                    })
                })
        })
        .map(|(i, _)| i)
        .collect();
    if !terms.is_empty() {
        matches.sort_by_cached_key(|&i| {
            let label = ITEMS[i].label.to_lowercase();
            let exact = words(&label).eq(terms.iter().copied());
            let in_label = terms
                .iter()
                .all(|term| words(&label).any(|word| word == *term));
            (!exact, !in_label, i)
        });
    }
    matches
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_self_contained_and_matches_its_source_inventory() {
        let catalog = include_str!("../assets/openclipart/catalog.tsv");
        assert_eq!(ITEMS.len(), catalog.lines().count() - 1);
        for (art, row) in ITEMS.iter().zip(catalog.lines().skip(1)) {
            let fields: Vec<_> = row.split('\t').collect();
            assert_eq!(art.file, format!("{}.svg", fields[0]));
            assert!(fields[5].starts_with("https://openclipart.org/download/"));
            assert_eq!(crate::media::digest(art.bytes), fields[6], "{}", art.file);
            crate::media::svg_check(art.bytes).unwrap_or_else(|e| panic!("{}: {e}", art.file));
            let tree = resvg::usvg::Tree::from_data(art.bytes, &Default::default())
                .unwrap_or_else(|e| panic!("{}: {e}", art.file));
            assert!(!tree.root().children().is_empty(), "{}", art.file);
        }
    }

    #[test]
    fn default_library_covers_every_reference_subject() {
        let visible = matching(Category::All, "");
        let files: std::collections::HashSet<_> = visible.iter().map(|&i| ITEMS[i].file).collect();
        let reference = include_str!("../assets/openclipart/ithoughts-subjects.tsv");
        assert_eq!(reference.lines().count() - 1, 128);
        for row in reference.lines().skip(1) {
            let (id, subject) = row.split_once('\t').unwrap();
            assert!(
                files.contains(format!("{id}.svg").as_str()),
                "Missing {subject}"
            );
        }
        assert!(visible.len() >= 200);
    }

    #[test]
    fn specialty_filters_and_search_find_labeled_art() {
        let files = |category, query| {
            matching(category, query)
                .into_iter()
                .map(|i| ITEMS[i].file)
                .collect::<Vec<_>>()
        };
        assert_eq!(files(Category::Tech, "ai chip")[0], "extra-ai-chip.svg");
        assert!(files(Category::Business, "database").contains(&"database.svg"));
        assert!(
            files(Category::Business, "database search").contains(&"extra-search-database.svg")
        );
        assert!(files(Category::Tech, "potted plant").is_empty());
        assert_eq!(files(Category::All, "potted plant"), ["potted-plant.svg"]);
    }

    #[test]
    fn inserting_clipart_copies_the_vector_into_the_project() {
        let work = crate::workspace::Workspace::fresh(crate::document::Document::new()).unwrap();
        let art = &ITEMS[0];
        let reference = crate::media::copy_into(&work.path, art.file, art.bytes).unwrap();
        assert!(reference.starts_with("map.media/"));
        let path = crate::document::resolve_media(&work.path, &reference).unwrap();
        assert_eq!(std::fs::read(path).unwrap(), art.bytes);
    }
}
