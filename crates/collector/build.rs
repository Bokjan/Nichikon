//! Embeds the build date, the earliest time that the collector accepts from the system clock.

use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo::rerun-if-changed=src");
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let seconds = std::env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|text| text.parse().ok())
        .or_else(|| {
            let elapsed = SystemTime::now().duration_since(UNIX_EPOCH).ok()?;
            Some(elapsed.as_secs())
        })
        .unwrap_or(0);
    println!("cargo::rustc-env=BUILD_UNIX_TIME={seconds}");
}
