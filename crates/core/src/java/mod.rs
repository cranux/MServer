//! Several Java versions side by side. conda installs them, each into an environment of its own;
//! those that are on this computer already can be used as well.

pub mod choose;

use crate::conda::{self, Conda, Env};
use crate::install::Step;
use crate::local::{Found, Origin};
use crate::settings::write_atomic;
use crate::{envvar, i18n, local, node, Paths};
use anyhow::{Context, Result};
use choose::Config;
use node::choose::same_dir;
use std::cmp::Reverse;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Mutex;

const PACKAGE: &str = "openjdk";

/// How the names of the environments begin that are made for a Java.
pub const ENV: &str = "java-";

/// A Java on this computer.
#[derive(Clone, Debug, PartialEq)]
pub struct Java {
    /// The folder `JAVA_HOME` names, and what is written down to choose it.
    pub home: PathBuf,
    pub version: String,
    /// "Temurin", "Zulu"; empty if it is not known.
    pub vendor: String,
    pub from: From,
}

#[derive(Clone, Debug, PartialEq)]
pub enum From {
    /// One of conda's environments.
    Env(Env),
    /// By its id in the last scan.
    Found(String, Origin),
}

impl Java {
    fn at(home: PathBuf, from: From) -> Option<Self> {
        Some(Self {
            version: choose::version(&home)?,
            vendor: vendor(&choose::release(&home, "IMPLEMENTOR").unwrap_or_default()),
            home,
            from,
        })
    }

    /// The environment that is there for this Java alone.
    pub fn own_env(&self) -> Option<&Env> {
        match &self.from {
            From::Env(e) if e.for_java() => Some(e),
            _ => None,
        }
    }
}

fn vendor(implementor: &str) -> String {
    let names = [
        ("Azul", "Zulu"),
        ("Adoptium", "Temurin"),
        ("AdoptOpenJDK", "AdoptOpenJDK"),
        ("Oracle", "Oracle"),
        ("Amazon", "Corretto"),
        ("Microsoft", "Microsoft"),
        ("BellSoft", "Liberica"),
        ("GraalVM", "GraalVM"),
        ("SAP", "SapMachine"),
        ("JetBrains", "JetBrains"),
        ("IBM", "Semeru"),
        ("Homebrew", "Homebrew"),
    ];
    let known = names.iter().find(|n| implementor.contains(n.0));
    known.map(|n| n.1.into()).unwrap_or_default()
}

/// Whether a version gets support for years: 8, 11, 17 and every fourth from there on.
pub fn long_term(version: &str) -> bool {
    match choose::numbers(version).first() {
        Some(8 | 11) => true,
        Some(n) => *n >= 17 && (n - 17) % 4 == 0,
        None => false,
    }
}

/// The home of a Java in the last scan.
pub fn home_of(f: &Found) -> Option<PathBuf> {
    if f.kind != "java" {
        return None;
    }
    if let Origin::Brew { formula, cask: false } = &f.origin {
        // This path stays the same when it is upgraded.
        let home = local::opt_dir(formula).join("libexec/openjdk.jdk/Contents/Home");
        return choose::is_home(&home).then_some(home);
    }
    let home = f.real_exe().parent()?.parent()?;
    // Java 8 has a second one inside.
    let whole = home
        .parent()
        .filter(|d| home.ends_with("jre") && choose::command(d, "javac").is_file());
    let home = whole.unwrap_or(home);
    choose::is_home(home).then(|| home.into())
}

/// Every Java there is, newest first.
pub fn all(envs: &[Env], found: &[Found]) -> Vec<Java> {
    let in_envs = envs
        .iter()
        .filter_map(|e| Java::at(e.java.clone()?, From::Env(e.clone())));
    let mut list: Vec<Java> = in_envs.collect();
    for f in found {
        let java = home_of(f).and_then(|home| Java::at(home, From::Found(f.id.clone(), f.origin.clone())));
        if let Some(j) = java.filter(|j| !list.iter().any(|x| same_dir(&x.home, &j.home))) {
            list.push(j);
        }
    }
    list.sort_by_key(|j| Reverse(choose::numbers(&j.version)));
    list
}

