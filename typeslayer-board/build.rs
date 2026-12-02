// Gives unit tests a scratch directory inside `target/`, never the system
// temp directory. (CARGO_TARGET_TMPDIR itself only exists for integration
// tests.)
fn main() {
    let out = std::env::var("OUT_DIR").unwrap_or_default();
    println!("cargo:rustc-env=CARGO_TARGET_TMPDIR_FALLBACK={out}/scratch");
    println!("cargo:rerun-if-changed=build.rs");
}
