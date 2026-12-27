//! Several Node versions side by side: one for everything, and others for single projects.

pub mod choose;

use crate::install::{unpack_to, Step};
use crate::local::{self, Found};
use crate::settings::write_atomic;
use crate::{i18n, net, Paths};
use anyhow::{bail, Context, Result};
use choose::{Config, Other};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

/// What `bin` offers as node, npm and so on. Built from `shim` by `build.rs`.
const LAUNCHER: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shim.bin"));

/// The second one is a complete copy, for where the first is slow or blocked.
const SOURCES: [&str; 2] = ["https://nodejs.org/dist", "https://npmmirror.com/mirrors/node"];

#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    pub version: String,
    pub date: String,
    /// Code name of a long-term support release, else empty.
    pub lts: String,
}

pub struct Project {
    pub dir: PathBuf,
    /// A version, or the folder of a Node MServer did not install.
    pub choice: String,
}

fn platform() -> (&'static str, &'static str) {
    match (cfg!(windows), cfg!(target_arch = "aarch64")) {
        (true, false) => ("win-x64-zip", "win-x64.zip"),
        (true, true) => ("win-arm64-zip", "win-arm64.zip"),
        (false, true) => ("osx-arm64-tar", "darwin-arm64.tar.gz"),
        (false, false) => ("osx-x64-tar", "darwin-x64.tar.gz"),
    }
}

fn parse_index(text: &str, file: &str) -> Result<Vec<Release>> {
    let list: Vec<serde_json::Value> = serde_json::from_str(text).context("index.json")?;
    Ok(list
        .iter()
        .filter(|r| r["files"].as_array().is_some_and(|f| f.iter().any(|x| x == file)))
        .filter_map(|r| {
            let version = r["version"].as_str()?.trim_start_matches('v');
            // Previews are left out.
            choose::parse_version(version)?;
            Some(Release {
                version: version.into(),
                date: r["date"].as_str().unwrap_or_default().into(),
                lts: r["lts"].as_str().unwrap_or_default().into(),
            })
        })
        .collect())
}

/// Everything there is for this computer, newest first.
pub fn releases() -> Result<Vec<Release>> {
    let mut last = None;
    for base in SOURCES {
        match net::get_text(&format!("{base}/index.json")).and_then(|t| parse_index(&t, platform().0)) {
            Ok(list) => return Ok(list),
            Err(e) => last = Some(e),
        }
    }
    Err(last.unwrap())
}

pub fn home(paths: &Paths, version: &str) -> PathBuf {
    choose::versions_dir(paths.root()).join(version)
}

pub fn installed(paths: &Paths) -> Vec<String> {
    choose::installed(paths.root())
}

/// `node.conf` is read, changed and written by several threads.
static CONF: Mutex<()> = Mutex::new(());