// ---- installing ------------------------------------------------------------------------------

/// Every version conda can install, newest first.
pub fn releases(paths: &Paths, conda: &Conda) -> Result<Vec<String>> {
    let mut v = conda::versions(paths, conda, PACKAGE, |_| true)?;
    v.sort_by_key(|v| Reverse(choose::numbers(v)));
    Ok(v)
}

/// `version` is one of [`releases`]. Returns its home.
pub fn install(paths: &Paths, conda: &Conda, version: &str, cancel: &AtomicBool, on: &dyn Fn(Step)) -> Result<PathBuf> {
    let package = format!("{PACKAGE}=={version}");
    let mut packages = vec![package.as_str()];
    if conda.classic {
        // What the user wants in every environment does not belong into this one.
        packages.push("--no-default-packages");
    }
    let env = conda::create(paths, conda, &format!("{ENV}{version}"), &packages, cancel, on)?;
    choose::in_env(&env).with_context(|| env.display().to_string())
}

/// What the user should know before one is uninstalled.
pub fn removal_text(paths: &Paths, java: &Java) -> String {
    let mut text = msg!(
        "用 conda 卸载 Java {}？",
        "Uninstall Java {} with conda?",
        "Désinstaller Java {} avec conda ?",
        java.version
    );
    let used = used_for(paths, &java.home);
    if !used.is_empty() {
        text += "\n\n";
        text += &msg!("它现在用于：", "It is used for:", "Il sert à :");
        text += &format!("\n{}", used.join("\n"));
    }
    text
}

/// What MServer was told to use a Java for.
pub fn used_for(paths: &Paths, home: &Path) -> Vec<String> {
    let c = config(paths).ok().flatten().unwrap_or_default();
    let is_it = |h: &Path| !h.as_os_str().is_empty() && same_dir(h, home);
    let everywhere = is_it(&c.global).then(|| msg!("全局版本", "the global version", "version globale"));
    let projects = c.projects.iter().filter(|p| is_it(&p.1));
    everywhere
        .into_iter()
        .chain(projects.map(|p| p.0.display().to_string()))
        .collect()
}

pub fn uninstall(paths: &Paths, conda: &Conda, java: &Java) -> Result<()> {
    let env = java.own_env().context("conda")?;
    conda::remove(paths, conda, &env.dir)?;
    forget(paths, &java.home)
}

/// A Java is gone. Projects keep their choice, and the launcher says what is wrong there.
pub fn forget(paths: &Paths, home: &Path) -> Result<()> {
    if config(paths)?.is_none() {
        return Ok(());
    }
    change(paths, |c| {
        c.homes.retain(|h| !same_dir(h, home));
        if same_dir(&c.global, home) {
            c.global = PathBuf::new();
        }
    })?;
    node::refresh_commands(paths)
}

// ---- choices ---------------------------------------------------------------------------------

/// `java.conf` is read, changed and written by several threads.
static CONF: Mutex<()> = Mutex::new(());

/// `None` as long as MServer has nothing to do with Java here.
pub fn config(paths: &Paths) -> Result<Option<Config>> {
    let file = choose::conf_file(paths.root());
    match std::fs::read_to_string(&file) {
        Ok(t) => Ok(Some(Config::parse(&t))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| file.display().to_string()),
    }
}

fn change(paths: &Paths, f: impl FnOnce(&mut Config)) -> Result<()> {
    let _guard = CONF.lock().unwrap_or_else(|e| e.into_inner());
    let old = config(paths)?;
    let mut new = old.clone().unwrap_or_default();
    f(&mut new);
    // The launcher speaks the language MServer does.
    new.lang = i18n::code().into();
    if old.as_ref() == Some(&new) {
        return Ok(());
    }
    write_atomic(&choose::conf_file(paths.root()), new.text().as_bytes())
}

/// Tells the launchers which Javas there are. From then on they answer to `java`, so this is for
/// when the user did something about Java in MServer.
pub fn take_over(paths: &Paths, all: &[Java]) -> Result<()> {
    change(paths, |c| c.homes = all.iter().map(|j| j.home.clone()).collect())?;
    node::refresh_commands(paths)
}

