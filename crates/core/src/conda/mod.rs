//! conda and its environments, whichever kind it is: Miniconda, Anaconda, Miniforge, mamba or
//! micromamba. The last one is what MServer installs where there is none.
//!
//! What environments there are, and what is in them, is told from files, without running anything.

pub mod choose;

#[allow(unused_imports)]
use crate::envvar;
use crate::install::Step;
use crate::net::{self, Transfer};
use crate::{java, local, sys, Paths};
use anyhow::{bail, Context, Result};
use choose::ROOT;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant, SystemTime};

/// Packages come from conda-forge, which is free for everybody; the channel Anaconda is set to is
/// not. The others are copies of it, for where that is blocked.
const CHANNELS: [&str; 3] = [
    "conda-forge",
    "https://repo.prefix.dev/conda-forge",
    "https://mirrors.tuna.tsinghua.edu.cn/anaconda/cloud/conda-forge",
];

#[derive(Clone, Debug, PartialEq)]
pub struct Conda {
    pub exe: PathBuf,
    pub version: String,
    /// Whether MServer installed it.
    pub own: bool,
    /// The original one, and not mamba or micromamba.
    pub classic: bool,
    pub root: PathBuf,
    /// Where new environments may go.
    envs: Vec<PathBuf>,
    /// Where its downloads may go.
    pkgs: Vec<PathBuf>,
    stamp: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Env {
    pub name: String,
    pub dir: PathBuf,
    /// The one conda itself is in.
    pub base: bool,
    /// The version of Python in it.
    pub python: Option<String>,
    /// The home of the Java in it.
    pub java: Option<PathBuf>,
}

impl Env {
    /// Whether it is there for its Java alone, as those are that MServer makes.
    pub fn for_java(&self) -> bool {
        !self.base && self.java.is_some() && self.python.is_none() && self.name.starts_with(java::ENV)
    }

    fn read(dir: &Path, base: bool) -> Self {
        let name = dir.file_name().unwrap_or(dir.as_os_str()).to_string_lossy();
        let python = choose::version_of(dir, "python");
        Self {
            name: if base { "base".into() } else { name.into_owned() },
            dir: dir.into(),
            base,
            python: python.filter(|_| crate::python::choose::program(dir).is_some()),
            java: java::choose::in_env(dir),
        }
    }
}

// ---- conda itself ----------------------------------------------------------------------------

fn home() -> Option<PathBuf> {
    std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).map(PathBuf::from)
}

/// Where the installers of the various kinds put them.
fn usual_places() -> Vec<PathBuf> {
    let names = [
        "miniforge3",
        "mambaforge",
        "miniconda3",
        "anaconda3",
        "miniconda",
        "anaconda",
        "micromamba",
    ];
    let mut above: Vec<PathBuf> = home().into_iter().collect();
    let mut v = vec![];
    if cfg!(windows) {
        let vars = ["LOCALAPPDATA", "ProgramData"].map(std::env::var_os);
        above.extend(vars.into_iter().flatten().map(PathBuf::from));
        #[cfg(windows)]
        above.extend(sys::fixed_drives().into_iter().map(|d| PathBuf::from(d + "\\")));
    } else {
        above.extend(["/opt", "/opt/homebrew", "/usr/local"].map(PathBuf::from));
        for cask in ["miniforge", "mambaforge", "miniconda", "anaconda"] {
            v.push(sys::brew_prefix().join("Caskroom").join(cask).join("base"));
        }
    }
    v.extend(above.iter().flat_map(|d| names.map(|n| d.join(n))));
    v.retain(|d| d.is_dir());
    v
}

/// Every environment that some conda of this user made. All kinds keep this list.
fn registered() -> Vec<PathBuf> {
    let file = home().map(|h| h.join(".conda").join("environments.txt"));
    let text = file.and_then(|f| std::fs::read_to_string(f).ok()).unwrap_or_default();
    let lines = text.lines().map(|l| PathBuf::from(l.trim()));
    lines.filter(|d| d.is_absolute()).collect()
}

