fn main() {
    // `sqlx::migrate!` tracks the files it has seen, but not files that are added later.
    println!("cargo::rerun-if-changed=../../migrations");
}
