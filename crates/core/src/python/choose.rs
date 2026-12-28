//! Which Python a folder uses, told from the files uv keeps, or one of conda's environments.
//!
//! MServer and the small launcher it puts on PATH share this file, so it only uses the standard
//! library.

use crate::node::choose::{exe_name, same_dir};
use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Kept in `python.conf`: only where uv has everything. What is installed and what is chosen is
/// always looked up there, so MServer and uv never disagree. uv's files cannot name environments of
/// conda's, so these choices are kept here.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub lang: String,
    pub uv: PathBuf,
    /// The folder uv installs into.
    pub dir: PathBuf,
    /// uv's file with the version for everywhere.
    pub global: PathBuf,
    /// The folders on MServer's Python page.
    pub projects: Vec<PathBuf>,
    /// The environment of conda's that is used everywhere. Empty: what uv's file says.
    pub env: PathBuf,
    /// Folders that use one, each with it.
    pub envs: Vec<(PathBuf, PathBuf)>,
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("lang", v)) => c.lang = v.trim().into(),
                Some(("uv", v)) => c.uv = v.trim().into(),
                Some(("dir", v)) => c.dir = v.trim().into(),
                Some(("global", v)) => c.global = v.trim().into(),
                Some(("project", v)) => c.projects.push(v.trim().into()),
                Some(("env", v)) => c.env = v.trim().into(),
                Some(("env-for", v)) => {
                    if let Some((env, dir)) = v.split_once('\t') {
                        c.envs.push((dir.trim().into(), env.trim().into()));
                    }
                }
                _ => {}
            }
        }
        c
    }

    pub fn text(&self) -> String {
        let mut t = format!(
            "lang={}\nuv={}\ndir={}\nglobal={}\n",
            self.lang,
            self.uv.display(),
            self.dir.display(),
            self.global.display()
        );
        for dir in &self.projects {
            t += &format!("project={}\n", dir.display());
        }
        if !self.env.as_os_str().is_empty() {
            t += &format!("env={}\n", self.env.display());
        }
        for (dir, env) in &self.envs {
            t += &format!("env-for={}\t{}\n", env.display(), dir.display());
        }
        t
    }

    /// The environment that was chosen for this very folder.
    pub fn env_for(&self, dir: &Path) -> Option<&PathBuf> {
        self.envs.iter().find(|e| same_dir(&e.0, dir)).map(|e| &e.1)
    }
}

pub fn conf_file(root: &Path) -> PathBuf {
    root.join("python.conf")
}

/// A Python of uv's.
#[derive(Clone, Debug, PartialEq)]
pub struct Python {
    /// What uv calls it, and its folder: `cpython-3.14.2+freethreaded-windows-x86_64-none`.
    pub key: String,
    pub implementation: String,
    pub version: String,
    /// Empty for the usual one.
    pub variant: String,
    pub arch: String,
}

impl Python {
    pub fn parse(key: &str) -> Option<Self> {
        let mut parts = key.rsplitn(4, '-');
        let (_libc, arch, _system) = (parts.next()?, parts.next()?, parts.next()?);
        let (implementation, version) = parts.next()?.split_once('-')?;
        let (version, variant) = version.split_once('+').unwrap_or((version, ""));
        parse_version(version)?;
        Some(Self {
            key: key.into(),
            implementation: implementation.into(),
            version: version.into(),
            variant: variant.into(),
            arch: arch.into(),
        })
    }

    /// Whether its version alone says which one it is.
    pub fn usual(&self) -> bool {
        self.implementation == "cpython" && self.variant.is_empty() && self.native()
    }

    /// On a Mac with Apple silicon, MServer may be the translated one.
    pub fn native(&self) -> bool {
        self.arch == std::env::consts::ARCH || (cfg!(target_os = "macos") && self.arch == "aarch64")
    }

    pub fn preview(&self) -> bool {
        parse_version(&self.version).is_some_and(|v| v.1 .0 != FINAL)
    }

    /// What to write down to choose it.
    pub fn request(&self) -> &str {
        if self.usual() {
            &self.version
        } else {
            &self.key
        }
    }
}

pub const FINAL: u8 = 3;