/// The program of a conda that is installed in a folder.
fn program_in(root: &Path) -> Option<PathBuf> {
    let places: &[&str] = if cfg!(windows) {
        &["Scripts\\conda.exe", "Library\\bin\\mamba.exe", "micromamba.exe"]
    } else {
        &["bin/conda", "bin/mamba", "bin/micromamba"]
    };
    places.iter().map(|p| root.join(p)).find(|p| p.is_file())
}

/// Every program that may be a conda. One that was there before MServer comes first.
fn programs(paths: &Paths) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = ["CONDA_EXE", "MAMBA_EXE"]
        .iter()
        .filter_map(|n| Some(PathBuf::from(std::env::var_os(n)?)))
        .collect();
    let mut dirs: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    #[cfg(windows)]
    dirs.extend(envvar::search_path());
    if let Some(home) = home() {
        dirs.extend([".local/bin", "scoop/shims"].map(|d| home.join(d)));
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        dirs.extend(local.map(|d| d.join("Microsoft/WinGet/Links")));
    } else {
        dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let bin = paths.bin();
    for d in dirs.iter().filter(|d| !sys::same_path(d, &bin)) {
        // Only this one of its folders may be on PATH, with a batch file in it.
        let above = d.file_name().filter(|n| *n == "condabin").and(d.parent());
        v.extend(above.and_then(program_in));
        v.extend(["conda", "mamba", "micromamba"].map(|n| local::program(d, n)));
    }
    let roots = usual_places().into_iter().chain(registered());
    v.extend(roots.filter_map(|d| program_in(&d)));
    v.retain(|p| p.is_absolute() && p.is_file() && !p.starts_with(paths.root()));
    v.extend(choose::own_program(paths.root()));
    v
}

/// The conda to use. Asking one takes a moment, so `known` is kept if it is still the same.
pub fn find(paths: &Paths, known: Option<&Conda>) -> Option<Conda> {
    let mut seen: Vec<PathBuf> = vec![];
    for exe in programs(paths) {
        if seen.contains(&exe) {
            continue;
        }
        let same = |k: &&Conda| k.exe == exe && k.stamp == crate::node::choose::stamp(&exe);
        if let Some(k) = known.filter(same) {
            return Some(k.clone());
        }
        if let Some(c) = ask(paths, &exe) {
            return Some(c);
        }
        seen.push(exe);
    }
    None
}

fn ask(paths: &Paths, exe: &Path) -> Option<Conda> {
    let own = exe.starts_with(paths.root());
    let mut c = command(paths, exe, own.then(|| choose::own_root(paths.root())).as_deref());
    // Programs started from the Dock do not get the variables a terminal has.
    #[cfg(not(windows))]
    if !own && std::env::var_os(ROOT).is_none() && exe.file_name().is_some_and(|n| n == choose::MICROMAMBA) {
        if let Some(root) = envvar::in_new_shell(ROOT) {
            c.env(ROOT, root);
        }
    }
    c.args(["info", "--json"]);
    // It is written in Python, whose first start can take long.
    let said = local::answer(&mut c, Duration::from_secs(40))?;
    let (version, classic, root, envs, pkgs) = parse_info(&said)?;
    Some(Conda {
        stamp: crate::node::choose::stamp(exe),
        exe: exe.into(),
        version,
        own,
        classic,
        root,
        envs,
        pkgs,
    })
}

type Info = (String, bool, PathBuf, Vec<PathBuf>, Vec<PathBuf>);

/// conda and micromamba call the same things by different names.
fn parse_info(text: &str) -> Option<Info> {
    let text = text.get(text.find('{')?..=text.rfind('}')?)?;
    let j: serde_json::Value = serde_json::from_str(text).ok()?;
    let one = |names: &[&str]| names.iter().find_map(|n| j[n].as_str()).map(String::from);
    let list = |names: [&str; 2]| -> Vec<PathBuf> {
        let list = names.iter().find_map(|n| j[n].as_array());
        let texts = list.into_iter().flatten().filter_map(|d| d.as_str());
        texts.map(PathBuf::from).collect()
    };
    let version = one(&[
        "conda_version",
        "micromamba version",
        "mamba version",
        "libmamba version",
    ])?;
    let root = one(&["root_prefix", "base environment"])?;
    // Some versions add this.
    let root = root.trim_end_matches(" (writable)").trim_end_matches(" (read-only)");
    Some((
        version,
        j["conda_version"].is_string(),
        root.into(),
        list(["envs_dirs", "envs directories"]),
        list(["pkgs_dirs", "package cache"]),
    ))
}

