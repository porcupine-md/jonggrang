//! Compile the viewer's syntax set once, at build time: syntect's bundled
//! syntaxes plus the extra `.sublime-syntax` files in `syntaxes/` (TOML,
//! TypeScript), dumped to `$OUT_DIR/syntaxes.packdump` and embedded by
//! `src/highlight.rs`. Runtime cost: one dump load, as before.
use std::path::Path;
use syntect::dumps::dump_to_file;
use syntect::parsing::{SyntaxDefinition, SyntaxSet};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("syntaxes");
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut b = SyntaxSet::load_defaults_newlines().into_builder();
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .expect("read syntaxes/")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "sublime-syntax"))
        .collect();
    files.sort();
    for f in files {
        println!("cargo:rerun-if-changed={}", f.display());
        let src = std::fs::read_to_string(&f).expect("read syntax");
        let def = SyntaxDefinition::load_from_str(&src, true, None)
            .unwrap_or_else(|e| panic!("{}: {e}", f.display()));
        b.add(def);
    }
    let out = Path::new(&std::env::var("OUT_DIR").unwrap()).join("syntaxes.packdump");
    dump_to_file(&b.build(), out).expect("dump syntaxes");
}
