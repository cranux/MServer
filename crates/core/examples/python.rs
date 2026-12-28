//! Tries the Python versions of uv with real software: installing, choosing, the commands in
//! terminals, and uninstalling.
//!
//!     cargo run -p mserver-core --example python -- <new folder>
//!
//! Everything goes into that folder, also what uv would keep in the home folder, so the Pythons of
//! this computer's uv are left alone. If there is a uv, that program is used too.

use anyhow::{bail, ensure, Context, Result};
use mserver_core::python::choose::{self, Python};
use mserver_core::python::{self, Uv};
use mserver_core::{catalog, install, local, removal, sys, Paths};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

fn main() -> Result<()> {
    mserver_core::i18n::set("en");
    sys::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [root] = args.as_slice() else {
        bail!("usage: python <new folder>")
    };
    ensure!(!Path::new(root).exists(), "{root} already exists");
    let root = std::path::absolute(root)?;
    std::fs::create_dir_all(&root)?;
    for (name, dir) in [
        ("UV_PYTHON_INSTALL_DIR", "pythons"),
        ("UV_PYTHON_BIN_DIR", "python-bin"),
        ("UV_CACHE_DIR", "cache"),
        ("UV_TOOL_DIR", "tools"),
        ("UV_TOOL_BIN_DIR", "tool-bin"),
        (if cfg!(windows) { "APPDATA" } else { "XDG_CONFIG_HOME" }, "config"),
    ] {
        std::env::set_var(name, root.join(dir));
    }
    std::env::set_var("UV_PYTHON_INSTALL_REGISTRY", "0");
    let t = Instant::now();
    run(&root, &|s| println!("[{:5.1}s] {s}", t.elapsed().as_secs_f32()))?;
    println!("ALL OK");
    Ok(())
}

fn text(out: &Output) -> String {
    let all = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    all.trim().into()
}