/// Three numbers, then whether it is an alpha, beta or candidate, and which one: `3.16.0a3`.
pub fn parse_version(s: &str) -> Option<([u32; 3], (u8, u32))> {
    let mut parts = s.splitn(3, '.');
    let (major, minor, patch) = (parts.next()?, parts.next()?, parts.next()?);
    let end = patch.find(|c: char| !c.is_ascii_digit()).unwrap_or(patch.len());
    let (patch, rest) = patch.split_at(end);
    let stage = match rest {
        "" => (FINAL, 0),
        _ => ["a", "b", "rc"]
            .iter()
            .zip(0..)
            .find_map(|(name, rank)| Some((rank, rest.strip_prefix(name)?.parse().ok()?)))?,
    };
    Some(([major.parse().ok()?, minor.parse().ok()?, patch.parse().ok()?], stage))
}

/// Newest first, and of the same version the usual one.
pub fn sort(list: &mut [Python]) {
    list.sort_by_key(|p| (Reverse(parse_version(&p.version)), Reverse(p.usual()), p.key.clone()));
}

/// Its program, if it is there.
pub fn program(home: &Path) -> Option<PathBuf> {
    let places: &[&str] = if cfg!(windows) {
        &["python.exe", "bin\\python.exe"]
    } else {
        &["bin/python3", "bin/python"]
    };
    places.iter().map(|p| home.join(p)).find(|p| p.is_file())
}

/// What uv has installed into a folder, newest first.
pub fn installed(dir: &Path) -> Vec<Python> {
    let mut v: Vec<Python> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        // Without the links that uv makes for the newest of `3.14`.
        .filter_map(|n| Python::parse(&n))
        .filter(|p| program(&dir.join(&p.key)).is_some())
        .collect();
    sort(&mut v);
    v
}

/// The one that `3`, `3.14`, `3.14.2` or uv's own name for it means. uv understands much more.
pub fn matching<'a>(spec: &str, installed: &'a [Python]) -> Option<&'a Python> {
    let spec = spec.trim();
    if let Some(p) = installed.iter().find(|p| p.key == spec) {
        return Some(p);
    }
    let mut usual = installed.iter().filter(|p| p.usual());
    if parse_version(spec).is_some() {
        return usual.find(|p| p.version == spec);
    }
    let parts: Vec<&str> = spec.split('.').collect();
    if !parts.iter().all(|p| p.parse::<u32>().is_ok()) {
        return None;
    }
    usual.find(|p| !p.preview() && p.version.split('.').zip(&parts).all(|(a, b)| a == *b))
}

/// Whether uv would take this for a version. It also takes names and paths of programs, and a file
/// somebody wrote must not name one to run.
pub fn is_version(spec: &str) -> bool {
    let spec = spec.to_ascii_lowercase();
    if ["cpython", "pypy", "graalpy"].contains(&spec.as_str()) {
        return true;
    }
    let names = ["cpython", "pypy", "graalpy", "python", "cp", "pp", "gp"];
    let rest = names.iter().find_map(|n| spec.strip_prefix(n)).unwrap_or(&spec);
    let rest = rest.trim_start_matches(|c| "@-<>=~! ".contains(c));
    rest.starts_with(|c: char| c.is_ascii_digit())
        && rest
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || ".+<>=!~,*-_ ".contains(c))
}

/// In a project, uv, pyenv and others look for this file too.
pub const FILE: &str = ".python-version";

/// The version such a file names.
pub fn from_file(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut lines = text.lines().map(|l| l.split('#').next().unwrap_or("").trim());
    lines.find(|l| !l.is_empty()).map(String::from)
}

/// What a project says about itself. uv goes by it where nobody chose a version.
pub const PROJECT: &str = "pyproject.toml";

/// The versions a project runs with, its `requires-python`. Only as much TOML as that takes: uv
/// reads the file properly before anything comes of it.
pub fn requires(file: &Path) -> Option<String> {
    let text = std::fs::read_to_string(file).ok()?;
    let mut lines = text.lines().map(str::trim);
    lines.find(|l| l.split('#').next().is_some_and(|l| l.trim_end() == "[project]"))?;
    let value = lines
        .take_while(|l| !l.starts_with('['))
        .find_map(|l| l.strip_prefix("requires-python")?.trim_start().strip_prefix('='))?
        .trim_start();
    let quote = value.chars().next().filter(|c| "\"'".contains(*c))?;
    let value = value[1..].split(quote).next()?.trim();
    // Poetry's `^3.10`, for one, means nothing to uv.
    is_version(value).then(|| value.into())
}

/// Whether [`requires`] found it, so that uv has to say which version it means.
pub fn is_project(file: &Path) -> bool {
    file.file_name().is_some_and(|n| n == PROJECT)
}

