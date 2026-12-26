//! Tries Node versions and the software already on this computer for real.
//!
//!     cargo run -p mserver-core --example local -- scan
//!     cargo run -p mserver-core --example local -- node <new data dir>
//!     cargo run -p mserver-core --example local -- plain <new data dir> <nginx.exe or redis-server.exe>…
//!     cargo run -p mserver-core --example local -- service <new data dir> <part of a Windows service's name>
//!     cargo run -p mserver-core --example local -- brew <new data dir> <formula with a service>
//!     cargo run -p mserver-core --example local -- path <new data dir>
//!
//! `scan` changes nothing. `service` and `brew` start and stop what they are told to, and `path`
//! changes the PATH of this account and of the computer, so they are meant for a test machine.

use anyhow::{bail, ensure, Context, Result};
use mserver_core::local::{self, Action, Found, Origin};
use mserver_core::{node, sys, Paths};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::atomic::AtomicBool;
use std::time::Instant;

fn main() -> Result<()> {
    mserver_core::i18n::set("en");
    sys::init();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let t = Instant::now();
    match args.as_slice() {
        ["scan"] => {
            let list = local::scan(&Paths::new(std::env::temp_dir().join("no-mserver-here")), &[]);
            show(&list);
        }
        ["node", dir] => versions(&fresh(dir)?)?,
        ["plain", dir, exes @ ..] => plain(&fresh(dir)?, exes)?,
        ["service", dir, name] => service(&fresh(dir)?, name)?,
        ["brew", dir, formula] => brew(&fresh(dir)?, formula)?,
        ["path", dir] => path(&fresh(dir)?)?,
        // MServer starts itself like this with administrator rights.
        #[cfg(windows)]
        ["--system-path", "remove", dir] => return mserver_core::envvar::system_path(dir, false),
        _ => bail!("see the start of this file for usage"),
    }
    println!("ALL OK in {:.1} s", t.elapsed().as_secs_f32());
    Ok(())
}

fn fresh(dir: &str) -> Result<Paths> {
    ensure!(!Path::new(dir).exists(), "{dir} already exists");
    Ok(Paths::new(std::path::absolute(dir)?))
}

fn show(list: &[Found]) {
    for (f, s) in list.iter().zip(local::states(list)) {
        let state = match (f.server, s.running) {
            (false, _) => "",
            (_, true) => "RUNNING",
            _ => "stopped",
        };
        let origin = match &f.origin {
            Origin::Plain => "",
            Origin::WinService(_) => "service",
            Origin::Brew { .. } => "brew",
        };
        println!(
            "{:<28} {:<12} {:<8} {:<8} {:<6} start:{:<5} {} conf:{}",
            f.name,
            f.version,
            origin,
            state,
            s.port.map(|p| p.to_string()).unwrap_or_default(),
            !f.server || f.can_start(),
            f.exe.display(),
            f.conf().map(|c| c.display().to_string()).unwrap_or_default()
        );
        if !f.latest.is_empty() {
            println!("    newer: {}", f.latest);
        }
    }
}

// ---- Node ----------------------------------------------------------------------------------

/// Runs a command the way a terminal with MServer's `bin` on its PATH does.
fn terminal(paths: &Paths, dir: &Path, name: &str, args: &[&str]) -> Result<Output> {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let path = std::env::join_paths(std::iter::once(paths.bin()).chain(std::env::split_paths(&old)))?;
    let exe = paths.bin().join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let out = Command::new(&exe)
        .args(args)
        .current_dir(dir)
        .env("PATH", path)
        // Settings of whoever runs this test, such as a folder for all global packages.
        .env_remove("npm_config_prefix")
        .env_remove("NPM_CONFIG_PREFIX")
        .env("npm_config_userconfig", paths.root().join("npmrc"))
        .output()
        .with_context(|| exe.display().to_string())?;
    Ok(out)
}

fn says(paths: &Paths, dir: &Path, name: &str, args: &[&str]) -> Result<String> {
    let o = terminal(paths, dir, name, args)?;
    let text = |b: &[u8]| String::from_utf8_lossy(b).trim().to_string();
    ensure!(
        o.status.success(),
        "{name} {args:?} in {}: {}\n{}\n{}",
        dir.display(),
        o.status,
        text(&o.stdout),
        text(&o.stderr)
    );
    Ok(text(&o.stdout))
}