fn command(paths: &Paths, exe: &Path, root: Option<&Path>) -> Command {
    let mut c = sys::command(exe);
    let _ = std::fs::create_dir_all(paths.root());
    c.current_dir(paths.root())
        .env("NO_COLOR", "1")
        // Python would write in the system's code page, and only now and then.
        .env("PYTHONUTF8", "1")
        .env("PYTHONUNBUFFERED", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(root) = root {
        c.env(ROOT, root);
    }
    c
}

impl Conda {
    /// What to call it: "conda 26.11.1".
    pub fn label(&self) -> String {
        let name = self.exe.file_stem().unwrap_or_default().to_string_lossy();
        format!("{name} {}", self.version)
    }

    /// Runs it, and hands on what it says meanwhile; `tick` is called now and then. Returns what
    /// it answered, or fails with its complaint.
    fn run(
        &self,
        paths: &Paths,
        args: &[&str],
        cancel: &AtomicBool,
        mut on: impl FnMut(Option<&str>),
    ) -> Result<String> {
        let mut c = command(paths, &self.exe, (!self.classic).then_some(self.root.as_path()));
        // Ends conda when this function does.
        let mut group = sys::spawn_group(c.args(args)).with_context(|| self.exe.display().to_string())?;
        let streams: [Box<dyn Read + Send>; 2] = [
            Box::new(group.1.stdout.take().context("stdout")?),
            Box::new(group.1.stderr.take().context("stderr")?),
        ];
        let (send, parts) = mpsc::channel();
        for (i, mut stream) in streams.into_iter().enumerate() {
            let send = send.clone();
            std::thread::spawn(move || {
                let mut b = [0; 16384];
                while let Ok(n @ 1..) = stream.read(&mut b) {
                    if send.send((i, b[..n].to_vec())).is_err() {
                        return;
                    }
                }
            });
        }
        drop(send);
        let mut said = [vec![], vec![]];
        let mut told = 0;
        loop {
            match parts.recv_timeout(Duration::from_millis(250)) {
                Ok((i, part)) => said[i].extend(part),
                Err(RecvTimeoutError::Timeout) => on(None),
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(net::cancelled());
            }
            while let Some(n) = said[0][told..].iter().position(|b| matches!(b, b'\n' | b'\r')) {
                let line = String::from_utf8_lossy(&said[0][told..told + n]).into_owned();
                told += n + 1;
                if !line.trim().is_empty() {
                    on(Some(line.trim()));
                }
            }
        }
        let [answer, error] = said.map(|s| String::from_utf8_lossy(&s).into_owned());
        if !group.1.wait()?.success() {
            bail!("{}", complaint(&error, &answer));
        }
        Ok(answer)
    }

    /// Runs it with each of the channels until it works.
    fn with_channel(
        &self,
        paths: &Paths,
        (before, after): (&[&str], &[&str]),
        cancel: &AtomicBool,
        mut on: impl FnMut(Option<&str>),
    ) -> Result<String> {
        let mut first = None;
        for channel in CHANNELS {
            let args = [before, &["--override-channels", "-c", channel], after].concat();
            match self.run(paths, &args, cancel, &mut on) {
                Ok(answer) => return Ok(answer),
                Err(e) if cancel.load(Ordering::Relaxed) || is_final(&format!("{e:#}")) => return Err(e),
                // Why it failed at first says more.
                Err(e) => first = first.or(Some(e)),
            }
        }
        Err(first.context("conda")?)
    }
}

/// From where the error begins: warnings, tables and progress come before it.
fn complaint(error: &str, answer: &str) -> String {
    // With `--json`, it is among the rest there.
    let json = answer.get(answer.find('{').unwrap_or(0)..).unwrap_or_default();
    if let Ok(j) = serde_json::from_str::<serde_json::Value>(json) {
        let log = j["log_history"].as_array().into_iter().flatten().rev();
        let mut serious = log.filter(|l| l["level"] == "critical" || l["level"] == "error");
        let of_mamba = serious.find_map(|l| l["message"].as_str());
        if let Some(text) = j["message"].as_str().or(of_mamba) {
            return shortened(text);
        }
    }
    let text = if error.trim().is_empty() { answer } else { error };
    let lines: Vec<&str> = text.lines().map(str::trim_end).filter(|l| !l.is_empty()).collect();
    let begins = |l: &&str| {
        let first = l.split([' ', ':']).next().unwrap_or_default();
        ["error", "critical"].contains(&first) || (first.ends_with("Error") && l.contains(": "))
    };
    let from = lines.iter().position(begins).unwrap_or(0);
    // The last word of micromamba's repeats the first.
    let more = |l: &&&str| !l.starts_with("warning") && !l.starts_with("critical");
    let first = lines.get(from).copied().unwrap_or_default();
    let plain = ["error", "critical"].iter().find_map(|level| first.strip_prefix(level));
    let plain = plain.map(|l| l.trim_start().trim_start_matches("libmamba").trim_start());
    let mut lines: Vec<&str> = lines.iter().skip(from + 1).filter(more).copied().collect();
    lines.insert(0, plain.unwrap_or(first));
    shortened(&lines.join("\n"))
}

/// Some explanations go on for pages.
fn shortened(text: &str) -> String {
    let text = text.trim();
    match text.char_indices().nth(700) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text.into(),
    }
}