pub fn config(paths: &Paths) -> Result<Config> {
    let file = choose::conf_file(paths.root());
    match std::fs::read_to_string(&file) {
        Ok(t) => Ok(Config::parse(&t)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
        Err(e) => Err(e).with_context(|| file.display().to_string()),
    }
}

fn change(paths: &Paths, f: impl FnOnce(&mut Config)) -> Result<()> {
    let _guard = CONF.lock().unwrap_or_else(|e| e.into_inner());
    let old = config(paths)?;
    let mut new = old.clone();
    f(&mut new);
    // The launcher speaks the language MServer does.
    new.lang = i18n::code().into();
    if new == old {
        return Ok(());
    }
    write_atomic(&choose::conf_file(paths.root()), new.text().as_bytes())
}

pub fn install(paths: &Paths, version: &str, cancel: &AtomicBool, on: &dyn Fn(Step)) -> Result<()> {
    paths.prepare()?;
    if choose::parse_version(version).is_none() {
        bail!(msg!(
            "{} 不是有效的版本号",
            "{} is not a version number",
            "{} n'est pas un numéro de version",
            version
        ));
    }
    let name = format!("node-v{version}-{}", platform().1);
    let mut sums = Err(anyhow::anyhow!("SHASUMS256.txt"));
    for base in SOURCES {
        sums = net::get_text(&format!("{base}/v{version}/SHASUMS256.txt"));
        if sums.is_ok() {
            break;
        }
    }
    let sha = checksum(&sums?, &name).with_context(|| {
        msg!(
            "Node {} 没有适用于这台电脑的版本",
            "There is no Node {} for this computer",
            "Il n'existe pas de Node {} pour cet ordinateur",
            version
        )
    })?;
    let file = paths.downloads().join(&name);
    let urls = SOURCES.map(|b| format!("{b}/v{version}/{name}"));
    net::download(&urls, &file, Some(&sha), cancel, &|t| on(Step::Downloading(t)))?;
    if cancel.load(Ordering::Relaxed) {
        let _ = std::fs::remove_file(&file);
        return Err(net::cancelled());
    }
    on(Step::Extracting);
    let r = unpack_to(&file, &home(paths, version));
    let _ = std::fs::remove_file(&file);
    r?;
    on(Step::Configuring);
    change(paths, |c| {
        if c.global.is_empty() {
            c.global = version.into();
        }
    })?;
    refresh_commands(paths)
}

fn checksum(sums: &str, file: &str) -> Option<String> {
    sums.lines()
        .filter_map(|l| l.split_once(char::is_whitespace))
        .find(|(_, f)| f.trim() == file)
        .map(|(sum, _)| sum.into())
}

pub fn uninstall(paths: &Paths, version: &str) -> Result<()> {
    let dir = home(paths, version);
    if dir.is_dir() {
        // Moved away first: a version still in use then stays whole instead of losing half its files.
        let gone = dir.with_extension("old");
        let _ = std::fs::remove_dir_all(&gone);
        std::fs::rename(&dir, &gone)
            .and_then(|_| std::fs::remove_dir_all(&gone))
            .with_context(|| {
                msg!(
                    "无法删除 {}，请关闭正在使用它的程序后重试",
                    "Cannot delete {}; close the programs using it and try again",
                    "Impossible de supprimer {} ; fermez les programmes qui l'utilisent",
                    dir.display()
                )
            })?;
    }
    change(paths, |c| {
        if c.global == version {
            c.global.clear();
        }
    })?;
    refresh_commands(paths)
}

/// Writes down the Nodes MServer did not install, for the launcher. They can only be chosen after
/// that. `scanned` says that `found` is new; else it only adds what was missing.
pub fn remember(paths: &Paths, found: &[Found], scanned: bool) -> Result<()> {
    let mut now: Vec<Other> = local::nodes(found)
        .into_iter()
        .map(|f| {
            let mut o = Other {
                dir: f.node_folder(),
                version: plain_version(&f.version).into(),
                stamp: String::new(),
            };
            if scanned {
                o.stamp = choose::stamp(&o.program());
            }
            o
        })
        .collect();
    if now.is_empty() && !choose::conf_file(paths.root()).exists() {
        return Ok(());
    }
    change(paths, |c| {
        // One that is chosen stays known when it is gone, and the launcher says what is wrong.
        let chosen: Vec<PathBuf> = c.chosen_folders().map(PathBuf::from).collect();
        for old in std::mem::take(&mut c.others) {
            let same = now.iter().position(|o| choose::same_dir(&o.dir, &old.dir));
            match same {
                Some(i) if !scanned => now[i] = old,
                None if !scanned || chosen.iter().any(|d| choose::same_dir(d, &old.dir)) => now.push(old),
                _ => {}
            }
        }
        c.others = now;
    })
}

/// A Node MServer did not install is gone. Projects keep their choice, and the launcher says what
/// is wrong there.
pub fn forget(paths: &Paths, dir: &Path) -> Result<()> {
    let c = config(paths)?;
    if choose::is_folder(&c.global) && choose::same_dir(Path::new(&c.global), dir) {
        set_global(paths, "")?;
    }
    Ok(())
}

/// Homebrew counts its own changes too, as in 22.1.0_1.
pub fn plain_version(version: &str) -> &str {
    version.split('_').next().unwrap_or(version)
}

/// Takes a version of MServer's, or the folder of another Node.
pub fn set_global(paths: &Paths, choice: &str) -> Result<()> {
    change(paths, |c| c.global = choice.into())?;
    refresh_commands(paths)
}

pub fn projects(paths: &Paths) -> Result<Vec<Project>> {
    Ok(config(paths)?
        .projects
        .into_iter()
        .map(|(dir, choice)| Project { dir, choice })
        .collect())
}

/// Takes the same choices as `set_global`.
pub fn set_project(paths: &Paths, dir: &Path, choice: &str) -> Result<()> {
    // Forward slashes from a file dialog become the system's own.
    let dir: PathBuf = dir.components().collect();
    change(paths, |c| {
        match c.projects.iter_mut().find(|p| choose::same_dir(&p.0, &dir)) {
            Some(p) => p.1 = choice.into(),
            None => c.projects.push((dir.clone(), choice.into())),
        }
    })?;
    refresh_commands(paths)
}

pub fn remove_project(paths: &Paths, dir: &Path) -> Result<()> {
    change(paths, |c| c.projects.retain(|p| !choose::same_dir(&p.0, dir)))?;
    refresh_commands(paths)
}

/// Tells the launchers that the interface language changed.
pub fn save_language(paths: &Paths) -> Result<()> {
    if choose::conf_file(paths.root()).exists() {
        change(paths, |_| ())?;
    }
    Ok(())
}

/// The best start for a folder that is being added: what its own files ask for, else the global
/// version, else the newest.
pub fn suggest(paths: &Paths, dir: &Path) -> Option<String> {
    let c = config(paths).unwrap_or_default();
    let find = |spec: &str| choose::find(paths.root(), &c, spec).map(|n| n.choice);
    let own = choose::from_file(dir).and_then(|(spec, _)| find(&spec));
    own.or_else(|| find(&c.global)).or_else(|| find("node"))
}

/// The Node for a program that is not in a project: the global one if it is new enough, else the
/// newest there is. MServer's own come first, as they do not change by themselves, and the
/// launchers of version managers last, as what they start depends on more than MServer knows.
pub fn at_least(paths: &Paths, major: u32) -> Option<PathBuf> {
    let c = config(paths).unwrap_or_default();
    let fits = |v: &str| choose::parse_version(v).is_some_and(|p| p[0] >= major);
    let root = paths.root();
    let global = (!c.global.is_empty())
        .then(|| choose::find(root, &c, &c.global))
        .flatten();
    let own = || {
        installed(paths)
            .into_iter()
            .find(|v| fits(v))
            .and_then(|v| choose::find(root, &c, &v))
    };
    let mut others: Vec<&Other> = c
        .others
        .iter()
        .filter(|o| fits(&o.version) && o.program().is_file())
        .collect();
    let real = |o: &Other| {
        let program = o.program().canonicalize().unwrap_or_default();
        program
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case(choose::exe_name("node")))
    };
    others.sort_by_key(|o| std::cmp::Reverse((real(o), choose::parse_version(&o.version))));
    global
        .filter(|n| fits(&n.version))
        .or_else(own)
        .map(|n| n.commands.join(choose::exe_name("node")))
        .or_else(|| others.first().map(|o| o.program()))
}

