fn main() {
    let manifest = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rustc-link-search={}", manifest);
    println!("cargo:rerun-if-changed=memory.x");
    println!("cargo:rerun-if-changed=src/main.rs");
}
