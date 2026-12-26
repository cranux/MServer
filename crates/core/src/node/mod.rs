//! Several Node versions side by side: one for everything, and others for single projects.

pub mod choose;

use crate::install::{unpack_to, Step};
use crate::settings::write_atomic;
use crate::{i18n, net, Paths};
use anyhow::{bail, Context, Result};
use choose::Config;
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
    pub version: String,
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
    new.lang = match i18n::lang() {
        i18n::Lang::Zh => "zh",
        i18n::Lang::En => "en",
        i18n::Lang::Fr => "fr",
    }
    .into();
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

pub fn set_global(paths: &Paths, version: &str) -> Result<()> {
    change(paths, |c| c.global = version.into())?;
    refresh_commands(paths)
}

pub fn projects(paths: &Paths) -> Result<Vec<Project>> {
    Ok(config(paths)?
        .projects
        .into_iter()
        .map(|(dir, version)| Project { dir, version })
        .collect())
}

pub fn set_project(paths: &Paths, dir: &Path, version: &str) -> Result<()> {
    // Forward slashes from a file dialog become the system's own.
    let dir: PathBuf = dir.components().collect();
    change(paths, |c| {
        match c.projects.iter_mut().find(|p| choose::same_dir(&p.0, &dir)) {
            Some(p) => p.1 = version.into(),
            None => c.projects.push((dir.clone(), version.into())),
        }
    })
}

pub fn remove_project(paths: &Paths, dir: &Path) -> Result<()> {
    change(paths, |c| c.projects.retain(|p| !choose::same_dir(&p.0, dir)))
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
    let have = installed(paths);
    let own = choose::from_file(dir).and_then(|(spec, _)| choose::matching(&spec, &have));
    let global = config(paths).ok().map(|c| c.global).filter(|g| have.contains(g));
    own.or(global).or(have.first().cloned())
}

/// Puts launchers for node, npm and global packages into `bin`, or takes them away once no
/// version is left.
pub fn refresh_commands(paths: &Paths) -> Result<()> {
    let bin = paths.bin();
    let name = |n: &str| bin.join(format!("{n}{}", std::env::consts::EXE_SUFFIX));
    let node = name("node");
    let current = std::fs::read(&node).unwrap_or_default();
    if installed(paths).is_empty() {
        if !current.is_empty() {
            clear(&bin, current.len() as u64);
        }
        return Ok(());
    }
    if LAUNCHER.is_empty() {
        bail!("this build has no Node launcher");
    }
    if current != LAUNCHER {
        std::fs::create_dir_all(&bin)?;
        if !current.is_empty() {
            clear(&bin, current.len() as u64);
        }
        write_atomic(&node, LAUNCHER)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    choose::link_commands(paths.root(), &node).with_context(|| bin.display().to_string())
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
    fn configuration_survives_saving() {
        let c = Config {
            lang: "zh".into(),
            global: "22.24.0".into(),
            projects: vec![("C:/www/我的 项目=1".into(), "18.20.8".into())],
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
