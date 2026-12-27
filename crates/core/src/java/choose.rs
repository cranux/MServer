//! Which Java a folder uses, and the commands offered on PATH.
//!
//! MServer and the small launcher it puts on PATH share this file, so it only uses the standard
//! library.

use crate::conda::choose::version_of;
use crate::node::choose::{exe_name, same_dir};
use crate::python::choose::Wanted;
use std::cmp::Reverse;
use std::path::{Path, PathBuf};

/// Kept in `java.conf` as plain lines. A Java is told by its home, the folder `JAVA_HOME` names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Config {
    pub lang: String,
    /// Empty: whatever `java` comes next on PATH.
    pub global: PathBuf,
    /// The folders on MServer's Java page, each with its choice. Empty: like any other folder.
    pub projects: Vec<(PathBuf, PathBuf)>,
    /// Every Java MServer knows, for folders whose own file asks for a version.
    pub homes: Vec<PathBuf>,
}

impl Config {
    pub fn parse(text: &str) -> Self {
        let mut c = Self::default();
        for line in text.lines() {
            match line.split_once('=') {
                Some(("lang", v)) => c.lang = v.trim().into(),
                Some(("global", v)) => c.global = v.trim().into(),
                Some(("project", v)) => {
                    if let Some((home, dir)) = v.split_once('\t') {
                        c.projects.push((dir.trim().into(), home.trim().into()));
                    }
                }
                Some(("home", v)) => c.homes.push(v.trim().into()),
                _ => {}
            }
        }
        c
    }

    pub fn text(&self) -> String {
        let mut t = format!("lang={}\nglobal={}\n", self.lang, self.global.display());
        for (dir, home) in &self.projects {
            t += &format!("project={}\t{}\n", home.display(), dir.display());
        }
        for home in &self.homes {
            t += &format!("home={}\n", home.display());
        }
        t
    }
}

pub fn conf_file(root: &Path) -> PathBuf {
    root.join("java.conf")
}

pub fn command(home: &Path, name: &str) -> PathBuf {
    home.join("bin").join(exe_name(name))
}

pub fn is_home(dir: &Path) -> bool {
    command(dir, "java").is_file()
}

/// The Java in one of conda's environments.
pub fn in_env(env: &Path) -> Option<PathBuf> {
    // The last two are where it was in the packages of some years ago.
    let places = ["Library/lib/jvm", "lib/jvm", "Library", "."];
    let mut homes = places.iter().map(|p| env.join(p).components().collect::<PathBuf>());
    // Not the links that are in `Library/bin` for the first of them.
    let whole = ["release", "lib/modules", "jre/lib/rt.jar"];
    homes.find(|h| is_home(h) && whole.iter().any(|f| h.join(f).is_file()))
}

/// What its `release` file says, which nearly every Java since 7 has.
pub fn release(home: &Path, name: &str) -> Option<String> {
    let text = std::fs::read_to_string(home.join("release")).ok()?;
    let value = text.lines().find_map(|l| l.strip_prefix(name)?.strip_prefix('='))?;
    Some(value.trim().trim_matches('"').into())
}

pub fn version(home: &Path) -> Option<String> {
    // conda's Java 8 has no such file.
    let packaged = || home.ancestors().take(4).find_map(|d| version_of(d, "openjdk"));
    let v = plain(&release(home, "JAVA_VERSION").or_else(packaged)?);
    (!v.is_empty()).then_some(v)
}

/// `1.8.0_392` is Java 8: `8.0.392`.
pub fn plain(version: &str) -> String {
    let v = version.trim().replace('_', ".");
    v.strip_prefix("1.").unwrap_or(&v).into()
}

pub fn numbers(version: &str) -> Vec<u32> {
    let mut v: Vec<u32> = version.split('.').map_while(|n| n.parse().ok()).collect();
    // With `21`, the newest of them is meant, and `21.0.0` is the same as `21`.
    while v.len() > 1 && v.last() == Some(&0) {
        v.pop();
    }
    v
}

