use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=assets/tplorer.res");
    println!("cargo:rerun-if-changed=Cargo.toml");
    println!("cargo:rerun-if-changed=.git/HEAD");

    let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    let res_path = format!("{}\\assets\\tplorer.res", manifest_dir);
    if std::path::Path::new(&res_path).exists() {
        println!("cargo:rustc-link-arg-bins={}", res_path);
    }

    // Embed short Git commit hash for diagnostics / Settings header
    let git_hash = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "dev".to_string());
    println!("cargo:rustc-env=TPLORER_GIT_HASH={}", git_hash);
}
