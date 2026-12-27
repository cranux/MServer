//! Tries conda with real software: Java versions, environments with a Python, the commands in
//! terminals, and removing everything.
//!
//!     cargo run -p mserver-core --example conda -- <new folder> [<conda program>]
//!
//! Without a program, MServer's own micromamba is installed. Everything goes into that folder, also
//! what conda would keep in the home folder. Its path has to be short.

use anyhow::{bail, ensure, Context, Result};
use mserver_core::conda::{self, choose};
use mserver_core::install::{self, Step};
use mserver_core::{catalog, java, python, sys, Paths};
use std::path::{Path, PathBuf};
use std::process::Output;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Instant;

fn main() -> Result<()> {
    mserver_core::i18n::set("en");
    sys::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (root, program) = match args.as_slice() {
        [root] => (root, None),
        [root, program] => (root, Some(program)),
        _ => bail!("usage: conda <new folder> [<conda program>]"),
    };
    ensure!(!Path::new(root).exists(), "{root} already exists");
    let root = std::path::absolute(root)?;
    std::fs::create_dir_all(&root)?;
    for (name, dir) in [
        (if cfg!(windows) { "USERPROFILE" } else { "HOME" }, "home"),
        ("APPDATA", "home/roaming"),
        ("LOCALAPPDATA", "home/local"),
    ] {
        std::fs::create_dir_all(root.join(dir))?;
        std::env::set_var(name, root.join(dir));
    }
    if let Some(program) = program {
        std::env::set_var("CONDA_EXE", program);
        // So that something has to be downloaded, whatever it has already.
        std::env::set_var("CONDA_PKGS_DIRS", root.join("pkgs"));
    }
    let t = Instant::now();
    run(&root, program.is_none(), &|s| {
        println!("[{:5.1}s] {s}", t.elapsed().as_secs_f32())
    })?;
    println!("ALL OK");
    Ok(())
}

fn text(out: &Output) -> String {
    let all = String::from_utf8_lossy(&out.stdout) + String::from_utf8_lossy(&out.stderr);
    all.trim().into()
}

