//! Reads the E-Bill release from Cargo.toml, so every run record names it without a copy to keep in step.

// standard library
// external crates
// local imports

// end imports

fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    let text = std::fs::read_to_string("Cargo.toml").expect("build.rs could not read Cargo.toml");
    let manifest: toml::Table = text.parse().expect("Cargo.toml is not valid TOML");
    let tag = manifest
        .get("dependencies")
        .and_then(|deps| deps.get("bcr-ebill-core"))
        .and_then(|dep| dep.get("tag"))
        .and_then(|tag| tag.as_str())
        .expect("Cargo.toml must pin bcr-ebill-core to an E-Bill release with `tag`");
    println!("cargo:rustc-env=EBILL_TAG={tag}");
}
