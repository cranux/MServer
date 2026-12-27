//! Compiles the launcher in `shim`, which becomes part of the program, as does TaskBoard.

use std::env::var;
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=shim/main.rs");
    println!("cargo:rerun-if-changed=src/node/choose.rs");
    println!("cargo:rerun-if-changed=src/python/choose.rs");
    println!("cargo:rerun-if-changed=src/conda/choose.rs");
    println!("cargo:rerun-if-changed=src/java/choose.rs");
    // rustc takes the oldest macOS the launcher runs on from here.
    println!("cargo:rerun-if-env-changed=MACOSX_DEPLOYMENT_TARGET");
    let out = std::path::Path::new(&var("OUT_DIR").unwrap()).join("shim.bin");
    let target = var("TARGET").unwrap();
    taskboard(&target);
    let mut c = Command::new(var("RUSTC").unwrap());
    c.args(["shim/main.rs", "--edition=2021", "--crate-name=mserver_shim"])
        .args(["-Copt-level=s", "-Cpanic=abort", "-Cstrip=symbols", "-Clto=fat"])
        .args(["-Ccodegen-units=1", "--target", &target])
        .arg("-o")
        .arg(&out);
    if let Ok(linker) = var("RUSTC_LINKER") {
        c.arg(format!("-Clinker={linker}"));
    }
    if let Ok(flags) = var("CARGO_ENCODED_RUSTFLAGS") {
        c.args(flags.split('\x1f').filter(|f| !f.is_empty()));
    }
    let ok = c.status().expect("rustc does not start").success();
    if !ok {
        // `cargo check` for another system works without that system's linker.
        let system = |t: &str| t.split('-').nth(2).unwrap_or("").to_string();
        assert!(
            system(&target) != system(&var("HOST").unwrap()),
            "the launcher does not compile"
        );
        println!(
            "cargo:warning=no linker for {target}: the launcher for Node, Python and Java is missing from this build"
        );
        std::fs::write(&out, []).unwrap();
    }
}

/// Takes along what `pnpm bundle` made in `taskboard`. Without it, the program has no TaskBoard, so
/// that working on the rest needs neither Node nor pnpm.
fn taskboard(target: &str) {
    let folder = "../../taskboard/bundle";
    println!("cargo:rerun-if-changed={folder}");
    let system = match target {
        "aarch64-apple-darwin" => "darwin-arm64",
        "x86_64-apple-darwin" => "darwin-x64",
        t if t.starts_with("x86_64-pc-windows") => "win32-x64",
        _ => "",
    };
    let bundle = std::fs::read(format!("{folder}/{system}.zip")).unwrap_or_default();
    if bundle.is_empty() {
        println!("cargo:warning=TaskBoard is missing from this build; `pnpm --dir taskboard bundle` makes it");
    }
    let out = std::path::Path::new(&var("OUT_DIR").unwrap()).join("taskboard.zip");
    std::fs::write(out, bundle).unwrap();
}