/// Whether another copy of the channel would not help.
fn is_final(complaint: &str) -> bool {
    let known = [
        "does not exist (perhaps a typo",
        "PackagesNotFound",
        "Could not solve",
        "UnsatisfiableError",
    ];
    known.iter().any(|k| complaint.contains(k))
}

// ---- environments ----------------------------------------------------------------------------

/// Every environment there is: those of this conda, of others in the usual places, and those in the
/// list all of them keep. The ones conda itself is in come first.
pub fn envs(paths: &Paths, conda: Option<&Conda>) -> Vec<Env> {
    let own = choose::own_root(paths.root());
    let mut roots: Vec<PathBuf> = conda
        .map(|c| c.root.clone())
        .into_iter()
        .chain(usual_places())
        .collect();
    roots.push(own);
    let mut above: Vec<PathBuf> = roots.iter().map(|r| r.join("envs")).collect();
    above.extend(conda.into_iter().flat_map(|c| c.envs.clone()));
    let inside = above
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten());
    let mut dirs = roots.clone();
    dirs.extend(inside.map(|e| e.path()));
    dirs.extend(registered());
    let mut seen: Vec<PathBuf> = vec![];
    for d in dirs {
        if choose::is_env(&d) && !seen.iter().any(|s| sys::same_path(s, &d)) {
            seen.push(d);
        }
    }
    let base = |d: &Path| d.join("condabin").is_dir();
    let mut v: Vec<Env> = seen.iter().map(|d| Env::read(d, base(d))).collect();
    v.sort_by_key(|e| (!e.base, e.name.to_lowercase()));
    v
}

