fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent".into())
        .with_bundled_translations("lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    slint_build::compile_with_config("ui/main.slint", config).expect("the interface does not compile");
    println!("cargo:rerun-if-changed=lang");
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        console();
    }

    #[cfg(windows)]
    if std::env::var_os("CARGO_CFG_WINDOWS").is_some() {
        println!("cargo:rerun-if-changed=assets/icon.ico");
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico");
        res.set("ProductName", "MServer");
        res.set("FileDescription", "MServer");
        res.compile().expect("the program's resources do not compile");
    }
}

/// `MServer.com` for terminals, from `console/main.rs`; the program carries it and puts it beside
/// itself.
fn console() {
    use std::env::var;
    println!("cargo:rerun-if-changed=console/main.rs");
    let out = std::path::Path::new(&var("OUT_DIR").unwrap()).join("console.bin");
    let target = var("TARGET").unwrap();
    let mut c = std::process::Command::new(var("RUSTC").unwrap());
    c.args(["console/main.rs", "--edition=2021", "--crate-name=mserver_console"])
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
        // `cargo check` for Windows elsewhere works without its linker.
        if cfg!(windows) {
            panic!("console/main.rs does not compile");
        }
        println!("cargo:warning=no linker for {target}: MServer.com is missing from this build");
        std::fs::write(&out, []).unwrap();
    }
}