/// Whether uv can be shown a project. It also reads these files, there and further up in case of a
/// workspace, and would run a program that one of them names.
fn harmless(dir: &Path) -> bool {
    let mut files = dir
        .ancestors()
        .flat_map(|d| [FILE, ".python-versions"].map(|f| d.join(f)));
    files.all(|f| {
        let text = std::fs::read_to_string(f).unwrap_or_default();
        let mut lines = text.lines().map(|l| l.split('#').next().unwrap_or("").trim());
        lines.all(|l| l.is_empty() || is_version(l))
    })
}

/// Has uv find the Python for a version that the file `from` asks for. uv understands more ways to
/// write one, and also knows Pythons that it did not install. `bin` has the launchers.
pub fn ask(mut uv: Command, c: &Config, root: &Path, bin: &Path, spec: &str, from: &Path) -> Option<PathBuf> {
    if !is_version(spec) {
        return None;
    }
    // It must not ask a launcher.
    let path = std::env::var_os("PATH")?;
    let others = std::env::join_paths(std::env::split_paths(&path).filter(|d| !same_dir(d, bin))).ok()?;
    uv.args(["python", "find", "--system", "--no-python-downloads"]);
    match from.parent().filter(|d| is_project(from) && harmless(d)) {
        // The global version comes first if it suits, and a workspace may have a say.
        Some(dir) => uv.arg("--project").arg(dir),
        None => uv.args(["--no-project", "--", spec]),
    };
    let out = uv
        .env("PATH", others)
        .env("UV_PYTHON_INSTALL_DIR", &c.dir)
        // In the current folder, a version could be the name of a file.
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let found = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    (out.status.success() && found.is_file()).then_some(found)
}

/// What is said about a folder.
#[derive(Clone, Debug, PartialEq)]
pub enum Wanted {
    /// An environment, or a Java, that was chosen in MServer. A file cannot do that: somebody else
    /// may have written it, and it must not name a program to run.
    Folder(PathBuf),
    /// A version, and the file that names it.
    Version(String, PathBuf),
}

/// The nearest one wins; in the same folder, the choice made in MServer comes first. A project that
/// only says what it needs comes after what was chosen in MServer for a folder above.
pub fn wanted(c: &Config, dir: &Path) -> Option<Wanted> {
    let version = |f: PathBuf| Some(Wanted::Version(from_file(&f)?, f));
    let near = |d: &Path| {
        let env = c.env_for(d).cloned().map(Wanted::Folder);
        Some((d.to_path_buf(), env.or_else(|| version(d.join(FILE)))?))
    };
    let project = |d: &Path| {
        let file = d.join(PROJECT);
        Some((d.to_path_buf(), Wanted::Version(requires(&file)?, file)))
    };
    let chosen = dir.ancestors().find_map(near);
    // Without uv, nobody knows which version suits.
    let project = c.uv.is_file().then(|| dir.ancestors().find_map(project)).flatten();
    let nearest = match (chosen, project) {
        // Whether a file above the project counts is up to uv.
        (Some((above, Wanted::Version(..))), Some((d, project))) if !above.starts_with(&d) => Some(project),
        (Some((_, chosen)), _) => Some(chosen),
        (None, project) => project.map(|p| p.1),
    };
    let everywhere = || (!c.env.as_os_str().is_empty()).then(|| Wanted::Folder(c.env.clone()));
    nearest.or_else(everywhere).or_else(|| version(c.global.clone()))
}

/// uv, if MServer installed it. Another one is on PATH already.
pub fn own_uv(root: &Path, c: &Config) -> Option<PathBuf> {
    (c.uv.starts_with(root) && c.uv.is_file()).then(|| c.uv.clone())
}

/// The commands to offer on PATH.
pub fn commands(root: &Path) -> Vec<&'static str> {
    let Ok(text) = std::fs::read_to_string(conf_file(root)) else {
        return vec![];
    };
    let c = Config::parse(&text);
    let mut v = vec![];
    let env = !(c.env.as_os_str().is_empty() && c.envs.is_empty());
    if env || !installed(&c.dir).is_empty() {
        v.extend(PYTHON);
    }
    if own_uv(root, &c).is_some() {
        v.extend(UV);
    }
    v
}

pub const PYTHON: [&str; 4] = ["python", "python3", "pip", "pip3"];
pub const UV: [&str; 2] = ["uv", "uvx"];

/// A command that uv has beside itself.
pub fn beside(uv: &Path, name: &str) -> PathBuf {
    uv.with_file_name(exe_name(name))
}