/// What is lost with a conda that is in this folder: the environments it keeps there.
pub fn envs_below(root: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(root.join("envs"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| choose::is_env(&e.path()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

/// Why an environment cannot have this name, if it cannot.
pub fn check_name(name: &str, envs: &[Env]) -> Result<()> {
    let fine = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
    let start = name.starts_with(|c: char| c.is_ascii_alphanumeric() || c == '_');
    if !start || !name.chars().all(fine) || name.ends_with('.') || ["base", "root"].contains(&name) {
        bail!(msg!(
            "环境名称只能用字母、数字和 - _ .，并以字母或数字开头",
            "The name can have letters, digits and - _ . and begins with a letter or a digit",
            "Le nom peut contenir des lettres, des chiffres et - _ . et commence par une lettre ou un chiffre"
        ));
    }
    if envs.iter().any(|e| e.name.eq_ignore_ascii_case(name)) {
        return Err(taken(name));
    }
    Ok(())
}

fn taken(name: &str) -> anyhow::Error {
    anyhow::anyhow!(msg!(
        "已经有名为 {} 的环境",
        "There is already an environment named {}",
        "Il existe déjà un environnement nommé {}",
        name
    ))
}

/// Makes a new environment with these packages, and returns its folder.
pub fn create(
    paths: &Paths,
    conda: &Conda,
    name: &str,
    packages: &[&str],
    cancel: &AtomicBool,
    on: &dyn Fn(Step),
) -> Result<PathBuf> {
    paths.prepare()?;
    // The longest name in a Java package.
    const LONGEST: usize = 165;
    if cfg!(windows) && conda.root.as_os_str().len() + LONGEST > 260 {
        bail!(msg!(
            "conda 的目录路径太长，Windows 放不下里面的文件：\n{}",
            "The path of conda's folder is too long for Windows to keep its files there:\n{}",
            "Le chemin du dossier de conda est trop long pour que Windows y garde ses fichiers :\n{}",
            conda.root.display()
        ));
    }
    let places: Vec<PathBuf> = conda.envs.iter().map(|d| d.join(name)).collect();
    if places.iter().any(|d| d.exists()) {
        return Err(taken(name));
    }
    on(Step::Output(msg!(
        "正在查找需要的软件包…",
        "Finding the packages…",
        "Recherche des paquets…"
    )));
    let mut watch = Watch::new(&conda.pkgs);
    let r = conda.with_channel(paths, (&["create", "-y", "-n", name], packages), cancel, |line| {
        if let Some(step) = watch.step(line) {
            on(step);
        }
    });
    let made = places.iter().find(|d| choose::is_env(d));
    match (r, made) {
        (Ok(_), Some(dir)) => Ok(dir.clone()),
        (Ok(_), None) => bail!("{name}: {}", conda.root.display()),
        (Err(e), _) => {
            // None of them was there before.
            for d in places.iter().filter(|d| d.is_dir()) {
                let _ = std::fs::remove_dir_all(d);
            }
            Err(e)
        }
    }
}

/// Deletes an environment, with everything in it.
pub fn remove(paths: &Paths, conda: &Conda, dir: &Path) -> Result<()> {
    let refused = || {
        anyhow::anyhow!(msg!(
            "无法删除 {}，请关闭正在使用它的程序后重试",
            "Cannot delete {}; close the programs using it and try again",
            "Impossible de supprimer {} ; fermez les programmes qui l'utilisent",
            dir.display()
        ))
    };
    let mut programs = choose::path_dirs(dir);
    if let Some(home) = java::choose::in_env(dir) {
        programs.extend(["bin", "bin/server"].map(|d| home.join(d)));
    }
    // conda would delete everything else.
    if sys::in_use(&programs) {
        return Err(refused());
    }
    let text = dir.to_string_lossy();
    conda.run(paths, &removal(conda.classic, &text), &AtomicBool::new(false), |_| ())?;
    if choose::is_env(dir) {
        return Err(refused());
    }
    Ok(())
}

/// What deletes an environment. The original conda refuses even that while the terms of a channel
/// it is set to are not accepted, and `env remove` takes no other channel.
fn removal(classic: bool, dir: &str) -> Vec<&str> {
    if classic {
        let channel = ["--override-channels", "-c", CHANNELS[0]];
        [&["remove", "-y", "--all"], &channel[..], &["-p", dir]].concat()
    } else {
        vec!["env", "remove", "-y", "-p", dir]
    }
}

// ---- packages --------------------------------------------------------------------------------

/// Every version of a package there is for this computer, in no particular order. `usual` tells the
/// builds that count.
pub fn versions(paths: &Paths, conda: &Conda, package: &str, usual: impl Fn(&str) -> bool) -> Result<Vec<String>> {
    let search: &[&str] = &["search", "--json"];
    let text = conda.with_channel(paths, (search, &[package]), &AtomicBool::new(false), |_| ())?;
    parse_versions(&text, package, usual).with_context(|| conda.label())
}

fn parse_versions(text: &str, package: &str, usual: impl Fn(&str) -> bool) -> Result<Vec<String>> {
    let text = &text[text.find('{').unwrap_or(0)..];
    let j: serde_json::Value = serde_json::from_str(text)?;
    let list = j[package]
        .as_array()
        .or_else(|| j["result"]["pkgs"].as_array())
        .context(package.to_string())?;
    let mut v: Vec<String> = list
        .iter()
        .filter(|p| p["name"] == package && p["build"].as_str().is_some_and(&usual))
        .filter_map(|p| Some(p["version"].as_str()?.into()))
        .collect();
    v.sort();
    v.dedup();
    Ok(v)
}

/// conda does not say how far it is, but its downloads grow where anybody can see them.
struct Watch<'a> {
    dirs: &'a [PathBuf],
    begun: SystemTime,
    total: u64,
    last: Option<(Instant, u64)>,
    speed: f64,
    installing: bool,
}

impl<'a> Watch<'a> {
    fn new(dirs: &'a [PathBuf]) -> Self {
        Self {
            dirs,
            begun: SystemTime::now(),
            total: 0,
            last: None,
            speed: 0.0,
            installing: false,
        }
    }

    fn step(&mut self, line: Option<&str>) -> Option<Step> {
        if let Some(line) = line {
            if let Some(total) = total_in(line) {
                self.total = total;
            }
            let installs = ["Linking ", "Preparing transaction"]
                .iter()
                .any(|s| line.starts_with(s));
            if installs && !self.installing {
                self.installing = true;
                return Some(Step::Configuring);
            }
            return None;
        }
        if self.total == 0 || self.installing {
            return None;
        }
        let now = Instant::now();
        let done: u64 = self.dirs.iter().map(|d| downloaded(d, self.begun, 0)).sum();
        // Sizes are rounded where conda tells them.
        let done = done.min(self.total);
        let since = self.last.map_or(1.0, |l| (now - l.0).as_secs_f64());
        if since < 0.4 {
            return None;
        }
        let new = self.last.map_or(0.0, |l| done.saturating_sub(l.1) as f64 / since);
        self.speed = if self.speed == 0.0 {
            new
        } else {
            self.speed * 0.6 + new * 0.4
        };
        self.last = Some((now, done));
        // The rest of the time is for unpacking.
        if done as f64 > self.total as f64 * 0.98 {
            return Some(Step::Extracting);
        }
        Some(Step::Downloading(Transfer {
            done,
            total: self.total,
            per_second: self.speed as u64,
        }))
    }
}

/// `Total download: 182MB` of micromamba, or `Total:       162.5 MB` of conda, whose MB are larger.
fn total_in(line: &str) -> Option<u64> {
    let rest = line.trim().strip_prefix("Total")?;
    let (rest, kilo) = match rest.strip_prefix(" download:") {
        Some(rest) => (rest.trim(), 1000_f64),
        None => (rest.strip_prefix(':')?.trim(), 1024.0),
    };
    let end = rest.find(|c: char| !(c.is_ascii_digit() || c == '.'))?;
    let unit = match rest[end..].trim() {
        "B" => 1.0,
        "kB" | "KB" => kilo,
        "MB" => kilo.powi(2),
        "GB" => kilo.powi(3),
        _ => return None,
    };
    Some((rest[..end].parse::<f64>().ok()? * unit) as u64)
}

/// How much of the archives in a folder is new. Micromamba sorts them by where they are from.
fn downloaded(dir: &Path, since: SystemTime, depth: u32) -> u64 {
    let mut sum = 0;
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if e.file_type().is_ok_and(|t| t.is_dir()) {
            // Not into packages, whose folders are called `name-version-build`.
            let sorted = name == "https" || (depth > 0 && name.matches('-').count() < 2);
            if sorted && depth < 8 {
                sum += downloaded(&e.path(), since, depth + 1);
            }
        } else if [".conda", ".tar.bz2", ".partial", ".part"]
            .iter()
            .any(|x| name.ends_with(x))
        {
            // What the folder says about a file that is being written can be old.
            if let Ok(m) = std::fs::metadata(e.path()) {
                sum += if m.modified().is_ok_and(|t| t >= since) {
                    m.len()
                } else {
                    0
                };
            }
        }
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mserver-conda-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn put(file: PathBuf, text: &str) {
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    }

    #[test]
    fn environments_are_read_from_their_files() {
        let root = scratch("envs");
        let paths = Paths::new(root.join("data"));
        let conda = Conda {
            exe: root.join("conda"),
            version: "1".into(),
            own: false,
            classic: true,
            root: root.join("mini"),
            envs: vec![root.join("mini/envs"), root.join("more")],
            pkgs: vec![],
            stamp: String::new(),
        };
        let python = if cfg!(windows) { "python.exe" } else { "bin/python3" };
        let java = if cfg!(windows) { "bin/java.exe" } else { "bin/java" };
        let env = |dir: &str, packages: &[&str]| {
            let dir = root.join(dir);
            std::fs::create_dir_all(dir.join("conda-meta")).unwrap();
            for p in packages {
                put(dir.join("conda-meta").join(format!("{p}.json")), "");
                if p.starts_with("python-3") {
                    put(dir.join(python), "");
                }
                if p.starts_with("openjdk-") {
                    put(dir.join("lib/jvm").join(java), "");
                    put(dir.join("lib/jvm/release"), "JAVA_VERSION=\"21.0.13.1\"\n");
                }
            }
        };
        env("mini", &["conda-26.11.1-py313_0", "python-3.13.18-h1_0_cpython"]);
        std::fs::create_dir_all(root.join("mini/condabin")).unwrap();
        env(
            "mini/envs/Web",
            &["python-dateutil-2.9.0-py_0", "python-3.12.16-h1_0", "openjdk-21-h_0"],
        );
        env("more/java-21.0.13.1", &["openjdk-21.0.13.1-h18f690b_22"]);
        env("data/conda/envs/r", &["r-base-4.5.2-h1_0"]);
        std::fs::create_dir_all(root.join("mini/envs/.trash")).unwrap();

        // Those of the user's own conda, if there is one, are not of interest here.
        let mut list = envs(&paths, Some(&conda));
        list.retain(|e| e.dir.starts_with(&root));
        let short: Vec<_> = list
            .iter()
            .map(|e| (e.name.as_str(), e.python.as_deref(), e.for_java()))
            .collect();
        assert_eq!(
            short,
            [
                ("base", Some("3.13.18"), false),
                ("java-21.0.13.1", None, true),
                ("r", None, false),
                ("Web", Some("3.12.16"), false),
            ]
        );
        assert_eq!(
            list[3].java,
            Some(root.join("mini/envs/Web/lib/jvm").components().collect())
        );
        assert_eq!(envs_below(&root.join("mini")), ["Web"]);

        check_name("data-science_2.0", &list).unwrap();
        for bad in ["", "a b", "../x", "-x", "base", "WEB", "x.", "中文"] {
            assert!(check_name(bad, &list).is_err(), "{bad}");
        }
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn what_the_different_kinds_say_about_themselves() {
        let classic = r#"a warning
            {"conda_version": "26.11.1", "root_prefix": "C:\\mini", "envs_dirs": ["C:\\mini\\envs", "D:\\e"], "pkgs_dirs": ["C:\\mini\\pkgs"]}"#;
        let (version, is_classic, root, envs, pkgs) = parse_info(classic).unwrap();
        assert_eq!(
            (version.as_str(), is_classic, root),
            ("26.11.1", true, PathBuf::from("C:\\mini"))
        );
        assert_eq!((envs.len(), pkgs.len()), (2, 1));
        let micro = r#"{"base environment": "/r (writable)", "micromamba version": "2.10.0", "libmamba version": "2.9",
            "envs directories": ["/r/envs"], "package cache": ["/r/pkgs", "/h/pkgs"]}"#;
        let (version, is_classic, root, envs, pkgs) = parse_info(micro).unwrap();
        assert_eq!(
            (version.as_str(), is_classic, root),
            ("2.10.0", false, PathBuf::from("/r"))
        );
        assert_eq!((envs.len(), pkgs.len()), (1, 2));
        assert!(parse_info("'conda' is not recognised").is_none());
    }

    /// conda refuses to do anything with a channel whose terms nobody accepted, and it is set to
    /// such channels at first.
    #[test]
    fn deleting_leaves_the_channels_of_the_user_alone() {
        let args = removal(true, "/e/java");
        assert!(args.contains(&"--override-channels"), "{args:?}");
        assert!(args.windows(2).any(|w| w == ["-c", CHANNELS[0]]), "{args:?}");
        assert!(
            args.contains(&"--all") && args.ends_with(&["-p", "/e/java"]),
            "{args:?}"
        );
        assert_eq!(removal(false, "/e/java"), ["env", "remove", "-y", "-p", "/e/java"]);
    }

    #[test]
    fn versions_in_both_kinds_of_answers() {
        let classic = r#"{"openjdk": [{"name": "openjdk", "version": "8.0.514", "build": "h_0"},
            {"name": "openjdk", "version": "21.0.13.1", "build": "h_1"}, {"name": "openjdk", "version": "21.0.13.1", "build": "h_2"}]}"#;
        assert_eq!(
            parse_versions(classic, "openjdk", |_| true).unwrap(),
            ["21.0.13.1", "8.0.514"]
        );
        let micro = r#"{"result": {"pkgs": [{"name": "python", "version": "3.14.11", "build": "h_cp314t"},
            {"name": "python", "version": "3.14.10", "build": "h_cp314"}]}}"#;
        assert_eq!(
            parse_versions(micro, "python", |b| !b.ends_with('t')).unwrap(),
            ["3.14.10"]
        );
        assert!(parse_versions("{}", "python", |_| true).is_err());
        assert_eq!(
            choose::version_in("python-3.12.16-hb12b558_0_cpython.json", "python").as_deref(),
            Some("3.12.16")
        );
        assert_eq!(choose::version_in("python-tzdata-2026.1-py_0.json", "python"), None);
        assert_eq!(choose::version_in("history", "python"), None);
    }

    #[test]
    fn complaints_begin_with_the_error() {
        let micro = "warning  libmamba Security Warning: This\nerror    libmamba Could not solve for environment specs\n    The following package could not be installed\n    └─ openjdk =17.0.99 * does not exist (perhaps a typo or a missing channel).\ncritical libmamba Could not solve";
        let said = complaint(micro, "Transaction");
        assert!(
            said.starts_with("Could not solve for environment specs\n    The following"),
            "{said}"
        );
        assert!(is_final(&said) && !said.contains("critical"), "{said}");
        let classic = "Retrying (Retry(total=2)) after connection broken\n\nCondaHTTPError: HTTP 000 CONNECTION FAILED for url <x>\nElapsed: -\n";
        let said = complaint(classic, "Channels:\n - conda-forge");
        assert!(said.starts_with("CondaHTTPError: HTTP 000"), "{said}");
        assert!(!is_final(&said));
        let json = r#"{"log_history": [{"level": "warning", "message": "w"}, {"level": "critical", "message": "Download error"}]}"#;
        assert_eq!(complaint("", json), "Download error");
        assert_eq!(complaint("", "{\"message\": \"No such package\"}"), "No such package");
        assert_eq!(complaint("odd\n", ""), "odd");
        assert!(complaint(&"长".repeat(2000), "").chars().count() < 710);
    }

    #[test]
    fn progress_is_told_from_the_downloads() {
        assert_eq!(total_in("  Total download: 182MB"), Some(182_000_000));
        assert_eq!(
            total_in("                                           Total:       162.5 MB"),
            Some(170_393_600)
        );
        assert_eq!(total_in("Total download: 0 B"), Some(0));
        assert_eq!(total_in("Total: many"), None);

        let root = scratch("watch");
        let begun = SystemTime::now() - Duration::from_secs(1);
        let bytes = |n: usize| "x".repeat(n);
        put(
            root.join("https/conda.anaconda.org/conda-forge/win-64/a-1-h_0.conda"),
            &bytes(1000),
        );
        put(
            root.join("https/conda.anaconda.org/conda-forge/win-64/a-1-h_0/info/x.conda"),
            &bytes(5000),
        );
        put(root.join("b-2-h_0.conda.partial"), &bytes(200));
        put(root.join("cache/x.conda"), &bytes(5000));
        assert_eq!(downloaded(&root, begun, 0), 1200);
        assert_eq!(downloaded(&root, SystemTime::now() + Duration::from_secs(9), 0), 0);

        let dirs = [root.clone()];
        let mut w = Watch::new(&dirs);
        w.begun = begun;
        assert!(w.step(None).is_none(), "nothing is known yet");
        assert!(w.step(Some("Total download: 2kB")).is_none());
        match w.step(None) {
            Some(Step::Downloading(t)) => assert_eq!((t.done, t.total), (1200, 2000)),
            _ => panic!(),
        }
        assert!(matches!(w.step(Some("Linking a-1-h_0")), Some(Step::Configuring)));
        assert!(w.step(Some("Linking b-2-h_0")).is_none() && w.step(None).is_none());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