fn versions(paths: &Paths) -> Result<()> {
    let all = node::releases()?;
    let newest = |major: &str| {
        let r = all.iter().find(|r| r.version.starts_with(&format!("{major}.")));
        r.map(|r| r.version.clone()).context("release")
    };
    let (a, b) = (newest("20")?, newest("22")?);
    println!("{} releases, testing with {a} and {b}", all.len());
    std::thread::scope(|s| {
        let jobs = [&a, &b].map(|v| s.spawn(|| node::install(paths, v, &AtomicBool::new(false), &|_| ())));
        jobs.into_iter().try_for_each(|j| j.join().unwrap())
    })?;
    ensure!(node::installed(paths) == [b.clone(), a.clone()], "installed versions");
    node::set_global(paths, &b)?;

    let work = paths.root().join("work");
    let dir = |name: &str| -> Result<PathBuf> {
        let d = work.join(name).join("src");
        std::fs::create_dir_all(&d)?;
        Ok(d)
    };
    let (plain, project, rc) = (dir("plain")?, dir("my project 中文")?, dir("rc")?);
    node::set_project(paths, project.parent().unwrap(), &a)?;
    std::fs::write(rc.parent().unwrap().join(".nvmrc"), "20\n")?;
    for (d, v) in [(&plain, &b), (&project, &a), (&rc, &a)] {
        ensure!(
            says(paths, d, "node", &["-v"])? == format!("v{v}"),
            "node in {}",
            d.display()
        );
        // Programs started by node get the same version.
        let nested = "console.log(require('child_process').execSync('node -v').toString().trim())";
        ensure!(
            says(paths, d, "node", &["-e", nested])? == format!("v{v}"),
            "nested node"
        );
        let npm = says(paths, d, "npm", &["prefix", "-g"])?;
        ensure!(
            sys::same_path(Path::new(&npm), &node::home(paths, v)),
            "npm prefix {npm}"
        );
    }
    println!("versions follow the folder");

    let odd = ["a b", "\"q\"", "100%PATH%", "x&y|z", "", "中文", "back\\", "^!"];
    let mut args = vec!["-p", "JSON.stringify(process.argv.slice(1))", "--"];
    args.extend(odd);
    let got: Vec<String> = serde_json::from_str(&says(paths, &plain, "node", &args)?)?;
    ensure!(got == odd, "arguments changed: {got:?}");
    let code = terminal(paths, &plain, "node", &["-e", "process.exit(37)"])?
        .status
        .code();
    ensure!(code == Some(37), "exit code {code:?}");
    println!("arguments and exit codes pass through");

    // A global package belongs to one version, and gets a command.
    says(paths, &project, "npm", &["install", "-g", "semver@7"])?;
    ensure!(
        says(paths, &project, "semver", &["1.2.3", "-r", ">=1"])? == "1.2.3",
        "global command"
    );
    let missing = terminal(paths, &plain, "semver", &["1.2.3"])?;
    let text = String::from_utf8_lossy(&missing.stderr).into_owned();
    ensure!(
        !missing.status.success() && text.contains("npm install -g semver"),
        "{text}"
    );
    says(paths, &project, "npm", &["uninstall", "-g", "semver"])?;
    ensure!(
        terminal(paths, &project, "semver", &[]).is_err(),
        "the command should be gone"
    );
    println!("global packages come and go");

    std::fs::write(rc.join(".nvmrc"), "16\n")?;
    let missing = terminal(paths, &rc, "node", &["-v"])?;
    let text = String::from_utf8_lossy(&missing.stderr).into_owned();
    ensure!(
        !missing.status.success() && text.contains("Node 16") && text.contains(".nvmrc"),
        "{text}"
    );
    println!("a missing version is explained: {}", text.trim());

    node::uninstall(paths, &b)?;
    ensure!(node::config(paths)?.global.is_empty(), "global version");
    ensure!(
        says(paths, &project, "node", &["-v"])? == format!("v{a}"),
        "other version"
    );
    node::uninstall(paths, &a)?;
    ensure!(
        !paths
            .bin()
            .join(format!("node{}", std::env::consts::EXE_SUFFIX))
            .exists(),
        "launchers should be gone"
    );
    std::fs::remove_dir_all(paths.root())?;
    Ok(())
}

