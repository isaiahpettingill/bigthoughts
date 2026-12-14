fn main() {
    println!("cargo:rerun-if-changed=build.rs");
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
    ] {
        println!("cargo:rerun-if-changed={file}");
    }
    embed_resource::compile_for("bigthoughts.rc", ["bigthoughts"], embed_resource::NONE)
        .manifest_required()
        .expect("compile BigThoughts Windows resources");
}