/// Whether MServer decides about any Node, so that its launchers are needed.
pub fn in_use(paths: &Paths) -> bool {
    !installed(paths).is_empty() || config(paths).is_ok_and(|c| c.chosen_folders().next().is_some())
}

/// Puts launchers for node, npm and global packages, and for Python, uv, Java and micromamba, into
/// `bin`, or takes them away once there is nothing left to choose from.
pub fn refresh_commands(paths: &Paths) -> Result<()> {
    static TURN: Mutex<()> = Mutex::new(());
    let _guard = TURN.lock().unwrap_or_else(|e| e.into_inner());
    let bin = paths.bin();
    // One of these is there whenever any launcher is.
    let first = ["node", "python", "uv", "java", "micromamba"].map(|n| (n, bin.join(choose::exe_name(n))));
    let old = first.iter().find_map(|f| std::fs::read(&f.1).ok()).unwrap_or_default();
    let want = choose::all_commands(paths.root());
    let Some((_, launcher)) = first.iter().find(|f| want.contains(f.0)) else {
        if !old.is_empty() {
            clear(&bin, old.len() as u64);
        }
        return Ok(());
    };
    if LAUNCHER.is_empty() {
        bail!("this build has no launcher");
    }
    std::fs::create_dir_all(&bin)?;
    if !old.is_empty() && old != LAUNCHER {
        clear(&bin, old.len() as u64);
    }
    if old != LAUNCHER || !launcher.exists() {
        write_atomic(launcher, LAUNCHER)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(launcher, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    choose::link_commands(paths.root(), launcher).with_context(|| bin.display().to_string())
}

/// Removes every launcher, all of which are copies of one file.
fn clear(bin: &Path, size: u64) {
    let _ = std::fs::remove_file(bin.join(".old"));
    for e in std::fs::read_dir(bin).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let kind = name.ends_with(std::env::consts::EXE_SUFFIX) && !["php", "composer"].contains(&name.as_str());
        if kind && e.metadata().is_ok_and(|m| m.is_file() && m.len() == size) && std::fs::remove_file(e.path()).is_err()
        {
            // Windows does not delete a program that runs, but lets it be renamed.
            let _ = std::fs::rename(e.path(), bin.join(".old"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::choose::*;
    use super::*;

    fn list(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn specifications() {
        let have = list(&["25.1.0", "22.24.0", "22.3.1", "18.20.8", "8.17.0"]);
        for (spec, want) in [
            ("22", Some("22.24.0")),
            ("v22.3", Some("22.3.1")),
            ("22.x", Some("22.24.0")),
            ("18.20.8", Some("18.20.8")),
            ("18.20.9", None),
            ("2", None),
            ("lts/*", Some("22.24.0")),
            ("lts/Hydrogen", Some("18.20.8")),
            ("lts/iron", None),
            ("node", Some("25.1.0")),
            (">=18", None),
            ("", None),
            ("*", None),
        ] {
            assert_eq!(matching(spec, &have).as_deref(), want, "{spec}");
        }
    }

    #[test]
    fn a_node_that_is_new_enough() {
        let root = std::env::temp_dir().join(format!("mserver-at-least-{}", std::process::id()));
        let paths = Paths::new(root.join("data"));
        let program = |dir: &Path| dir.join(exe_name("node"));
        let make = |dir: &Path| {
            std::fs::create_dir_all(dir).unwrap();
            std::fs::write(program(dir), "").unwrap();
        };
        let own = |v: &str| command_dir(&home(&paths, v));
        let conf = |c: &Config| {
            std::fs::create_dir_all(paths.root()).unwrap();
            std::fs::write(conf_file(paths.root()), c.text()).unwrap();
        };
        let other = |name: &str, version: &str| Other {
            dir: root.join(name),
            version: version.into(),
            stamp: String::new(),
        };
        assert_eq!(at_least(&paths, 22), None);

        // Others: only those that are new enough and still there; the newest of them.
        for name in ["old", "good", "better"] {
            make(&root.join(name));
        }
        let mut c = Config {
            others: vec![
                other("old", "20.9.0"),
                other("good", "22.1.0"),
                other("better", "24.0.1"),
                other("gone", "26.0.0"),
            ],
            ..Default::default()
        };
        conf(&c);
        assert_eq!(at_least(&paths, 22), Some(program(&root.join("better"))));

        #[cfg(unix)]
        {
            let manager = root.join("manager");
            std::fs::create_dir_all(&manager).unwrap();
            std::fs::write(manager.join("vp"), "").unwrap();
            std::os::unix::fs::symlink("vp", manager.join("node")).unwrap();
            c.others.push(other("manager", "26.0.0"));
            conf(&c);
            assert_eq!(at_least(&paths, 22), Some(program(&root.join("better"))));
            assert_eq!(at_least(&paths, 25), Some(program(&manager)), "better than none");
        }

        // MServer's own come before those.
        make(&own("18.20.8"));
        assert_eq!(at_least(&paths, 22), Some(program(&root.join("better"))));
        make(&own("22.3.1"));
        make(&own("23.0.0"));
        assert_eq!(at_least(&paths, 22), Some(program(&own("23.0.0"))));

        // The global one before all, unless it is too old.
        c.global = "22.3.1".into();
        conf(&c);
        assert_eq!(at_least(&paths, 22), Some(program(&own("22.3.1"))));
        c.global = root.join("good").display().to_string();
        conf(&c);
        assert_eq!(at_least(&paths, 22), Some(program(&root.join("good"))));
        c.global = "18.20.8".into();
        conf(&c);
        assert_eq!(at_least(&paths, 22), Some(program(&own("23.0.0"))));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// An absolute path on either system.
    fn top(rest: &str) -> PathBuf {
        Path::new(if cfg!(windows) { "C:/" } else { "/" }).join(rest)
    }

    #[test]
    fn nodes_from_elsewhere() {
        let root = std::env::temp_dir().join(format!("mserver-others-{}", std::process::id()));
        let paths = Paths::new(root.join("data"));
        let exe = |n: &str| format!("{n}{}", std::env::consts::EXE_SUFFIX);
        let other = |name: &str, version: &str| {
            let dir = root.join(name);
            std::fs::create_dir_all(&dir).unwrap();
            for n in ["node", "npm", "docker"] {
                std::fs::write(dir.join(exe(n)), "").unwrap();
            }
            Found {
                id: format!("{}{}", local::PREFIX, dir.join(exe("node")).display()),
                kind: "node".into(),
                name: "Node.js".into(),
                version: version.into(),
                exe: dir.join(exe("node")),
                origin: local::Origin::Plain,
                server: false,
                latest: String::new(),
                launch: None,
                started: false,
                about: String::new(),
                dependency: false,
                category: Default::default(),
            }
        };
        let list = [other("a b", "22.1.0_1"), other("c", "20.5.0")];
        let (a, c) = (list[0].node_folder(), list[1].node_folder());
        let choice = |d: &Path| d.display().to_string();
        let found = |spec: &str| choose::find(paths.root(), &config(&paths).unwrap(), spec).map(|n| n.choice);

        remember(&paths, &[], true).unwrap();
        assert!(!conf_file(paths.root()).exists());
        remember(&paths, &list, true).unwrap();
        assert!(!in_use(&paths));
        assert_eq!(found("22"), Some(choice(&a)));
        assert_eq!(found("lts/*"), Some(choice(&a)));
        assert_eq!(found("18"), None);
        assert_eq!(found(&choice(&c)), Some(choice(&c)));
        // Not one that was scanned.
        std::fs::create_dir_all(root.join("evil")).unwrap();
        std::fs::write(root.join("evil").join(exe("node")), "").unwrap();
        assert_eq!(found(&choice(&root.join("evil"))), None);

        // MServer's own come first.
        let own = home(&paths, "22.0.0");
        std::fs::create_dir_all(command_dir(&own)).unwrap();
        std::fs::write(command_dir(&own).join(exe("node")), "").unwrap();
        assert_eq!(found("22").as_deref(), Some("22.0.0"));
        std::fs::remove_dir_all(&own).unwrap();

        // Replaced by something that does not say its version.
        std::fs::write(a.join(exe("node")), "new").unwrap();
        assert_eq!(found("22"), None);
        assert_eq!(found(&choice(&a)), Some(choice(&a)));
        remember(&paths, &list, false).unwrap();
        assert_eq!(found("22"), None, "an old scan does not make it certain");

        change(&paths, |x| x.global = choice(&a)).unwrap();
        change(&paths, |x| x.projects.push((root.join("project"), choice(&c)))).unwrap();
        assert!(in_use(&paths));
        let launcher = paths.bin().join(exe("node"));
        std::fs::create_dir_all(paths.bin()).unwrap();
        std::fs::write(&launcher, "launcher").unwrap();
        link_commands(paths.root(), &launcher).unwrap();
        assert!(paths.bin().join(exe("npm")).exists());
        assert!(
            !paths.bin().join(exe("docker")).exists(),
            "not everything in that folder"
        );

        // A chosen one is still known when it is gone, and others are not.
        remember(&paths, &[], true).unwrap();
        assert_eq!(config(&paths).unwrap().others.len(), 2);
        change(&paths, |x| x.projects.clear()).unwrap();
        remember(&paths, &[], true).unwrap();
        assert_eq!(config(&paths).unwrap().others.len(), 1);
        std::fs::remove_dir_all(&a).unwrap();
        assert_eq!(found(&choice(&a)), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn configuration_survives_saving() {
        let c = Config {
            lang: "zh".into(),
            global: "22.24.0".into(),
            projects: vec![
                ("C:/www/我的 项目=1".into(), "18.20.8".into()),
                (top("www/other one"), top("Program Files/nodejs").display().to_string()),
            ],
            others: vec![Other {
                dir: top("Program Files/nodejs"),
                version: "20.1.0".into(),
                stamp: "1-2".into(),
            }],
        };
        assert_eq!(Config::parse(&c.text()), c);
        assert_eq!(Config::parse("rubbish\nglobal"), Config::default());
    }

    #[test]
    fn the_nearest_folder_decides() {
        let top = std::env::temp_dir().join(format!("mserver-node-{}", std::process::id()));
        let (app, deep, other) = (top.join("app"), top.join("app/src/x"), top.join("other"));
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        std::fs::write(app.join(".nvmrc"), "# comment\n v18 \n").unwrap();
        let mut c = Config {
            global: "22.24.0".into(),
            ..Default::default()
        };
        let version = |c: &Config, d: &Path| wanted(c, d).unwrap().0;
        assert_eq!(version(&c, &deep), "v18");
        assert_eq!(version(&c, &other), "22.24.0");
        c.projects.push((app.clone(), "20.1.0".into()));
        assert_eq!(version(&c, &deep), "20.1.0");
        std::fs::write(deep.join(".node-version"), "16\n").unwrap();
        assert_eq!(version(&c, &deep), "16");
        std::fs::remove_dir_all(&top).unwrap();
        c.global.clear();
        assert_eq!(wanted(&c, &other), None);
    }

    #[test]
    fn folders_are_recognised() {
        let top = std::env::temp_dir().join(format!("mserver-dirs-{}", std::process::id()));
        let app = top.join("app");
        std::fs::create_dir_all(&app).unwrap();
        assert!(same_dir(&app, &top.join("app").join("")));
        assert!(!same_dir(&app, &top));
        // Gone, such as a deleted project.
        assert!(same_dir(&top.join("gone/x"), &top.join("gone").join("x")));
        let capitals = top.join("APP");
        assert_eq!(same_dir(&app, &capitals), cfg!(windows) || capitals.exists());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&app, top.join("link")).unwrap();
            assert!(same_dir(&app, &top.join("link")));
            assert!(!same_dir(&top.join("gone"), &top.join("GONE")));
        }
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn launchers_of_removed_commands_go() {
        let top = std::env::temp_dir().join(format!("mserver-links-{}", std::process::id()));
        let exe = |n: &str| format!("{n}{}", std::env::consts::EXE_SUFFIX);
        let commands = command_dir(&versions_dir(&top).join("22.1.0"));
        std::fs::create_dir_all(&commands).unwrap();
        std::fs::create_dir_all(top.join("bin")).unwrap();
        std::fs::write(commands.join(exe("node")), "").unwrap();
        std::fs::write(commands.join(exe("semver")), "").unwrap();
        let launcher = top.join("bin").join(exe("node"));
        std::fs::write(&launcher, "launcher").unwrap();
        link_commands(&top, &launcher).unwrap();
        assert!(top.join("bin").join(exe("semver")).exists());
        std::fs::remove_file(commands.join(exe("semver"))).unwrap();
        link_commands(&top, &launcher).unwrap();
        assert!(!top.join("bin").join(exe("semver")).exists() && launcher.exists());
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn release_index() {
        let text = r#"[{"version":"v27.0.0-alpha.0","date":"2026-12-23","files":["win-x64-zip"],"lts":false},
            {"version":"v24.24.0","date":"2026-12-07","files":["win-x64-zip"],"lts":"Krypton"},
            {"version":"v4.0.0","date":"2015-09-08","files":["src"],"lts":false}]"#;
        let r = parse_index(text, "win-x64-zip").unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].version.as_str(), r[0].lts.as_str()), ("24.24.0", "Krypton"));
        assert_eq!(checksum("abc  a.zip\ndef  b.zip\n", "b.zip").as_deref(), Some("def"));
        assert_eq!(checksum("abc  a.zip\n", "c.zip"), None);
    }
}