/// What a terminal opened now runs as `node`.
fn new_terminal(dir: &Path) -> Result<String> {
    #[cfg(windows)]
    let mut c = {
        let mut c = Command::new("cmd");
        let folders = mserver_core::envvar::search_path();
        c.args(["/c", "node -v"]).env("PATH", std::env::join_paths(folders)?);
        c
    };
    #[cfg(not(windows))]
    let mut c = {
        let mut c = Command::new("/bin/zsh");
        c.args(["-lic", "node -v"]).env("PATH", "/usr/bin:/bin:/usr/sbin:/sbin");
        c
    };
    let o = c.current_dir(dir).output()?;
    Ok(String::from_utf8_lossy(&o.stdout).trim().to_string())
}

/// Turns "use in terminals" on and off again.
fn path(paths: &Paths) -> Result<()> {
    use mserver_core::{envvar, Settings};
    paths.prepare()?;
    let state = || -> String {
        #[cfg(windows)]
        return format!("{:?}", envvar::search_path());
        #[cfg(not(windows))]
        return std::fs::read_to_string(Path::new(&std::env::var("HOME").unwrap()).join(".zshrc")).unwrap_or_default();
    };
    let (before, other) = (state(), new_terminal(paths.root())?);
    node::install(paths, "18.20.8", &AtomicBool::new(false), &|_| ())?;
    let set = |on| {
        let s = Settings {
            enable_env: on,
            ..Default::default()
        };
        envvar::apply(paths, &s)
    };
    set(true)?;
    let front = envvar::node_in_front(paths);
    println!(
        "terminals had {other:?}, now {:?}, in front {front:?}",
        new_terminal(paths.root())?
    );
    #[cfg(windows)]
    if front.is_some() {
        envvar::system_path(&paths.bin().display().to_string(), true)?;
        ensure!(envvar::node_in_front(paths).is_none(), "still not first");
    }
    let now = new_terminal(paths.root())?;
    ensure!(now == "v18.20.8", "a new terminal uses {now:?}");
    set(false)?;
    let now = new_terminal(paths.root())?;
    ensure!(now == other, "terminals had {other:?} and got {now:?}");
    ensure!(state() == before, "not as before:\n{before}\n{}", state());
    println!("terminals use MServer's Node, and are as before when it is turned off");
    Ok(())
}

// ---- servers -------------------------------------------------------------------------------

fn running(f: &Found) -> bool {
    local::states(std::slice::from_ref(f))[0].running
}

fn cycle(paths: &Paths, f: &Found) -> Result<()> {
    for (action, on) in [
        (Action::Start, true),
        (Action::Restart, true),
        (Action::Stop, false),
        (Action::Start, true),
        (Action::Stop, false),
    ] {
        local::control(paths, f, action).with_context(|| format!("{action:?} {}", f.name))?;
        let s = &local::states(std::slice::from_ref(f))[0];
        println!("{} {action:?}: running {}, port {:?}", f.name, s.running, s.port);
        ensure!(s.running == on, "{} after {action:?}", f.name);
    }
    Ok(())
}