/// Others may have come or gone since the launchers were told.
pub fn refresh(paths: &Paths, all: &[Java]) -> Result<()> {
    if config(paths)?.is_some() {
        take_over(paths, all)?;
    }
    Ok(())
}

pub fn save_language(paths: &Paths) -> Result<()> {
    if config(paths)?.is_some() {
        change(paths, |_| ())?;
    }
    Ok(())
}

pub fn set_global(paths: &Paths, home: &Path) -> Result<()> {
    change(paths, |c| c.global = home.into())?;
    node::refresh_commands(paths)
}

/// Shows a folder on the Java page, which keeps what it had chosen.
pub fn add_project(paths: &Paths, dir: &Path) -> Result<()> {
    // Forward slashes from a file dialog become the system's own.
    let dir: PathBuf = dir.components().collect();
    change(paths, |c| {
        if !c.projects.iter().any(|p| same_dir(&p.0, &dir)) {
            c.projects.push((dir, PathBuf::new()));
        }
    })?;
    node::refresh_commands(paths)
}

/// `None`: what its own file says, or the same as everywhere.
pub fn set_project(paths: &Paths, dir: &Path, home: Option<&Path>) -> Result<()> {
    change(paths, |c| {
        if let Some(p) = c.projects.iter_mut().find(|p| same_dir(&p.0, dir)) {
            p.1 = home.map(Into::into).unwrap_or_default();
        }
    })?;
    node::refresh_commands(paths)
}

pub fn remove_project(paths: &Paths, dir: &Path) -> Result<()> {
    change(paths, |c| c.projects.retain(|p| !same_dir(&p.0, dir)))?;
    node::refresh_commands(paths)
}

/// Where `JAVA_HOME` of new terminals points to, if that is not the Java that is used everywhere.
/// Programs such as Maven and Gradle go by it.
pub fn other_home(paths: &Paths) -> Option<PathBuf> {
    let global = config(paths).ok()??.global;
    if global.as_os_str().is_empty() {
        return None;
    }
    let set = PathBuf::from(envvar::in_new_shell("JAVA_HOME")?);
    (!same_dir(&set, &global)).then_some(set)
}

#[cfg(test)]
mod tests {
    use super::choose::*;
    use super::*;
    use crate::python::choose::Wanted;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mserver-java-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(home: &Path, version: &str, commands: &[&str]) {
        std::fs::create_dir_all(home.join("bin")).unwrap();
        for c in commands {
            std::fs::write(command(home, c), "").unwrap();
        }
        let text = format!("IMPLEMENTOR=\"Azul Systems, Inc.\"\nJAVA_VERSION=\"{version}\"\nJAVA_VERSION_DATE=\"x\"\n");
        std::fs::write(home.join("release"), text).unwrap();
    }

    fn found(home: &Path) -> Found {
        Found {
            id: format!("{}{}", local::PREFIX, command(home, "java").display()),
            kind: "java".into(),
            name: "Java".into(),
            version: String::new(),
            exe: command(home, "java"),
            origin: Origin::Plain,
            server: false,
            latest: String::new(),
            launch: None,
            started: false,
            about: String::new(),
            dependency: false,
            category: Default::default(),
        }
    }

