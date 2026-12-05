fn main() {
    println!("cargo:rerun-if-changed=assets/tplorer.res");
    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let res_path = format!("{}\\assets\\tplorer.res", manifest_dir);
    if std::path::Path::new(&res_path).exists() {
        println!("cargo:rustc-link-arg-bins={}", res_path);
    }
}
