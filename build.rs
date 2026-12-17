use std::env;
use std::process::Command;
use std::path::PathBuf;

fn main() {
    let target = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let go = PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").unwrap()).join("go");

    let status = Command::new("go")
        .current_dir(&go)
        .args(["build", "-buildmode=c-archive", "-o"])
        .arg(target.join("libglamour.a"))
        .arg(".")
        .status();
    assert!(status.map_or(false, |s| s.success()), "go build failed");

    println!("cargo:rustc-link-search=native={}", target.to_string_lossy());
    println!("cargo:rustc-link-lib=static=glamour");

    println!("cargo:rustc-link-lib=framework=CoreFoundation");
    println!("cargo:rustc-link-lib=framework=Security");

    println!("cargo:rerun-if-changed=go");
}
