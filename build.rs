fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    generate_clipart_catalog();
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    for file in [
        "bigthoughts.rc",
        "assets/bigthoughts.ico",
        "LICENSE",
        "assets/LUCIDE-LICENSE.txt",
        "assets/STIX-OFL.txt",
        "assets/LATEX-RUST-NOTICE.txt",
        "assets/TYLAX-LICENSE.txt",
        "vendor/vello/LICENSE-MIT",
        "assets/openclipart/CC0.txt",
        "assets/openclipart/catalog.tsv",
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    embed_resource::compile_for("bigthoughts.rc", ["bigthoughts"], embed_resource::NONE)
        .manifest_required()
        .expect("compile BigThoughts Windows resources");
}

fn generate_clipart_catalog() {
    use std::fmt::Write;
    use std::path::PathBuf;
    const CATALOG: &str = "assets/openclipart/catalog.tsv";
    println!("cargo:rerun-if-changed=assets/openclipart");
    let table = std::fs::read_to_string(CATALOG).expect("read the OpenClipArt catalog");
    let root = PathBuf::from(std::env::var_os("CARGO_MANIFEST_DIR").unwrap());
    let mut rust = String::from("pub(crate) static ITEMS: &[Clipart] = &[\n");
    let mut ids = std::collections::HashSet::new();
    for row in table.lines().skip(1) {
        let fields: Vec<_> = row.split('\t').collect();
        let [
            id,
            title,
            source,
            upstream_title,
            _artist,
            _download,
            _sha256,
            keywords,
            categories,
        ] = fields.as_slice()
        else {
            panic!("Invalid OpenClipArt catalog row: {row}");
        };
        assert!(
            id.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
                && ids.insert(*id),
            "Invalid or duplicate clipart id {id}"
        );
        assert!(source.starts_with("https://openclipart.org/detail/"));
        let file = format!("{id}.svg");
        let path = root.join("assets/openclipart").join(&file);
        let search = format!("{title} {upstream_title} {keywords}").to_lowercase();
        let mut category_bits = 0;
        for category in categories.split_whitespace() {
            category_bits |= match category {
                "tech" => 1,
                "business" => 2,
                "general" => 0,
                _ => panic!("Unknown clipart category: {category}"),
            };
        }
        writeln!(rust, "    Clipart {{ label: {title:?}, keywords: {search:?}, categories: {category_bits}, file: {file:?}, bytes: include_bytes!({path:?}) }},").unwrap();
    }
    rust.push_str("];\n");
    std::fs::write(
        PathBuf::from(std::env::var_os("OUT_DIR").unwrap()).join("clipart.rs"),
        rust,
    )
    .expect("generate the OpenClipArt catalog");
}