fn run(root: &Path, step: &dyn Fn(&str)) -> Result<()> {
    let paths = Paths::new(root.join("data"));
    let go = AtomicBool::new(false);
    let before = python::find_uv(&paths);
    step(&format!(
        "uv here before: {:?}",
        before.as_ref().map(|u| (&u.version, &u.exe))
    ));

    let app = catalog::find(catalog::UV).context("not in the catalog")?;
    install::install(&paths, &app, &go, &|_| ())?;
    let found = python::find_uv(&paths).context("no uv")?;
    ensure!(found.own == before.is_none(), "{found:?}");
    let own = Uv {
        exe: app.install_dir(&paths).join(choose::beside(Path::new("uv"), "uv")),
        version: String::new(),
        own: true,
        dir: root.join("pythons"),
    };
    ensure!(found.dir == own.dir, "{found:?}");
    step("installed uv");

    // As in a terminal whose PATH begins with MServer's folder.
    let old = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(paths.bin()).chain(std::env::split_paths(&old));
    let path = std::env::join_paths(dirs)?;
    let launcher = |name: &str| choose::beside(&paths.bin().join("x"), name);
    let call = |dir: &Path, name: &str, args: &[&str]| -> Result<Output> {
        let mut c = sys::command(launcher(name));
        let c = c.args(args).current_dir(dir).env("PATH", &path);
        c.output().with_context(|| name.to_string())
    };
    let elsewhere = root.join("elsewhere");
    let project = root.join("my project");
    let deep = project.join("src/x");
    std::fs::create_dir_all(&elsewhere)?;
    std::fs::create_dir_all(&deep)?;

    ensure!(!launcher("python").exists() && !launcher("uv").exists());
    python::refresh(&paths, Some(&own))?;
    ensure!(
        launcher("uv").exists() && !launcher("python").exists(),
        "only uv is there"
    );
    let said = text(&call(&elsewhere, "uv", &["--version"])?);
    ensure!(said.starts_with("uv "), "{said}");
    let said = text(&call(&elsewhere, "uvx", &["--version"])?);
    ensure!(said.starts_with("uvx "), "{said}");

    let all = python::releases(&paths, &own)?;
    let newest = |minor: &str| -> Result<Python> {
        let fits = |p: &&Python| p.usual() && !p.preview() && p.version.starts_with(minor);
        all.iter().find(fits).cloned().context(minor.to_string())
    };
    let (new, older) = (newest("3.13.")?, newest("3.12.")?);
    step(&format!(
        "{} versions; {} and {}",
        all.len(),
        new.version,
        older.version
    ));

    // Given up halfway.
    let stop = AtomicBool::new(false);
    let r = python::install(&paths, &own, &new.key, &stop, &|_| stop.store(true, Ordering::Relaxed));
    ensure!(r.is_err() && own.installed().is_empty(), "cancelled");
    step("cancelled an installation");

    // In a terminal, with uv alone.
    let out = call(&elsewhere, "uv", &["python", "install", "--no-bin", &older.version])?;
    ensure!(out.status.success(), "{}", text(&out));
    ensure!(
        launcher("python").exists(),
        "the commands follow what uv does in a terminal"
    );
    ensure!(own.installed() == [older.clone()], "{:?}", own.installed());
    step("installed one in a terminal");

    let steps = std::cell::RefCell::new(vec![]);
    python::install(&paths, &found, &new.key, &go, &|s| {
        steps.borrow_mut().push(format!("{s:?}"))
    })?;
    step(&format!("installed the other: {}", steps.borrow().join(", ")));
    ensure!(own.installed() == [new.clone(), older.clone()]);

    ensure!(python::global_spec().is_none());
    python::set_global(&paths, &found, &new.key)?;
    ensure!(python::global(&own) == Some(new.clone()));
    let version = |dir: &Path, name: &str| -> Result<String> { Ok(text(&call(dir, name, &["--version"])?)) };
    for name in ["python", "python3"] {
        let said = version(&elsewhere, name)?;
        ensure!(said == format!("Python {}", new.version), "{name}: {said}");
    }
    for name in ["pip", "pip3"] {
        let said = version(&elsewhere, name)?;
        ensure!(said.starts_with("pip ") && said.contains("3.13"), "{name}: {said}");
    }
    step("the global version is used everywhere");

    python::add_project(&paths, Some(&found), &project)?;
    ensure!(python::projects(&paths)?[0].spec.is_none());
    python::set_project(&paths, &found, &project, &older.key)?;
    ensure!(python::projects(&paths)?[0].spec.as_deref() == Some(older.version.as_str()));
    let said = version(&deep, "python")?;
    ensure!(said == format!("Python {}", older.version), "{said}");
    // What it starts is of the same version, and arguments and the exit code arrive.
    let code = "import subprocess, sys; print(sys.argv[1:], flush=True); \
                subprocess.run(['python', '--version'], cwd=sys.argv[1]); sys.exit(7)";
    let there = elsewhere.display().to_string();
    let out = call(&deep, "python", &["-c", code, &there, "a \"b\" c", ""])?;
    ensure!(out.status.code() == Some(7), "{out:?}");
    let said = text(&out);
    ensure!(
        said.contains(&older.version) && said.contains(r#"'a "b" c', ''"#),
        "{said}"
    );
    step("a project has its own");

    let file = project.join(choose::FILE);
    for (spec, want) in [(">=3.12,<3.13", Some(&older)), ("3.13", Some(&new)), ("3.9", None)] {
        std::fs::write(&file, format!("{spec}\n"))?;
        let begun = Instant::now();
        let out = call(&deep, "python", &["--version"])?;
        let said = text(&out);
        match want {
            Some(p) => ensure!(said == format!("Python {}", p.version), "{spec}: {said}"),
            None => ensure!(
                !out.status.success() || said.starts_with("Python 3.9."),
                "{spec}: {said}"
            ),
        }
        step(&format!("{spec}: {said} ({} ms)", begun.elapsed().as_millis()));
    }
    // A file from somewhere else names a program.
    let evil = launcher("uv").display().to_string();
    std::fs::write(&file, &evil)?;
    let out = call(&deep, "python", &["--version"])?;
    ensure!(!out.status.success() && text(&out).starts_with("MServer: "), "{out:?}");

    // Without that file, the project's own decides, and not the global version.
    std::fs::remove_file(&file)?;
    let require = |versions: &str| {
        let text = format!("[project]\nname = \"x\"\nversion = \"1\"\nrequires-python = \"{versions}\"\n");
        std::fs::write(project.join(choose::PROJECT), text)
    };
    require(">=3.12,<3.13")?;
    let said = version(&deep, "python")?;
    ensure!(said == format!("Python {}", older.version), "{said}");
    let picks = python::picks(&paths, &found);
    ensure!(
        picks.len() == 1 && picks[0].key.as_ref() == Some(&older.key),
        "{picks:?}"
    );
    step("pyproject.toml decides");
    require(">=3.13")?;
    let e = python::set_project(&paths, &found, &project, &older.key).expect_err("too old");
    ensure!(!file.exists());
    step(&format!("refused: {e:#}"));
    python::set_project(&paths, &found, &project, &new.key)?;
    ensure!(file.exists());

    // Something that depends on one of them.
    let venv = root.join("tools").join("some-tool");
    let out = call(&elsewhere, "python", &["-m", "venv", &venv.display().to_string()])?;
    ensure!(out.status.success(), "{}", text(&out));
    let said = python::removal_text(&paths, &found, &new.key);
    let project_line = project.display().to_string();
    for part in ["some-tool", "the global version", &project_line] {
        ensure!(said.contains(part), "{part} is not in {said}");
    }
    ensure!(!python::removal_text(&paths, &found, &older.key).contains("some-tool"));

    let home = own.home(&new.key);
    let count = |dir: &Path| walk(dir).len();
    let files = count(&home);
    if cfg!(windows) {
        let mut busy = sys::command(launcher("python"))
            .args(["-c", "import time; print(1, flush=True); time.sleep(60)"])
            .current_dir(&elsewhere)
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        let mut one = [0];
        std::io::Read::read_exact(busy.stdout.as_mut().context("output")?, &mut one)?;
        let e = python::uninstall(&paths, &found, &new.key).expect_err("in use");
        ensure!(count(&home) == files, "it lost files");
        step(&format!("in use: {e:#}"));
        busy.kill()?;
        busy.wait()?;
    }
    // The launcher takes its program along, which needs a moment.
    let mut tries = 0;
    while let Err(e) = python::uninstall(&paths, &found, &new.key) {
        tries += 1;
        ensure!(tries < 20, "{e:#}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    ensure!(python::global_spec().is_none(), "it was the global one");
    ensure!(launcher("python").exists() && own.installed() == [older.clone()]);
    step("uninstalled one");

    // The other one from the page with all software of this computer, which has to find it first.
    let exe = choose::program(&own.home(&older.key)).context("program")?;
    let mut dirs: Vec<PathBuf> = vec![exe.parent().context("folder")?.into()];
    dirs.extend(std::env::split_paths(&old));
    std::env::set_var("PATH", std::env::join_paths(dirs)?);
    let list = local::scan(&paths, &[]);
    let ours = list
        .iter()
        .find(|f| python::of_uv(f.real_exe()) == Some((own.dir.clone(), older.key.clone())));
    let ours = ours.context("the scan did not find it")?;
    ensure!((ours.kind.as_str(), ours.version.as_str()) == ("python", older.version.as_str()));
    let plan = removal::plan(&paths, ours, &list)?;
    ensure!(
        matches!(&plan.way, removal::Way::Uv { key, .. } if *key == older.key),
        "{:?}",
        plan.way
    );
    ensure!(plan.text(&paths).contains("with uv"), "{}", plan.text(&paths));
    ensure!(plan.run(&paths, &|_| ())?, "still there");
    ensure!(own.installed().is_empty());
    python::refresh(&paths, Some(&own))?;
    ensure!(!launcher("python").exists() && launcher("uv").exists());
    python::remove_project(&paths, &project)?;
    ensure!(python::projects(&paths)?.is_empty() && file.exists());
    install::uninstall(&paths, &app, &|_| ())?;
    python::refresh(&paths, None)?;
    let left: Vec<PathBuf> = walk(&paths.bin());
    ensure!(left.is_empty(), "{left:?}");
    step("uninstalled everything");
    Ok(())
}

fn walk(dir: &Path) -> Vec<PathBuf> {
    let mut v = vec![];
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        match e.path() {
            p if e.file_type().is_ok_and(|t| t.is_dir()) => v.extend(walk(&p)),
            p => v.push(p),
        }
    }
    v
}
