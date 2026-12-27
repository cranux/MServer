//! Which Node version a folder uses, and the commands offered on PATH.
//!
//! MServer and the small launcher it puts on PATH share this file, so it only uses the standard
//! library.

use crate::conda::choose as conda;
use std::collections::BTreeSet;
use std::io;
use std::path::{Path, PathBuf};

/// Kept in `node.conf` as plain lines, which the launcher reads without a JSON parser.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub lang: String,
    /// A version of MServer's, or the folder of one of the others. Empty: whatever `node` comes
    /// next on PATH.
    pub global: String,
    /// Each folder with its choice, which is like the global one.
    pub projects: Vec<(PathBuf, String)>,
    pub others: Vec<Other>,
}

/// A Node on this computer that MServer did not install.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Other {
    /// Where its commands are. Unlike the version, this stays when it is upgraded.
    pub dir: PathBuf,
    pub version: String,
    /// Of the program that had this version; empty if that is not certain.
    pub stamp: String,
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
                Some(("project-at", v)) => {
                    if let Some((node, dir)) = v.split_once('\t') {
                        c.projects.push((dir.trim().into(), node.into()));
                    }
                }
                Some(("other", v)) => {
                    let mut parts = v.splitn(3, ' ');
                    if let (Some(version), Some(stamp), Some(dir)) = (parts.next(), parts.next(), parts.next()) {
                        c.others.push(Other {
                            dir: dir.trim().into(),
                            version: version.into(),
                            stamp: stamp.into(),
                        });
                    }
                }
                _ => {}
            }
        }
        c
    }

    pub fn text(&self) -> String {
        let mut t = format!("lang={}\nglobal={}\n", self.lang, self.global);
        for (dir, choice) in &self.projects {
            t += &if is_folder(choice) {
                format!("project-at={choice}\t{}\n", dir.display())
            } else {
                format!("project={choice} {}\n", dir.display())
            };
        }
        for o in &self.others {
            t += &format!("other={} {} {}\n", o.version, o.stamp, o.dir.display());
        }
        t
    }

    /// The folders of other Nodes that something was told to use.
    pub fn chosen_folders(&self) -> impl Iterator<Item = &Path> {
        std::iter::once(&self.global)
            .chain(self.projects.iter().map(|p| &p.1))
            .filter(|c| is_folder(c))
            .map(Path::new)
    }
}

/// Whether a choice is another Node's folder and not a version.
pub fn is_folder(choice: &str) -> bool {
    Path::new(choice).is_absolute()
}

impl Other {
    pub fn program(&self) -> PathBuf {
        self.dir.join(exe_name("node"))
    }

    /// The version it has now. Others upgrade it without MServer knowing.
    fn version_now(&self) -> Option<String> {
        let program = self.program();
        if !self.stamp.is_empty() && stamp(&program) == self.stamp {
            return Some(self.version.clone());
        }
        let mut c = std::process::Command::new(&program);
        #[cfg(windows)]
        {
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            std::os::windows::process::CommandExt::creation_flags(&mut c, CREATE_NO_WINDOW);
        }
        let out = c.arg("--version").stdin(std::process::Stdio::null()).output().ok()?;
        let version = String::from_utf8_lossy(&out.stdout)
            .trim()
            .trim_start_matches('v')
            .to_string();
        parse_version(&version).map(|_| version)
    }
}

/// Changes when a program is replaced by another version. Empty if there is none.
pub fn stamp(program: &Path) -> String {
    let of = |m: std::fs::Metadata| {
        let time = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some(format!("{}-{}", time.as_secs(), m.len()))
    };
    std::fs::metadata(program).ok().and_then(of).unwrap_or_default()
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

pub fn exe_name(name: &str) -> String {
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

/// A Node that is there to be used.
#[derive(Debug, PartialEq)]
pub struct Node {
    /// What to write down to choose it.
    pub choice: String,
    pub version: String,
    /// Where its commands are.
    pub commands: PathBuf,
    /// Whether MServer installed it.
    pub own: bool,
}

/// The Node for a choice, or for a specification as in `matching`. MServer's own come first.
pub fn find(root: &Path, c: &Config, spec: &str) -> Option<Node> {
    let other = |o: &Other, version: String| Node {
        choice: o.dir.display().to_string(),
        version,
        commands: o.dir.clone(),
        own: false,
    };
    if is_folder(spec) {
        // Only one MServer knows: a `.nvmrc` somebody wrote must not name a program to run.
        let o = c.others.iter().find(|o| same_dir(&o.dir, Path::new(spec)))?;
        return o.program().is_file().then(|| other(o, o.version.clone()));
    }
    if let Some(version) = matching(spec, &installed(root)) {
        return Some(Node {
            choice: version.clone(),
            commands: command_dir(&versions_dir(root).join(&version)),
            version,
            own: true,
        });
    }
    let mut others: Vec<(String, &Other)> = c.others.iter().filter_map(|o| Some((o.version_now()?, o))).collect();
    others.sort_by_key(|o| std::cmp::Reverse(parse_version(&o.0)));
    let versions: Vec<String> = others.iter().map(|o| o.0.clone()).collect();
    let version = matching(spec, &versions)?;
    let o = others.iter().find(|o| o.0 == version)?.1;
    Some(other(o, version))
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

/// The commands in a version's folder: node, npm, npx and globally installed packages.
fn commands(dir: &Path) -> BTreeSet<String> {
    std::fs::read_dir(dir)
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

/// All commands that need a launcher: those of every Node version, of Python, uv and conda, and of
/// Java.
pub fn all_commands(root: &Path) -> BTreeSet<String> {
    let mut want = BTreeSet::new();
    for v in installed(root) {
        want.extend(commands(&command_dir(&versions_dir(root).join(v))));
    }
    // The packages of other Nodes are on PATH already, and their folder may hold anything.
    let config = Config::parse(&std::fs::read_to_string(conf_file(root)).unwrap_or_default());
    for dir in config.chosen_folders() {
        let theirs = commands(dir).into_iter();
        want.extend(theirs.filter(|n| ["node", "npm", "npx", "corepack"].contains(&n.as_str())));
        // Even if that folder is gone: the launcher says so.
        want.insert("node".into());
    }
    let python = crate::python::choose::commands(root).into_iter();
    let java = crate::java::choose::commands(root).into_iter();
    let conda = conda::own_program(root).map(|_| conda::MICROMAMBA);
    want.extend(python.chain(java).chain(conda).map(String::from));
    want
}

/// Makes the launchers in `bin` match the commands there are; `launcher` is copied to new ones.
/// Files that are not launchers are left alone.
pub fn link_commands(root: &Path, launcher: &Path) -> io::Result<()> {
    let bin = root.join("bin");
    let want = all_commands(root);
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