    #[test]
    fn versions_and_what_files_ask_for() {
        let root = scratch("versions");
        let homes = ["21.0.13.1", "21.0.2", "17.0.8", "1.8.0_392", "27"].map(|v| {
            let home = root.join(v);
            put(&home, v, &["java"]);
            home
        });
        assert_eq!(version(&homes[3]).as_deref(), Some("8.0.392"));
        for (spec, want) in [
            ("21", Some("21.0.13.1")),
            ("21.0", Some("21.0.13.1")),
            ("21.0.2", Some("21.0.2")),
            ("openjdk64-21.0.2", Some("21.0.2")),
            ("temurin-21.0.5+11.0.LTS", Some("21.0.13.1")),
            ("21.0.5-tem", Some("21.0.13.1")),
            ("corretto-17.0.13.11.1", Some("17.0.8")),
            ("1.8", Some("1.8.0_392")),
            ("8", Some("1.8.0_392")),
            ("zulu64-1.8.0.392", Some("1.8.0_392")),
            ("27-ea", Some("27")),
            ("jdk17", Some("17.0.8")),
            ("11", None),
            ("2", None),
            ("system", None),
            ("", None),
        ] {
            assert_eq!(matching(spec, &homes), want.map(|w| root.join(w)), "{spec}");
        }
        let long: Vec<u32> = (7..=33).filter(|n| long_term(&format!("{n}.0.1"))).collect();
        assert_eq!(long, [8, 11, 17, 21, 25, 29, 33]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn the_nearest_choice_counts() {
        let top = scratch("near");
        let deep = top.join("app/src");
        std::fs::create_dir_all(&deep).unwrap();
        let mut c = Config::default();
        assert_eq!(wanted(&c, &deep), None);
        c.global = "g".into();
        c.projects.push((top.clone(), PathBuf::new()));
        assert_eq!(wanted(&c, &deep), Some(Wanted::Folder("g".into())), "only on the page");
        let file = top.join(".sdkmanrc");
        std::fs::write(&file, "# x\nmaven=3.9\njava = 21.0.5-tem\n").unwrap();
        assert_eq!(wanted(&c, &deep), Some(Wanted::Version("21.0.5-tem".into(), file)));
        c.projects[0].1 = "p q".into();
        assert_eq!(wanted(&c, &deep), Some(Wanted::Folder("p q".into())));
        let file = top.join("app/.java-version");
        std::fs::write(&file, "17\r\n").unwrap();
        assert_eq!(wanted(&c, &deep), Some(Wanted::Version("17".into(), file)));
        c.homes.push("a=b".into());
        assert_eq!(Config::parse(&c.text()), c);
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn javas_from_everywhere() {
        let root = scratch("all");
        let paths = Paths::new(root.join("data"));
        let env = |name: &str, version: &str| {
            let dir = root.join("envs").join(name);
            let home = dir.join("lib").join("jvm");
            put(&home, version, &["java", "javac", "jshell", "klist"]);
            Env {
                name: name.into(),
                dir,
                base: false,
                python: None,
                java: Some(home),
            }
        };
        let envs = [env("java-21.0.13.1", "21.0.13.1"), env("spark", "17.0.8")];
        let old = root.join("jdk8");
        put(&old, "1.8.0_392", &["java", "javac", "javah"]);
        put(&old.join("jre"), "1.8.0_392", &["java"]);
        let scan = [
            found(&old.join("jre")),
            found(&old),
            found(&root.join("gone")),
            found(envs[1].java.as_ref().unwrap()),
        ];
        let list = all(&envs, &scan);
        let short: Vec<_> = list
            .iter()
            .map(|j| (j.version.as_str(), j.own_env().is_some()))
            .collect();
        assert_eq!(short, [("21.0.13.1", true), ("17.0.8", false), ("8.0.392", false)]);
        assert_eq!(
            (list[2].home.as_path(), list[2].vendor.as_str()),
            (old.as_path(), "Zulu")
        );

        // Looking at the page alone does not take `java` over.
        refresh(&paths, &list).unwrap();
        assert!(commands(paths.root()).is_empty());
        take_over(&paths, &list).unwrap();
        assert_eq!(commands(paths.root()), ["java", "javac", "javah", "jshell"]);
        set_global(&paths, &list[0].home).unwrap();
        add_project(&paths, &root).unwrap();
        set_project(&paths, &root, Some(&list[0].home)).unwrap();
        assert_eq!(used_for(&paths, &list[0].home).len(), 2);
        forget(&paths, &list[0].home).unwrap();
        let c = config(&paths).unwrap().unwrap();
        assert_eq!((c.global.as_os_str().len(), c.homes.len()), (0, 2));
        assert_eq!(c.projects[0].1, list[0].home, "the launcher says what is wrong");
        std::fs::remove_dir_all(&root).unwrap();
    }
}
