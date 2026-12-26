//! Which Node version a folder uses, and the commands offered on PATH.
//!
//! MServer and the small launcher it puts on PATH share this file, so it only uses the standard
//! library.

use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

/// Kept in `node.conf` as plain lines, which the launcher reads without a JSON parser.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub lang: String,
    /// Empty: whatever `node` comes next on PATH.
    pub global: String,
    pub projects: Vec<(PathBuf, String)>,
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("lang", v)) => c.lang = v.trim().into(),
                Some(("global", v)) => c.global = v.trim().into(),
                Some(("project", v)) => {
                    if let Some((version, dir)) = v.split_once(' ') {
                        c.projects.push((dir.trim().into(), version.into()));
                    }
                }
                _ => {}
            }
        }
        c
    }

    pub fn text(&self) -> String {
        let mut t = format!("lang={}\nglobal={}\n", self.lang, self.global);
        for (dir, version) in &self.projects {
            t += &format!("project={version} {}\n", dir.display());
        }
        t
    }
}

pub fn conf_file(root: &Path) -> PathBuf {
    root.join("node.conf")
}

pub fn versions_dir(root: &Path) -> PathBuf {
    root.join("apps").join("node")
}

/// Where a version keeps its commands.
pub fn command_dir(home: &Path) -> PathBuf {
    if cfg!(windows) {
        home.to_path_buf()
    } else {
        home.join("bin")
    }
}

fn exe_name(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

pub fn parse_version(s: &str) -> Option<[u32; 3]> {
    let mut it = s.split('.').map(|n| n.parse().ok());
    let v = [it.next()??, it.next()??, it.next()??];
    it.next().is_none().then_some(v)
}

/// Newest first.
pub fn installed(root: &Path) -> Vec<String> {
    let mut v: Vec<([u32; 3], String)> = std::fs::read_dir(versions_dir(root))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| command_dir(&e.path()).join(exe_name("node")).is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| Some((parse_version(&n)?, n)))
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    v.into_iter().map(|x| x.1).collect()
}

const LTS: &[(&str, u32)] = &[
    ("argon", 4),
    ("boron", 6),
    ("carbon", 8),
    ("dubnium", 10),
    ("erbium", 12),
    ("fermium", 14),
    ("gallium", 16),
    ("hydrogen", 18),
    ("iron", 20),
    ("jod", 22),
    ("krypton", 24),
    ("lithium", 26),
];

/// The name of a version's long-term support line.
pub fn code_name(version: &str) -> Option<&'static str> {
    let major = parse_version(version)?[0];
    LTS.iter().find(|l| l.1 == major).map(|l| l.0)
}

/// Every second major version gets long-term support; from 27 on, all of them do.
fn long_term(major: u32) -> bool {
    major.is_multiple_of(2) || major >= 27
}

/// The newest installed version a specification such as `18`, `v20.1`, `22.x` or `lts/jod` allows.
pub fn matching(spec: &str, installed: &[String]) -> Option<String> {
    let spec = spec.trim().to_ascii_lowercase();
    let spec = spec.strip_prefix('v').unwrap_or(&spec);
    let major = |v: &String| parse_version(v).map_or(0, |p| p[0]);
    if matches!(spec, "node" | "latest" | "stable" | "current") {
        return installed.first().cloned();
    }
    if matches!(spec, "lts/*" | "lts") {
        return installed.iter().find(|v| long_term(major(v))).cloned();
    }
    if let Some(name) = spec.strip_prefix("lts/") {
        let want = LTS.iter().find(|l| l.0 == name)?.1;
        return installed.iter().find(|v| major(v) == want).cloned();
    }
    let parts: Vec<&str> = spec.split('.').take_while(|p| !matches!(*p, "x" | "*")).collect();
    if parts.is_empty() || !parts.iter().all(|p| p.parse::<u32>().is_ok()) {
        return None;
    }
    installed
        .iter()
        .find(|v| {
            let have: Vec<&str> = v.split('.').collect();
            have.len() >= parts.len() && have.iter().zip(&parts).all(|(a, b)| a == b)
        })
        .cloned()
}

#[cfg(windows)]
pub fn same_dir(a: &Path, b: &Path) -> bool {
    let plain = |p: &Path| p.components().collect::<PathBuf>();
    plain(a).as_os_str().eq_ignore_ascii_case(plain(b).as_os_str())
}

/// Follows links. Whether capital letters matter depends on the disk, which is asked if it can be.
#[cfg(unix)]
pub fn same_dir(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    let id = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    // Paths are equal when their components are.
    a == b || id(a).is_some_and(|a| id(b) == Some(a))
}

/// What a folder asks for, and the folder or file that says so. The nearest one wins; in the same
/// folder, the choice made in MServer comes first.
pub fn wanted(c: &Config, dir: &Path) -> Option<(String, PathBuf)> {
    for d in dir.ancestors() {
        if let Some((_, v)) = c.projects.iter().find(|p| same_dir(&p.0, d)) {
            return Some((v.clone(), d.into()));
        }
        if let Some(x) = from_file(d) {
            return Some(x);
        }
    }
    (!c.global.is_empty()).then(|| (c.global.clone(), PathBuf::new()))
}

/// The version `.node-version` or `.nvmrc` in this very folder names.
pub fn from_file(dir: &Path) -> Option<(String, PathBuf)> {
    [".node-version", ".nvmrc"].iter().find_map(|name| {
        let file = dir.join(name);
        let text = std::fs::read_to_string(&file).ok()?;
        let line = text
            .lines()
            .map(|l| l.split('#').next().unwrap_or("").trim())
            .find(|l| !l.is_empty())?;
        Some((line.to_string(), file.clone()))
    })
}

/// The commands a version offers: node, npm, npx and globally installed packages.
fn commands(home: &Path) -> BTreeSet<String> {
    std::fs::read_dir(command_dir(home))
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| {
            if !cfg!(windows) {
                return Some(n);
            }
            let (stem, ext) = n.rsplit_once('.')?;
            ["cmd", "exe"]
                .contains(&ext.to_ascii_lowercase().as_str())
                .then(|| stem.to_string())
        })
        // MServer's own launchers live in the same folder.
        .filter(|n| !["php", "composer"].contains(&n.as_str()) && !n.starts_with('.'))
        .collect()
}

/// Makes the launchers in `bin` match the commands of all versions; `launcher` is copied to new
/// ones. Files that are not launchers are left alone.
pub fn link_commands(root: &Path, launcher: &Path) -> io::Result<()> {
    let bin = root.join("bin");
    let mut want = BTreeSet::new();
    for v in installed(root) {
        want.extend(commands(&versions_dir(root).join(v)));
    }
    for name in &want {
        let file = bin.join(exe_name(name));
        if !file.exists() && std::fs::hard_link(launcher, &file).is_err() {
            std::fs::copy(launcher, &file)?;
        }
    }
    let size = std::fs::metadata(launcher)?.len();
    for e in std::fs::read_dir(&bin)?.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let stem = name.strip_suffix(std::env::consts::EXE_SUFFIX);
        let ours = stem.is_some_and(|s| !want.contains(s)) && e.metadata().is_ok_and(|m| m.len() == size);
        // By name: they are links to one file, so nothing else tells them apart.
        let itself = launcher.file_name().is_some_and(|l| l.eq_ignore_ascii_case(&name));
        if ours && !itself {
            // One that is running cannot be deleted; the next time will do.
            let _ = std::fs::remove_file(e.path());
        }
    }
    Ok(())
}