fn run(root: &Path, own: bool, step: &dyn Fn(&str)) -> Result<()> {
    let paths = Paths::new(root.join("data"));
    let go = AtomicBool::new(false);
    if own {
        ensure!(conda::find(&paths, None).is_none(), "there is another conda");
        let app = catalog::find(catalog::MICROMAMBA).context("not in the catalog")?;
        install::install(&paths, &app, &go, &|_| ())?;
    }
    let conda = conda::find(&paths, None).context("no conda")?;
    ensure!(conda.own == own && conda.classic != own, "{conda:?}");
    ensure!(conda::find(&paths, Some(&conda)).as_ref() == Some(&conda), "known");
    step(&format!("{}, {}", conda.label(), conda.root.display()));

    // As in a terminal whose PATH begins with MServer's folder.
    let old = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(paths.bin()).chain(std::env::split_paths(&old));
    let path = std::env::join_paths(dirs)?;
    let launcher = |name: &str| paths.bin().join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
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

    // ---- Java ----
    let all = java::releases(&paths, &conda)?;
    let newest = |major: &str| -> Result<String> {
        all.iter()
            .find(|v| v.starts_with(major))
            .cloned()
            .context(major.to_string())
    };
    let (new, older) = (newest("21.")?, newest("8.")?);
    step(&format!("{} versions of Java; {new} and {older}", all.len()));
    let javas = || java::all(&conda::envs(&paths, Some(&conda)), &[]);

    let stop = AtomicBool::new(false);
    let r = java::install(&paths, &conda, &new, &stop, &|s| {
        stop.store(matches!(s, Step::Downloading(_)), Ordering::Relaxed)
    });
    ensure!(r.is_err() && javas().is_empty(), "cancelled");
    ensure!(!conda::envs(&paths, Some(&conda))
        .iter()
        .any(|e| e.name.starts_with("java-")));
    step("cancelled an installation");

    let far = Mutex::new((0.0, vec![]));
    let home = java::install(&paths, &conda, &new, &go, &|s| {
        let mut far = far.lock().unwrap();
        match s {
            Step::Downloading(t) => far.0 = f64::max(far.0, t.done as f64 / t.total as f64),
            Step::Extracting => far.1.push("unpacking"),
            Step::Configuring => far.1.push("setting up"),
            Step::Output(_) => far.1.push("finding"),
        }
    })?;
    let far = far.into_inner().unwrap();
    ensure!(
        far.1.first() == Some(&"finding") && far.1.last() == Some(&"setting up"),
        "{far:?}"
    );
    step(&format!(
        "installed Java {new}, downloads seen up to {:.0} %",
        far.0 * 100.0
    ));
    ensure!(!launcher("java").exists(), "nothing was chosen yet");
    java::install(&paths, &conda, &older, &go, &|_| ())?;
    let list = javas();
    let versions: Vec<&str> = list.iter().map(|j| j.version.as_str()).collect();
    ensure!(
        versions == [&new, &older] && list.iter().all(|j| j.own_env().is_some()),
        "{list:?}"
    );
    ensure!(sys::same_path(&list[0].home, &home), "{list:?}");
    java::take_over(&paths, &list)?;
    java::set_global(&paths, &home)?;
    step(&format!("installed Java {older}"));

    let version = |dir: &Path| Ok::<_, anyhow::Error>(text(&call(dir, "java", &["-version"])?));
    let said = version(&elsewhere)?;
    ensure!(said.contains(&format!("version \"{new}\"")), "{said}");
    std::fs::write(project.join(".java-version"), "zulu-1.8\n")?;
    let said = version(&deep)?;
    ensure!(said.contains("version \"1.8.0_"), "{said}");
    std::fs::write(
        project.join("Hello.java"),
        "public class Hello { public static void main(String[] a) {
            System.out.println(System.getProperty(\"java.version\") + \" \" + System.getenv(\"JAVA_HOME\") + \" \" + a[0]); } }",
    )?;
    let out = call(&project, "javac", &["Hello.java"])?;
    ensure!(out.status.success(), "{}", text(&out));
    let said = text(&call(&project, "java", &["Hello", "a \"b\" c"])?);
    ensure!(
        said == format!(
            "{} {} a \"b\" c",
            older.replacen("8.0.", "1.8.0_", 1),
            list[1].home.display()
        ),
        "{said}"
    );
    std::fs::write(project.join(".java-version"), "11\n")?;
    let out = call(&project, "java", &["-version"])?;
    ensure!(
        !out.status.success() && text(&out).contains("Java 11 is needed"),
        "{}",
        text(&out)
    );
    java::add_project(&paths, &project)?;
    java::set_project(&paths, &project, Some(&home))?;
    let said = version(&deep)?;
    ensure!(said.contains(&new), "{said}");
    step("java and javac follow the folder");

    // ---- environments ----
    let offered = python::versions_of_conda(&paths, &conda)?;
    let wanted = offered.iter().find(|v| v.starts_with("3.13.")).context("3.13")?;
    step(&format!("Python {}", offered.join(", ")));
    let packages = [format!("python=={wanted}"), "pip".into()];
    let packages = [packages[0].as_str(), packages[1].as_str()];
    let env = conda::create(&paths, &conda, "data-science", &packages, &go, &|_| ())?;
    let r = conda::create(&paths, &conda, "data-science", &packages, &go, &|_| ());
    ensure!(r.is_err_and(|e| e.to_string().contains("already")), "twice");
    let r = conda::create(&paths, &conda, "nothing", &["python==3.1.99"], &go, &|_| ());
    let said = format!("{:#}", r.err().context("made of nothing")?);
    step(&format!("refused: {}", said.replace('\n', " / ")));
    let envs = conda::envs(&paths, Some(&conda));
    ensure!(!envs.iter().any(|e| e.name == "nothing"), "{envs:?}");
    let e = envs.iter().find(|e| e.name == "data-science").context("not listed")?;
    ensure!(
        sys::same_path(&e.dir, &env) && e.python.as_ref() == Some(wanted),
        "{e:?}"
    );
    ensure!(!launcher("python").exists());
    python::set_global_env(&paths, &e.dir)?;
    let code = "import sys,os,ssl,sqlite3;print(sys.version.split()[0],sys.prefix,os.environ['CONDA_PREFIX'])";
    let said = text(&call(&elsewhere, "python", &["-c", code])?);
    let dir = e.dir.display();
    ensure!(said == format!("{wanted} {dir} {dir}"), "{said}");
    let said = text(&call(&elsewhere, "pip", &["--version"])?);
    ensure!(said.contains("data-science") && said.contains("python 3.13"), "{said}");
    std::fs::write(project.join(".python-version"), "3.9\n")?;
    let out = call(&project, "python", &["--version"])?;
    ensure!(!out.status.success(), "{}", text(&out));
    python::add_project(&paths, None, &project)?;
    python::set_project_env(&paths, &project, Some(&e.dir))?;
    let said = text(&call(&deep, "python", &["--version"])?);
    ensure!(said == format!("Python {wanted}"), "{said}");
    step("python and pip follow the folder");

    if own {
        let said = text(&call(&elsewhere, choose::MICROMAMBA, &["env", "list"])?);
        ensure!(said.contains("data-science"), "{said}");
        step("micromamba in a terminal knows them too");
    }

    // ---- removing ----
    let used = python::env_removal_text(&paths, e);
    ensure!(
        used.contains("the global version") && used.contains("my project"),
        "{used}"
    );
    if cfg!(windows) {
        let mut c = sys::command(launcher("python"));
        let c = c.args(["-c", "input()"]).current_dir(&elsewhere).env("PATH", &path);
        let mut child = c.stdin(std::process::Stdio::piped()).spawn()?;
        std::thread::sleep(std::time::Duration::from_millis(700));
        let r = python::remove_env(&paths, &conda, e);
        drop(child.stdin.take());
        child.wait()?;
        ensure!(r.is_err_and(|e| e.to_string().contains("close the programs")), "in use");
        let said = text(&call(&elsewhere, "python", &["-c", code])?);
        ensure!(said.starts_with(wanted.as_str()), "still whole: {said}");
        step("one that is in use stays whole");
    }
    // Not from a package, as what pip installs.
    std::fs::write(e.dir.join("own file"), "")?;
    python::remove_env(&paths, &conda, e)?;
    ensure!(!e.dir.exists() && python::global_env(&paths).is_none());
    let out = call(&project, "python", &["--version"])?;
    ensure!(text(&out).contains("has no Python"), "{}", text(&out));
    python::remove_project(&paths, &project)?;
    ensure!(!launcher("python").exists());
    for j in &list {
        java::uninstall(&paths, &conda, j)?;
        ensure!(!j.home.exists(), "{j:?}");
    }
    let c = java::config(&paths)?.context("java.conf")?;
    ensure!(c.global == PathBuf::new() && c.homes.is_empty(), "{c:?}");
    let out = call(&project, "java", &["-version"])?;
    ensure!(text(&out).contains("There is no Java in"), "{}", text(&out));
    java::remove_project(&paths, &project)?;
    ensure!(!launcher("java").exists());
    let left = conda::envs(&paths, Some(&conda));
    ensure!(left.iter().all(|e| e.base), "{left:?}");
    step("everything is gone again");
    Ok(())
}
