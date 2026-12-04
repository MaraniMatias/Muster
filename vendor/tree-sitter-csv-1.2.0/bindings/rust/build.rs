use std::{env, path::Path};

/// The three dialects, each in its own directory with the parser its own
/// `tree-sitter generate` wrote. Each `parser.c` includes its own
/// `tree_sitter/parser.h` from beside itself, so one build compiles all three
/// and their three entry points stay distinct.
const DIALECTS: [&str; 3] = ["csv", "psv", "tsv"];

fn main() {
    let mut build = cc::Build::new();
    build.std("c17");
    if build.get_compiler().is_like_msvc() {
        build.flag("-utf-8");
    }
    if env::var("TARGET").expect("Cargo must provide TARGET") == "wasm32-unknown-unknown" {
        let headers = env::var_os("DEP_TREE_SITTER_LANGUAGE_WASM_HEADERS")
            .expect("tree-sitter-language must provide WebAssembly headers");
        build.include(&headers);
        println!("cargo::rerun-if-changed={}", Path::new(&headers).display());
    }

    for dialect in DIALECTS {
        let source = Path::new(dialect).join("src");
        println!("cargo::rerun-if-changed={}", source.display());
        build.include(&source).file(source.join("parser.c"));
    }
    build.compile("tree-sitter-csv");
}
