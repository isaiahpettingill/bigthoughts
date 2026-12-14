pub(crate) struct Clipart {
    pub label: &'static str,
    pub keywords: &'static str,
    pub file: &'static str,
    pub bytes: &'static [u8],
}

include!(concat!(env!("OUT_DIR"), "/clipart.rs"));

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_is_self_contained_and_matches_its_source_inventory() {
        let catalog = include_str!("../assets/openclipart/catalog.tsv");
        assert!(ITEMS.len() >= 120);
        assert_eq!(ITEMS.len(), catalog.lines().count() - 1);
        for (art, row) in ITEMS.iter().zip(catalog.lines().skip(1)) {
            let fields: Vec<_> = row.split('\t').collect();
            assert_eq!(art.file, format!("{}.svg", fields[0]));
            assert_eq!(crate::media::digest(art.bytes), fields[6], "{}", art.file);
            crate::media::svg_check(art.bytes).unwrap_or_else(|e| panic!("{}: {e}", art.file));
            let tree = resvg::usvg::Tree::from_data(art.bytes, &Default::default())
                .unwrap_or_else(|e| panic!("{}: {e}", art.file));
            assert!(!tree.root().children().is_empty(), "{}", art.file);
        }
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