/// The version in `21`, `1.8`, `temurin-21.0.5+11`, `21.0.5-tem`, `openjdk64-21.0.2` and the like.
fn asked(spec: &str) -> Vec<u32> {
    let digit = |c: char| c.is_ascii_digit();
    let mut parts = spec.split(['-', '@']);
    let whole = parts.find(|p| p.starts_with(digit));
    let part = whole.unwrap_or_else(|| spec.find(digit).map_or("", |i| &spec[i..]));
    let end = part.find(|c| !(digit(c) || c == '.' || c == '_')).unwrap_or(part.len());
    numbers(&plain(&part[..end]))
}

/// The newest Java with this version. Files often name the exact build of one vendor; then another
/// of the same major version will do.
pub fn matching(spec: &str, homes: &[PathBuf]) -> Option<PathBuf> {
    let want = asked(spec);
    let major = want.first()?;
    let mut have: Vec<(Vec<u32>, &PathBuf)> = homes.iter().filter_map(|h| Some((numbers(&version(h)?), h))).collect();
    have.sort_by_key(|h| Reverse(h.0.clone()));
    let exact = have.iter().find(|h| h.0.starts_with(&want));
    let found = exact.or_else(|| have.iter().find(|h| h.0.first() == Some(major)));
    found.map(|h| h.1.clone())
}

/// The version a folder's own file names: `.java-version` of jenv and others, or SDKMAN's.
pub fn from_file(dir: &Path) -> Option<(String, PathBuf)> {
    [".java-version", ".sdkmanrc"].iter().find_map(|name| {
        let file = dir.join(name);
        let text = std::fs::read_to_string(&file).ok()?;
        let mut lines = text.lines().map(|l| l.split('#').next().unwrap_or("").trim());
        let line = if *name == ".sdkmanrc" {
            lines.find_map(|l| l.strip_prefix("java")?.trim_start().strip_prefix('='))?
        } else {
            lines.find(|l| !l.is_empty())?
        };
        Some((line.trim().to_string(), file.clone()))
    })
}

/// What is said about a folder. The nearest one wins; in the same folder, the choice made in
/// MServer comes first.
pub fn wanted(c: &Config, dir: &Path) -> Option<Wanted> {
    for d in dir.ancestors() {
        let mut chosen = c.projects.iter().filter(|p| !p.1.as_os_str().is_empty());
        if let Some((_, home)) = chosen.find(|p| same_dir(&p.0, d)) {
            return Some(Wanted::Folder(home.clone()));
        }
        if let Some((spec, file)) = from_file(d) {
            return Some(Wanted::Version(spec, file));
        }
    }
    (!c.global.as_os_str().is_empty()).then(|| Wanted::Folder(c.global.clone()))
}

/// What a JDK has in its `bin`, now or in the days of Java 8. Without `klist` and its like, which
/// the system has too.
const COMMANDS: &[&str] = &[
    "java",
    "javac",
    "javaw",
    "javadoc",
    "javah",
    "javap",
    "jar",
    "jarsigner",
    "jcmd",
    "jconsole",
    "jdb",
    "jdeprscan",
    "jdeps",
    "jfr",
    "jhat",
    "jhsdb",
    "jimage",
    "jinfo",
    "jlink",
    "jmap",
    "jmod",
    "jpackage",
    "jps",
    "jrunscript",
    "jshell",
    "jstack",
    "jstat",
    "jstatd",
    "jwebserver",
    "keytool",
    "native2ascii",
    "rmic",
    "rmiregistry",
    "schemagen",
    "serialver",
    "wsgen",
    "wsimport",
    "xjc",
];

/// The commands to offer on PATH: those of every Java there is, once something was done about Java
/// in MServer.
pub fn commands(root: &Path) -> Vec<&'static str> {
    let Ok(text) = std::fs::read_to_string(conf_file(root)) else {
        return vec![];
    };
    let c = Config::parse(&text);
    let chosen = c.projects.iter().map(|p| &p.1).chain([&c.global]);
    let homes: Vec<&PathBuf> = chosen.chain(&c.homes).filter(|h| !h.as_os_str().is_empty()).collect();
    let there = |name: &&str| homes.iter().any(|h| command(h, name).is_file());
    // Even if they are all gone: the launcher says so.
    let first = homes.first().map(|_| COMMANDS[0]);
    first
        .into_iter()
        .chain(COMMANDS[1..].iter().copied().filter(there))
        .collect()
}
