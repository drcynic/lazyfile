//! Builds the syntax set for highlighting once, at build time: syntect's own syntaxes
//! plus the ones in `src/syntaxes/` (grammars syntect lacks, like TOML). The binary
//! loads the finished set, so it carries no grammar parser.
fn main() {
    println!("cargo:rerun-if-changed=src/syntaxes");
    let mut b = syntect::parsing::SyntaxSet::load_defaults_newlines().into_builder();
    b.add_from_folder("src/syntaxes", true).expect("the grammars in src/syntaxes");
    let set = b.build();
    let out = std::path::Path::new(&std::env::var("OUT_DIR").unwrap()).join("syntaxes.packdump");
    syntect::dumps::dump_to_uncompressed_file(&set, out).expect("the syntax set written");
}
