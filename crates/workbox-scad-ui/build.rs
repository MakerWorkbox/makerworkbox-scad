//! Embed the web catalog at compile time so the desktop app works offline.
use std::{env, fmt::Write, fs, path::PathBuf};

fn main() {
    println!("cargo:rerun-if-changed=../../app/examples");
    if env::var("CARGO_CFG_TARGET_ARCH").unwrap() == "wasm32" {
        return;
    }
    let catalog: Vec<serde_json::Value> =
        serde_json::from_str(&fs::read_to_string("../../app/examples/catalog.json").unwrap()).unwrap();
    let mut output = String::from("static EXAMPLES:&[Example]=&[\n");
    for entry in catalog {
        let field = |name: &str| entry[name].as_str().expect("Missing example metadata");
        let file = field("file");
        let stem = file.strip_suffix(".scad").unwrap();
        let title = field("title");
        let group = field("group");
        writeln!(
            output,
            "Example{{title:{title:?},group:{group:?},preview:asset!({:?}),files:&[",
            format!("previews/{stem}.png")
        )
        .unwrap();
        let extra = entry["extra"].as_array().into_iter().flatten().map(|n| n.as_str().unwrap());
        for name in std::iter::once(file).chain(extra) {
            assert!(
                name.chars().all(|c| c.is_ascii_alphanumeric() || "._-".contains(c)) && !matches!(name, "." | "..")
            );
            writeln!(output, "({name:?},asset!({:?})),", format!("files/{name}")).unwrap();
        }
        output.push_str("]},\n");
    }
    output.push_str("];");
    fs::write(PathBuf::from(env::var_os("OUT_DIR").unwrap()).join("examples.rs"), output).unwrap();
}
