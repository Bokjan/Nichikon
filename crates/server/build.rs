use std::{
    env, fs,
    path::{Path, PathBuf},
    process::exit,
};

fn main() {
    // `sqlx::migrate!` tracks the files it has seen, but not files that are added later.
    println!("cargo::rerun-if-changed=../../migrations");

    println!("cargo::rerun-if-changed=build.rs");
    let root = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap());
    embed(&root.join("tests/web"), "web_example.rs");
    if env::var_os("CARGO_FEATURE_WEB").is_some() {
        let pages = root.join("../../web/dist");
        if !pages.join("index.html").is_file() {
            eprintln!(
                "\nThe feature \"web\" puts the pages of web/dist into the program, but they have \
                 not been built. Build them first:\n\n    \
                 pnpm --dir web install && pnpm --dir web build\n"
            );
            exit(1);
        }
        embed(&pages, "web_files.rs");
    }
}

/// Writes a list of all files in a directory as Rust code, for `src/web.rs`. Compressed copies
/// (`.br`, `.gz`) are not files of their own but belong to the one beside them.
fn embed(directory: &Path, output: &str) {
    println!("cargo::rerun-if-changed={}", directory.display());
    let mut files = Vec::new();
    collect(directory, &mut files);
    files.sort();
    let mut code = String::from("&[\n");
    for file in &files {
        let is_copy = file
            .extension()
            .is_some_and(|extension| extension == "br" || extension == "gz")
            && files.contains(&file.with_extension(""));
        if is_copy {
            continue;
        }
        let copy = |extension: &str| {
            let mut name = file.clone().into_os_string();
            name.push(extension);
            let copy = PathBuf::from(name);
            if files.contains(&copy) {
                format!("Some(include_bytes!({copy:?}))")
            } else {
                "None".to_owned()
            }
        };
        let path = file.strip_prefix(directory).unwrap();
        code += &format!(
            "File {{ path: {path:?}, plain: include_bytes!({file:?}), brotli: {}, gzip: {} }},\n",
            copy(".br"),
            copy(".gz"),
        );
    }
    code += "]\n";
    let output = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(output);
    fs::write(output, code).unwrap();
}

fn collect(directory: &Path, files: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(directory).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy();
        if path.is_dir() {
            collect(&path, files);
        } else if !name.starts_with('.') {
            // Those that begin with a dot are leftovers of the system, such as .DS_Store.
            files.push(path);
        }
    }
}
