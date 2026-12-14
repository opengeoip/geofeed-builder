use std::env;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

fn main() {
    println!("cargo:rerun-if-changed=operators");
    let dir = Path::new(&env::var("CARGO_MANIFEST_DIR").unwrap()).join("operators");
    let mut names: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "toml")
        })
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_string())
        .collect();
    names.sort();

    let mut list = String::from("&[\n");
    for name in &names {
        let path = dir.join(format!("{name}.toml"));
        writeln!(list, "    ({name:?}, include_str!({path:?})),").unwrap();
    }
    list.push_str("]\n");
    let output = Path::new(&env::var("OUT_DIR").unwrap()).join("operators.rs");
    fs::write(output, list).unwrap();
}