/// Copies of servers in folders of their own, on ports nobody uses.
fn plain(paths: &Paths, exes: &[&str]) -> Result<()> {
    paths.prepare()?;
    for exe in exes {
        let exe = PathBuf::from(exe);
        let name = exe.file_stem().context("name")?.to_string_lossy().into_owned();
        // Started by hand first, with arguments only the running process can tell.
        let args: Vec<String> = match name.as_str() {
            "redis-server" => {
                let conf = exe.with_file_name("other.conf");
                std::fs::write(&conf, "bind 127.0.0.1\nport 26399\nrequirepass s3cret\nsave \"\"\n")?;
                vec!["other.conf".into()]
            }
            "nginx" => {
                let conf = exe.parent().context("folder")?.join("conf/nginx.conf");
                let text = std::fs::read_to_string(&conf)?.replace("listen       80;", "listen 28099;");
                std::fs::write(&conf, text)?;
                vec![]
            }
            other => bail!("{other}?"),
        };
        let mut child = sys::command(&exe)
            .args(&args)
            .current_dir(exe.parent().unwrap())
            .spawn()?;
        std::thread::sleep(std::time::Duration::from_secs(1));
        let list = local::scan(paths, &[]);
        let f = list
            .iter()
            .find(|f| sys::same_path(&f.exe, &exe))
            .context("not found by the scan")?;
        println!(
            "found {} {} launch {:?} conf {:?}",
            f.name,
            f.version,
            f.launch,
            f.conf()
        );
        ensure!(
            running(f) && f.launch.as_ref().is_some_and(|l| l.seen && l.args == args),
            "launch"
        );
        ensure!(f.conf().is_some(), "configuration file");
        local::control(paths, f, Action::Stop)?;
        let _ = child.wait();
        ensure!(!running(f), "still running");
        // A later scan finds it stopped, and must not have forgotten how it was started.
        let again = local::scan(paths, &list);
        let f = again.iter().find(|g| g.id == f.id).context("forgotten")?;
        ensure!(f.launch.as_ref().is_some_and(|l| l.seen), "launch forgotten");
        cycle(paths, f)?;
    }
    Ok(())
}

fn service(paths: &Paths, name: &str) -> Result<()> {
    let list = local::scan(paths, &[]);
    show(&list);
    let f = list
        .iter()
        .find(|f| matches!(&f.origin, Origin::WinService(n) if n.to_lowercase().contains(&name.to_lowercase())))
        .context("no such service")?;
    if running(f) {
        local::control(paths, f, Action::Stop)?;
    }
    cycle(paths, f)
}

fn brew(paths: &Paths, formula: &str) -> Result<()> {
    let list = local::scan(paths, &[]);
    show(&list);
    let f = list
        .iter()
        .find(|f| matches!(&f.origin, Origin::Brew { formula: x, .. } if x == formula))
        .context("not found by the scan")?;
    ensure!(f.server, "{formula} has no service");
    cycle(paths, f)?;

    // Homebrew's own service must not bring back what MServer stops.
    let app = mserver_core::catalog::all()
        .into_iter()
        .find(|a| matches!(&a.source, mserver_core::catalog::Source::Brew(x) if x == formula));
    if let Some(s) = app.and_then(|a| a.service(paths)) {
        local::control(paths, f, Action::Start)?;
        mserver_core::service::stop(&s)?;
        std::thread::sleep(std::time::Duration::from_secs(3));
        ensure!(!running(f), "started again by itself");
        println!("stays stopped when MServer stops it");
    }

    local::check_updates()?;
    let list = local::scan(paths, &list);
    let old: Vec<&Found> = list.iter().filter(|f| !f.latest.is_empty()).collect();
    for f in &old {
        println!("newer: {} {} -> {}", f.name, f.version, f.latest);
    }
    if cfg!(target_arch = "x86_64") {
        println!("no upgrade: Homebrew would have to compile it");
        return Ok(());
    }
    // Small ones only: this is about the upgrade, not about waiting for downloads.
    let small = [
        "yq",
        "jq",
        "gh",
        "git-lfs",
        "tree",
        "wget",
        "xcbeautify",
        "swiftlint",
        "cmake",
    ];
    let Some(f) = old.iter().find(|f| small.contains(&f.name.as_str())) else {
        println!("nothing small to upgrade");
        return Ok(());
    };
    let cancel = std::sync::atomic::AtomicBool::new(false);
    local::upgrade(paths, f, &cancel, &|line| println!("  {line}"))?;
    let new = local::scan(paths, &list);
    let now = new.iter().find(|g| g.id == f.id).context("gone after the upgrade")?;
    println!("upgraded {} {} -> {}", f.name, f.version, now.version);
    ensure!(now.version != f.version && now.latest.is_empty(), "not upgraded");
    Ok(())
}
