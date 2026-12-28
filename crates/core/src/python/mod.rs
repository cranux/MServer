//! Several Python versions side by side, all of them installed by uv, and the environments of conda.
//!
//! Whether MServer or somebody in a terminal has uv do something makes no difference: the versions
//! are where uv puts them, and the choices are in the files uv reads. Only what uv has no words for
//! is kept by MServer: that an environment of conda's was chosen.

pub mod choose;

use crate::install::Step;
use crate::settings::write_atomic;
use crate::{catalog, conda, envvar, i18n, local, net, node, sys, Kind, Paths};
use anyhow::{bail, Context, Result};
use choose::{Config, Python, Wanted};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::sync::Mutex;
use std::time::Duration;

/// Everything used here works since then.
const OLDEST_UV: [u32; 3] = [0, 8, 0];

/// A copy of what uv downloads, for where that is blocked. uv knows the checksums either way.
const MIRROR: &str = "https://registry.npmmirror.com/-/binary/python-build-standalone";

#[derive(Clone, Debug, PartialEq)]
pub struct Uv {
    pub exe: PathBuf,
    pub version: String,
    /// Whether MServer installed it.
    pub own: bool,
    /// Where it puts Pythons.
    pub dir: PathBuf,
}

pub struct Project {
    pub dir: PathBuf,
    /// What its own file asks for.
    pub spec: Option<String>,
    /// The environment of conda's that was chosen for it, which comes first.
    pub env: Option<PathBuf>,
    /// What its `pyproject.toml` asks for, which counts without those two.
    pub requires: Option<String>,
}

// ---- uv itself -------------------------------------------------------------------------------

/// Where uv may be. One that was there before MServer comes first.
fn places(paths: &Paths) -> Vec<PathBuf> {
    let mut v: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    #[cfg(windows)]
    v.extend(envvar::search_path());
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    if let Some(home) = home.map(PathBuf::from) {
        // Its own installer, cargo, Scoop.
        v.extend([".local/bin", ".cargo/bin", "scoop/shims"].map(|d| home.join(d)));
    }
    if cfg!(windows) {
        let local = std::env::var_os("LOCALAPPDATA").map(PathBuf::from);
        v.extend(local.map(|d| d.join("Microsoft/WinGet/Links")));
    } else {
        v.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    }
    let bin = paths.bin();
    v.retain(|d| d.is_absolute() && !sys::same_path(d, &bin));
    v.push(paths.type_dir(Kind::Tool).join(catalog::UV));
    v
}

/// The uv to use, unless there is none or it is too old. Takes a moment.
pub fn find_uv(paths: &Paths) -> Option<Uv> {
    let mut seen: Vec<PathBuf> = vec![];
    for exe in places(paths).iter().map(|d| local::program(d, "uv")) {
        if !exe.is_file() || seen.contains(&exe) {
            continue;
        }
        seen.push(exe.clone());
        let Some(version) = local::output_of(&exe, &["--version"]).and_then(|t| parse_uv(&t)) else {
            continue;
        };
        if let Some(dir) = python_dir(&exe) {
            return Some(Uv {
                own: exe.starts_with(paths.root()),
                exe,
                version,
                dir,
            });
        }
    }
    None
}

/// `uv 0.13.7 (316c827e0 2026-11-03 x86_64-pc-windows-msvc)`
fn parse_uv(text: &str) -> Option<String> {
    let version = text.trim().strip_prefix("uv ")?.split_whitespace().next()?;
    let mut numbers = version.split(['.', '-', '+']).map(|n| n.parse().unwrap_or(0));
    let have = [numbers.next()?, numbers.next()?, numbers.next()?];
    (have >= OLDEST_UV).then(|| version.into())
}

const DIR: &str = "UV_PYTHON_INSTALL_DIR";

fn python_dir(uv: &Path) -> Option<PathBuf> {
    // Programs started from the Dock do not get the variables a terminal has.
    #[cfg(not(windows))]
    if std::env::var_os(DIR).is_none() {
        static SET: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
        let set = SET.get_or_init(|| envvar::in_new_shell(DIR).map(PathBuf::from));
        if let Some(dir) = set.clone().filter(|d| d.is_absolute()) {
            return Some(dir);
        }
    }
    let said = local::output_of(uv, &["python", "dir", "--color", "never"])?;
    said.lines().map(|l| PathBuf::from(l.trim())).find(|d| d.is_absolute())
}

/// The file `uv python pin --global` writes.
fn global_file() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
    let dir = if cfg!(windows) {
        var("APPDATA")
    } else {
        var("XDG_CONFIG_HOME").or_else(|| Some(var("HOME")?.join(".config")))
    };
    Some(dir?.join("uv").join(choose::FILE))
}

impl Uv {
    fn command(&self, paths: &Paths) -> Command {
        let mut c = sys::command(&self.exe);
        // What a folder says about uv is for the projects in it.
        let _ = std::fs::create_dir_all(paths.root());
        c.current_dir(paths.root())
            .env(DIR, &self.dir)
            .env("NO_COLOR", "1")
            .env("UV_NO_PROGRESS", "1")
            .stdin(Stdio::null());
        c
    }

    /// What it answers, or its complaint as the error.
    fn ask(&self, paths: &Paths, args: &[&str]) -> Result<String> {
        let out = self
            .command(paths)
            .args(args)
            .output()
            .with_context(|| self.exe.display().to_string())?;
        if !out.status.success() {
            bail!("{}", complaint(&String::from_utf8_lossy(&out.stderr)));
        }
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    }

    /// Runs it for longer, and hands on what it says meanwhile.
    fn run(&self, paths: &Paths, args: &[&str], cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<()> {
        let mut c = self.command(paths);
        c.args(args).stdout(Stdio::null()).stderr(Stdio::piped());
        // Ends uv when this function does.
        let mut group = sys::spawn_group(&mut c).with_context(|| self.exe.display().to_string())?;
        let output = BufReader::new(group.1.stderr.take().context("uv")?);
        let (line, lines) = mpsc::channel();
        std::thread::spawn(move || output.lines().map_while(Result::ok).try_for_each(|l| line.send(l)));
        let mut said = vec![];
        loop {
            match lines.recv_timeout(Duration::from_millis(100)) {
                Ok(l) => {
                    log(&l);
                    said.push(l);
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
            if cancel.load(Ordering::Relaxed) {
                return Err(net::cancelled());
            }
        }
        if !group.1.wait()?.success() {
            bail!("{}", complaint(&said.join("\n")));
        }
        Ok(())
    }

    pub fn installed(&self) -> Vec<Python> {
        choose::installed(&self.dir)
    }

    pub fn home(&self, key: &str) -> PathBuf {
        self.dir.join(key)
    }
}

/// From where the error begins; warnings and progress come before it.
fn complaint(text: &str) -> &str {
    let text = text.trim();
    text.find("error: ").map_or(text, |i| &text[i + "error: ".len()..])
}

// ---- versions --------------------------------------------------------------------------------

/// Everything this uv can install, newest first. It knows that by heart.
pub fn releases(paths: &Paths, uv: &Uv) -> Result<Vec<Python>> {
    let mut args = vec!["python", "list", "--all-versions", "--only-downloads"];
    args.extend(["--output-format", "json"]);
    parse_list(&uv.ask(paths, &args)?)
}

fn parse_list(text: &str) -> Result<Vec<Python>> {
    let list: Vec<serde_json::Value> = serde_json::from_str(text).context("uv python list")?;
    let mut v: Vec<Python> = list
        .iter()
        .filter_map(|p| Python::parse(p["key"].as_str()?))
        // Runs in browsers only.
        .filter(|p| p.implementation != "pyodide")
        .collect();
    choose::sort(&mut v);
    Ok(v)
}

/// `key` is one of [`releases`].
pub fn install(paths: &Paths, uv: &Uv, key: &str, cancel: &AtomicBool, on: &dyn Fn(Step)) -> Result<()> {
    paths.prepare()?;
    let log = |line: &str| {
        if let Some(step) = step(line) {
            on(step);
        }
    };
    // Names such as `python3.14` in a folder of uv's are for those who use uv by itself.
    let args = ["python", "install", "--no-bin", key];
    let mut r = uv.run(paths, &args, cancel, &log);
    if r.is_err() && !cancel.load(Ordering::Relaxed) && key.starts_with("cpython-") {
        let mirrored = [&args[..], &["--mirror", MIRROR]].concat();
        // Why it failed at first says more.
        r = uv.run(paths, &mirrored, cancel, &log).or(r);
    }
    r?;
    if choose::program(&uv.home(key)).is_none() {
        bail!("{}", uv.home(key).display());
    }
    on(Step::Configuring);
    take_over(paths, uv)
}

/// What a line of uv's says about how far it is.
fn step(line: &str) -> Option<Step> {
    let line = line.trim();
    if line.starts_with("Downloaded ") {
        return Some(Step::Extracting);
    }
    let size = line
        .strip_prefix("Downloading ")
        .and_then(|l| Some(l.rsplit_once('(')?.1.trim_end_matches(')')))?;
    Some(Step::Output(msg!(
        "正在下载（{}）…",
        "Downloading ({})…",
        "Téléchargement ({})…",
        size
    )))
}

/// What the user should know before one is uninstalled. Takes a moment.
pub fn removal_text(paths: &Paths, uv: &Uv, key: &str) -> String {
    let list = uv.installed();
    let is_it = |spec: &str| choose::matching(spec, &list).is_some_and(|p| p.key == key);
    let mut text = msg!(
        "用 uv 卸载 Python {}？用它创建的虚拟环境之后不能再用。",
        "Uninstall Python {} with uv? Virtual environments made with it will stop working.",
        "Désinstaller Python {} avec uv ? Les environnements virtuels créés avec lui ne fonctionneront plus.",
        Python::parse(key).map_or(key.into(), |p| p.version)
    );
    let mut add = |title: String, lines: Vec<String>| {
        if !lines.is_empty() {
            text += &format!("\n\n{title}\n{}", lines.join("\n"));
        }
    };
    add(
        msg!(
            "这些用 uv tool 安装的工具需要它：",
            "These tools, installed with uv tool, need it:",
            "Ces outils, installés avec uv tool, en ont besoin :"
        ),
        tools_with(paths, uv, key),
    );
    let projects = projects(paths).unwrap_or_default().into_iter();
    let mut used: Vec<String> = projects
        .filter(|p| p.env.is_none() && p.spec.as_deref().is_some_and(is_it))
        .map(|p| p.dir)
        .chain(
            picks(paths, uv)
                .into_iter()
                .filter(|p| p.key.as_deref() == Some(key))
                .map(|p| p.dir),
        )
        .map(|dir| dir.display().to_string())
        .collect();
    if global_env(paths).is_none() && global_spec().is_some_and(|s| is_it(&s)) {
        used.insert(0, msg!("全局版本", "the global version", "version globale"));
    }
    add(msg!("它现在用于：", "It is used for:", "Il sert à :"), used);
    text
}

/// What `uv tool` installed with this Python.
fn tools_with(paths: &Paths, uv: &Uv, key: &str) -> Vec<String> {
    let dir = uv.ask(paths, &["tool", "dir"]).unwrap_or_default();
    let python = crate::service::real(&uv.home(key));
    let uses = |tool: &Path| {
        let text = std::fs::read_to_string(tool.join("pyvenv.cfg")).unwrap_or_default();
        let mut lines = text.lines().filter_map(|l| l.split_once('='));
        let home = lines.find(|l| l.0.trim() == "home").map(|l| PathBuf::from(l.1.trim()));
        home.is_some_and(|h| crate::service::real(&h).starts_with(&python))
    };
    let mut v: Vec<String> = std::fs::read_dir(dir.trim())
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| uses(&e.path()))
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    v.sort();
    v
}

pub fn uninstall(paths: &Paths, uv: &Uv, key: &str) -> Result<()> {
    let was_global = global(uv).is_some_and(|p| p.key == key);
    let home = uv.home(key);
    // uv would delete everything else and then fail.
    if !sys::in_use(std::slice::from_ref(&home)) {
        uv.run(paths, &["python", "uninstall", key], &AtomicBool::new(false), &|_| ())?;
    }
    if home.exists() {
        bail!(msg!(
            "无法删除 {}，请关闭正在使用它的程序后重试",
            "Cannot delete {}; close the programs using it and try again",
            "Impossible de supprimer {} ; fermez les programmes qui l'utilisent",
            home.display()
        ));
    }
    // With `3.14` there may be another one that suits.
    if was_global && global(uv).is_none() {
        if let Some(file) = global_file() {
            let _ = std::fs::remove_file(file);
        }
    }
    node::refresh_commands(paths)
}

/// The Python uv installed that a program belongs to: uv's folder, and its name for it.
pub fn of_uv(exe: &Path) -> Option<(PathBuf, String)> {
    exe.ancestors().skip(1).take(2).find_map(|home| {
        let key = home.file_name()?.to_str()?;
        Python::parse(key)?;
        Some((home.parent()?.into(), key.into()))
    })
}

// ---- choices ---------------------------------------------------------------------------------

/// What uv was told to use everywhere, as it is written down.
pub fn global_spec() -> Option<String> {
    choose::from_file(&global_file()?)
}

/// The installed Python that is used everywhere.
pub fn global(uv: &Uv) -> Option<Python> {
    choose::matching(&global_spec()?, &uv.installed()).cloned()
}

fn request(uv: &Uv, key: &str) -> Result<String> {
    let list = uv.installed();
    let p = list.iter().find(|p| p.key == key).with_context(|| key.to_string())?;
    Ok(p.request().into())
}

/// Has uv write down a version, for everywhere or for one folder.
fn pin(paths: &Paths, uv: &Uv, place: &[&str], key: &str) -> Result<()> {
    let version = request(uv, key)?;
    let args = [&["python", "pin", "--no-python-downloads"], place, &[&version]].concat();
    uv.ask(paths, &args).map(drop)
}

pub fn set_global(paths: &Paths, uv: &Uv, key: &str) -> Result<()> {
    pin(paths, uv, &["--global"], key)?;
    change(paths, |c| c.env = PathBuf::new())?;
    take_over(paths, uv)
}

/// The environment of conda's that is used everywhere.
pub fn global_env(paths: &Paths) -> Option<PathBuf> {
    let env = config(paths).ok()??.env;
    (!env.as_os_str().is_empty()).then_some(env)
}

/// Uses an environment of conda's everywhere. What uv was told stays for uv.
pub fn set_global_env(paths: &Paths, env: &Path) -> Result<()> {
    change(paths, |c| c.env = env.into())?;
    node::refresh_commands(paths)
}

/// `python.conf` is read, changed and written by several threads.
static CONF: Mutex<()> = Mutex::new(());

/// `None` as long as MServer has nothing to do with Python here.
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

/// Tells the launchers where uv has everything. From then on they answer to `python`, so this is
/// for when the user did something about Python in MServer.
pub fn take_over(paths: &Paths, uv: &Uv) -> Result<()> {
    change(paths, |c| {
        c.uv = uv.exe.clone();
        c.dir = uv.dir.clone();
        c.global = global_file().unwrap_or_default();
    })?;
    node::refresh_commands(paths)
}

/// uv may have moved, or come or gone, since the launchers were told.
pub fn refresh(paths: &Paths, uv: Option<&Uv>) -> Result<()> {
    match uv {
        // With its own uv, MServer has something to offer already.
        Some(uv) if uv.own || config(paths)?.is_some() => take_over(paths, uv),
        _ => node::refresh_commands(paths),
    }
}

pub fn save_language(paths: &Paths) -> Result<()> {
    if config(paths)?.is_some() {
        change(paths, |_| ())?;
    }
    Ok(())
}

pub fn projects(paths: &Paths) -> Result<Vec<Project>> {
    let conf = config(paths)?.unwrap_or_default();
    let list = conf.projects.iter().cloned();
    let env = |dir: &Path| conf.env_for(dir).cloned();
    Ok(list
        .map(|dir| Project {
            spec: choose::from_file(&dir.join(choose::FILE)),
            env: env(&dir),
            requires: choose::requires(&dir.join(choose::PROJECT)).filter(|_| conf.uv.is_file()),
            dir,
        })
        .collect())
}

/// What uv takes for a project by its `pyproject.toml`.
#[derive(Clone, Debug, PartialEq)]
pub struct Pick {
    pub dir: PathBuf,
    pub version: String,
    /// uv's name for it, if uv installed it.
    pub key: Option<String>,
}

/// Those of the projects where nobody chose a version. Takes a moment.
pub fn picks(paths: &Paths, uv: &Uv) -> Vec<Pick> {
    let conf = config(paths).ok().flatten().unwrap_or_default();
    let pick = |dir: &PathBuf| {
        let Wanted::Version(spec, from) = choose::wanted(&conf, dir)? else {
            return None;
        };
        if !choose::is_project(&from) {
            return None;
        }
        let exe = choose::ask(uv.command(paths), &conf, paths.root(), &paths.bin(), &spec, &from)?;
        // uv names the link that it makes for the newest of `3.14`.
        let key = of_uv(&crate::service::real(&exe)).map(|p| p.1);
        let version = match key.as_deref().and_then(Python::parse) {
            Some(p) => p.version,
            None => local::output_of(&exe, &["--version"])?
                .trim()
                .strip_prefix("Python ")?
                .into(),
        };
        let dir = dir.clone();
        Some(Pick { dir, version, key })
    };
    conf.projects.iter().filter_map(pick).collect()
}

/// Shows a folder on the Python page. What its file says stays as it is.
pub fn add_project(paths: &Paths, uv: Option<&Uv>, dir: &Path) -> Result<()> {
    // Forward slashes from a file dialog become the system's own.
    let dir: PathBuf = dir.components().collect();
    change(paths, |c| {
        if !c.projects.iter().any(|p| node::choose::same_dir(p, &dir)) {
            c.projects.push(dir);
        }
    })?;
    match uv {
        Some(uv) => take_over(paths, uv),
        None => node::refresh_commands(paths),
    }
}

/// Writes the version into the project's own file.
pub fn set_project(paths: &Paths, uv: &Uv, dir: &Path, key: &str) -> Result<()> {
    // uv refuses versions that do not suit the project's `requires-python`.
    pin(paths, uv, &["--directory", &dir.to_string_lossy()], key)?;
    set_project_env(paths, dir, None)
}

/// Has a project use an environment of conda's, or none. Its own file stays, for uv.
pub fn set_project_env(paths: &Paths, dir: &Path, env: Option<&Path>) -> Result<()> {
    change(paths, |c| {
        c.envs.retain(|e| !node::choose::same_dir(&e.0, dir));
        c.envs.extend(env.map(|e| (dir.into(), e.into())));
    })?;
    node::refresh_commands(paths)
}

/// Makes the folder one like any other.
pub fn reset_project(paths: &Paths, dir: &Path) -> Result<()> {
    let file = dir.join(choose::FILE);
    match std::fs::remove_file(&file) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).with_context(|| file.display().to_string()),
        _ => set_project_env(paths, dir, None),
    }
}

/// Takes it off the page, with the choice only MServer knows. Its own file stays.
pub fn remove_project(paths: &Paths, dir: &Path) -> Result<()> {
    change(paths, |c| c.projects.retain(|p| !node::choose::same_dir(p, dir)))?;
    set_project_env(paths, dir, None)
}

/// What the user should know before an environment of conda's is deleted.
pub fn env_removal_text(paths: &Paths, env: &conda::Env) -> String {
    let mut text = msg!(
        "删除 conda 环境 {}？里面的 Python 和装过的包会全部删除：\n{}",
        "Delete the conda environment {}? Its Python and all packages in it are deleted:\n{}",
        "Supprimer l'environnement conda {} ? Son Python et tous ses paquets seront supprimés :\n{}",
        env.name,
        env.dir.display()
    );
    let is_it = |e: &Path| node::choose::same_dir(e, &env.dir);
    let everywhere = global_env(paths).filter(|e| is_it(e));
    let everywhere = everywhere.map(|_| msg!("全局版本", "the global version", "version globale"));
    let projects = projects(paths).unwrap_or_default().into_iter();
    let projects = projects.filter(|p| p.env.as_deref().is_some_and(is_it));
    let mut used: Vec<String> = everywhere
        .into_iter()
        .chain(projects.map(|p| p.dir.display().to_string()))
        .collect();
    if let Some(home) = &env.java {
        used.extend(
            crate::java::used_for(paths, home)
                .into_iter()
                .map(|u| format!("Java: {u}")),
        );
    }
    if !used.is_empty() {
        text += "\n\n";
        text += &msg!("它现在用于：", "It is used for:", "Il sert à :");
        text += &format!("\n{}", used.join("\n"));
    }
    text
}

/// Has conda delete an environment. Projects keep their choice, and the launcher says what is wrong
/// there.
pub fn remove_env(paths: &Paths, conda: &conda::Conda, env: &conda::Env) -> Result<()> {
    conda::remove(paths, conda, &env.dir)?;
    if let Some(home) = &env.java {
        crate::java::forget(paths, home)?;
    }
    if global_env(paths).is_some_and(|e| node::choose::same_dir(&e, &env.dir)) {
        change(paths, |c| c.env = PathBuf::new())?;
    }
    node::refresh_commands(paths)
}

/// The Python versions conda can put into a new environment, of each minor version the newest.
pub fn versions_of_conda(paths: &Paths, conda: &conda::Conda) -> Result<Vec<String>> {
    // Not those that end in `cp314t`, which are without the usual lock.
    let list = conda::versions(paths, conda, "python", |build| !build.ends_with('t'))?;
    Ok(newest_of_each(list))
}

fn newest_of_each(mut list: Vec<String>) -> Vec<String> {
    let of = |v: &String| choose::parse_version(v);
    list.retain(|v| of(v).is_some_and(|n| n.1 .0 == choose::FINAL));
    list.sort_by_key(|v| std::cmp::Reverse(of(v)));
    list.dedup_by_key(|v| of(v).map(|n| [n.0[0], n.0[1]]));
    list
}

#[cfg(test)]
mod tests {
    use super::choose::*;
    use super::*;

    /// What uv calls one on this computer.
    fn key(version: &str) -> String {
        let system = if cfg!(windows) { "windows" } else { "macos" };
        format!("cpython-{version}-{system}-{}-none", std::env::consts::ARCH)
    }

    fn put(dir: &Path, key: &str) {
        let exe = if cfg!(windows) { "python.exe" } else { "bin/python3" };
        let exe = dir.join(key).join(exe);
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(exe, "").unwrap();
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mserver-python-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn names_of_pythons() {
        let p = Python::parse("cpython-3.14.2+freethreaded-windows-x86_64-none").unwrap();
        assert_eq!(
            (p.implementation.as_str(), p.version.as_str(), p.variant.as_str()),
            ("cpython", "3.14.2", "freethreaded")
        );
        assert!(!p.usual() && !p.preview());
        assert_eq!(p.request(), p.key);
        let p = Python::parse(&key("3.16.0a3")).unwrap();
        assert!(p.usual() && p.preview());
        assert_eq!(p.request(), "3.16.0a3");
        for no in [
            "cpython-3.14-windows-x86_64-none",
            ".temp",
            "nodejs",
            "a-b-c-d-e",
            "3.1.2",
        ] {
            assert_eq!(Python::parse(no), None, "{no}");
        }
        let exe = PathBuf::from("/uv/python")
            .join(key("3.12.1"))
            .join("bin")
            .join("python3");
        assert_eq!(of_uv(&exe), Some(("/uv/python".into(), key("3.12.1"))));
        assert_eq!(of_uv(Path::new("/usr/local/bin/python3")), None);
    }

    #[test]
    fn versions_that_suit() {
        let dir = scratch("versions");
        let odd = key("3.14.2").replace("3.14.2", "3.14.2+freethreaded");
        for k in [&key("3.9.21"), &key("3.14.2"), &key("3.14.10"), &odd, &key("3.15.0rc1")] {
            put(&dir, k);
        }
        // Being installed, or taken apart.
        std::fs::create_dir_all(dir.join(key("3.13.1"))).unwrap();
        let list = installed(&dir);
        let versions: Vec<&str> = list.iter().map(|p| p.version.as_str()).collect();
        assert_eq!(versions, ["3.15.0rc1", "3.14.10", "3.14.2", "3.14.2", "3.9.21"]);
        assert!(list[2].usual() && !list[3].usual());
        for (spec, want) in [
            ("3", Some("3.14.10")),
            ("3.14", Some("3.14.10")),
            ("3.14.2", Some("3.14.2")),
            ("3.15.0rc1", Some("3.15.0rc1")),
            ("3.15", None),
            ("3.1", None),
            ("3.14.3", None),
            (">=3.9", None),
            ("", None),
        ] {
            assert_eq!(matching(spec, &list).map(|p| p.version.as_str()), want, "{spec}");
        }
        assert_eq!(matching(&odd, &list).unwrap().key, odd);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_cannot_name_a_program() {
        for good in [
            "3.12",
            ">=3.11, <3.14",
            "3.14t",
            "3.14+freethreaded",
            "pypy",
            "pypy@3.11",
            "cp312",
            "python3.12",
            "cpython-3.12.3-windows-x86_64-none",
        ] {
            assert!(is_version(good), "{good}");
        }
        for bad in [
            "",
            "evil",
            "python",
            "./3/python.exe",
            "3.12/../evil",
            "C:\\x",
            "3.12\\x",
            "--help",
            "cpython-evil",
        ] {
            assert!(!is_version(bad), "{bad}");
        }
    }

    #[test]
    fn the_nearest_file_decides() {
        let top = scratch("near");
        let deep = top.join("app/src");
        std::fs::create_dir_all(&deep).unwrap();
        let mut c = Config {
            global: top.join("global"),
            ..Default::default()
        };
        assert_eq!(wanted(&c, &deep), None);
        std::fs::write(&c.global, "3.14.2\n").unwrap();
        assert_eq!(
            wanted(&c, &deep),
            Some(Wanted::Version("3.14.2".into(), c.global.clone()))
        );
        let file = top.join("app").join(FILE);
        std::fs::write(&file, "# pinned\r\n\r\n 3.12 \r\n3.11\r\n").unwrap();
        let by_file = Some(Wanted::Version("3.12".into(), file));
        assert_eq!(wanted(&c, &deep), by_file);

        // An environment of conda's that was chosen in MServer.
        let env = |n: &str| Some(Wanted::Folder(n.into()));
        c.env = "everywhere".into();
        assert_eq!(wanted(&c, &top), env("everywhere"));
        assert_eq!(wanted(&c, &deep), by_file, "a file is nearer");
        c.envs.push((top.join("app"), "for app".into()));
        assert_eq!(wanted(&c, &deep), env("for app"));
        assert_eq!(Config::parse(&c.text()), c);
        // Somebody else's file must not name one.
        std::fs::write(top.join("app/src").join(FILE), format!("{}\n", top.display())).unwrap();
        assert!(matches!(wanted(&c, &deep), Some(Wanted::Version(s, _)) if !is_version(&s)));

        c = Config::default();
        assert_eq!(wanted(&c, &top), None);
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn what_a_project_requires() {
        let top = scratch("requires");
        let file = top.join(PROJECT);
        assert_eq!(requires(&file), None, "no file");
        for (text, want) in [
            (
                "[project]\nname = \"x\"\nrequires-python = \">=3.10,<3.13\"\n",
                Some(">=3.10,<3.13"),
            ),
            (
                "[build-system]\nrequires = []\n\n[project] # x\r\nrequires-python='>=3.9' # y\r\n",
                Some(">=3.9"),
            ),
            (
                "[project]\ndependencies = [\n  \"a[b]\",\n]\nrequires-python = \"~=3.12\"\n",
                Some("~=3.12"),
            ),
            ("[project]\nname = \"x\"\n", None),
            ("[project]\nrequires-python = \"\"\n", None),
            ("[project]\nrequires-python = [\n", None),
            ("[project]\nrequires-python = \"^3.10\"\n", None),
            ("[project]\nrequires-python = \"/x/evil\"\n", None),
            ("[project]\n# requires-python = \">=3.9\"\n", None),
            ("[project]\nname = \"x\"\n[tool.x]\nrequires-python = \">=3.9\"\n", None),
            ("[tool.ruff]\nline-length = 100\n", None),
        ] {
            std::fs::write(&file, text).unwrap();
            assert_eq!(requires(&file).as_deref(), want, "{text}");
        }
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn a_project_decides_where_nobody_chose() {
        let top = scratch("project");
        let app = top.join("work/app");
        let deep = app.join("src");
        std::fs::create_dir_all(&deep).unwrap();
        let file = app.join(PROJECT);
        std::fs::write(&file, "[project]\nrequires-python = \">=3.10,<3.13\"\n").unwrap();
        let mut c = Config {
            uv: top.join("uv"),
            global: top.join("global"),
            env: "everywhere".into(),
            ..Default::default()
        };
        std::fs::write(&c.global, "3.14\n").unwrap();
        let env = |n: &str| Some(Wanted::Folder(n.into()));
        assert_eq!(wanted(&c, &deep), env("everywhere"), "only uv understands it");

        std::fs::write(&c.uv, "").unwrap();
        let by_project = Some(Wanted::Version(">=3.10,<3.13".into(), file));
        assert_eq!(wanted(&c, &deep), by_project);
        assert_eq!(wanted(&c, &top), env("everywhere"));
        // Whether a file above counts, as in a workspace, is up to uv.
        std::fs::write(top.join("work").join(FILE), "3.9\n").unwrap();
        assert_eq!(wanted(&c, &deep), by_project);
        std::fs::remove_file(top.join("work").join(FILE)).unwrap();
        // Somebody chose this one in MServer, also for the folders in it.
        c.envs.push((top.join("work"), "for work".into()));
        assert_eq!(wanted(&c, &deep), env("for work"));
        c.envs.clear();
        let own = app.join(FILE);
        std::fs::write(&own, "3.11\n").unwrap();
        assert_eq!(wanted(&c, &deep), Some(Wanted::Version("3.11".into(), own)));
        std::fs::remove_dir_all(&top).unwrap();
    }

    /// With something in uv's place that writes down what it is asked.
    #[cfg(unix)]
    #[test]
    fn uv_is_asked_about_a_project() {
        use std::os::unix::fs::PermissionsExt;
        let top = scratch("ask");
        let paths = Paths::new(top.join("data"));
        let app = top.join("work/app");
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join(PROJECT), "[project]\nrequires-python = \">=3.10,<3.13\"\n").unwrap();
        put(&top.join("pythons"), &key("3.12.1"));
        // uv answers with the link it makes for the newest of `3.12`.
        let link = top.join("pythons").join(key("3.12"));
        std::os::unix::fs::symlink(key("3.12.1"), &link).unwrap();
        let uv = Uv {
            exe: top.join("uv"),
            version: "1.0.0".into(),
            own: false,
            dir: top.join("pythons"),
        };
        let script = format!(
            "#!/bin/sh\necho \"$PWD $*\" >> '{}'\necho '{}'\n",
            top.join("asked").display(),
            link.join("bin/python3").display()
        );
        std::fs::write(&uv.exe, script).unwrap();
        std::fs::set_permissions(&uv.exe, std::fs::Permissions::from_mode(0o755)).unwrap();
        change(&paths, |c| {
            c.uv = uv.exe.clone();
            c.dir = uv.dir.clone();
            c.projects = vec![app.clone(), top.join("work")];
        })
        .unwrap();
        let asked = || {
            let text = std::fs::read_to_string(top.join("asked")).unwrap_or_default();
            let _ = std::fs::remove_file(top.join("asked"));
            text
        };
        let list = projects(&paths).unwrap();
        assert_eq!(list[0].requires.as_deref(), Some(">=3.10,<3.13"));
        assert_eq!(list[1].requires, None);

        let app_text = app.display().to_string();
        let want = [Pick {
            dir: app.clone(),
            version: "3.12.1".into(),
            key: Some(key("3.12.1")),
        }];
        assert_eq!(picks(&paths, &uv), want);
        let said = asked();
        assert!(said.contains(&format!("--project {app_text}")), "{said}");
        let here = crate::service::real(paths.root());
        assert!(
            said.starts_with(&format!("{} ", here.display())),
            "a version could name a file there: {said}"
        );
        i18n::set("en");
        assert!(removal_text(&paths, &uv, &key("3.12.1")).contains(&app_text));
        asked();

        // uv would run what such a file names.
        for name in [FILE, ".python-versions"] {
            let file = top.join("work").join(name);
            std::fs::write(&file, "# x\n3.12\n/work/evil\n").unwrap();
            assert_eq!(picks(&paths, &uv), want);
            let said = asked();
            assert!(
                !said.contains("--project ") && said.ends_with(" -- >=3.10,<3.13\n"),
                "{name}: {said}"
            );
            std::fs::remove_file(file).unwrap();
        }
        // One of its own comes first, and needs nobody to look for it.
        std::fs::write(app.join(FILE), "3.11\n").unwrap();
        assert_eq!(picks(&paths, &uv), []);
        assert_eq!(asked(), "");
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn commands_follow_what_is_there() {
        let root = scratch("commands");
        let paths = Paths::new(root.join("data"));
        let mut uv = Uv {
            exe: root.join("elsewhere").join("uv"),
            version: "1.0.0".into(),
            own: false,
            dir: root.join("pythons"),
        };
        assert!(config(&paths).unwrap().is_none());
        // Looking at the page alone does not take `python` over.
        refresh(&paths, Some(&uv)).unwrap();
        assert!(config(&paths).unwrap().is_none());

        let project = root.join("my 项目=1");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join(FILE), "3.9\n").unwrap();
        change(&paths, |c| c.projects.push(project.clone())).unwrap();
        let mine = projects(&paths).unwrap();
        assert_eq!((&mine[0].dir, mine[0].spec.as_deref()), (&project, Some("3.9")));

        let tell = |uv: &Uv| {
            change(&paths, |c| {
                c.uv = uv.exe.clone();
                c.dir = uv.dir.clone();
            })
            .unwrap();
            commands(paths.root())
        };
        assert!(tell(&uv).is_empty());
        put(&uv.dir, &key("3.12.1"));
        assert_eq!(tell(&uv), PYTHON);
        uv.exe = paths.type_dir(Kind::Tool).join("uv").join("uv");
        assert_eq!(tell(&uv), PYTHON, "not there");
        std::fs::create_dir_all(uv.exe.parent().unwrap()).unwrap();
        std::fs::write(&uv.exe, "").unwrap();
        assert_eq!(tell(&uv), [&PYTHON[..], &UV[..]].concat());
        assert_eq!(
            Config::parse(&config(&paths).unwrap().unwrap().text()).projects,
            std::slice::from_ref(&project)
        );

        // Without uv, conda's environments can be chosen as well.
        let paths = Paths::new(root.join("other"));
        let env = root.join("envs/x");
        set_global_env(&paths, &env).unwrap();
        assert_eq!(commands(paths.root()), PYTHON);
        add_project(&paths, None, &project).unwrap();
        set_project_env(&paths, &project, Some(&env)).unwrap();
        assert_eq!(projects(&paths).unwrap()[0].env.as_ref(), Some(&env));
        remove_project(&paths, &project).unwrap();
        assert_eq!(config(&paths).unwrap().unwrap().envs, []);
        assert_eq!(global_env(&paths), Some(env));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn versions_for_a_new_environment() {
        let list = ["3.9.23", "3.14.2", "3.14.10", "3.16.0a2", "3.15.0rc1", "3.15.0", "2.7"];
        let list = list.map(String::from).to_vec();
        assert_eq!(newest_of_each(list), ["3.15.0", "3.14.10", "3.9.23"]);
    }

    #[test]
    fn what_uv_says() {
        assert_eq!(parse_uv("uv 0.13.7 (316c827e0 2026-11-03)").as_deref(), Some("0.13.7"));
        assert_eq!(parse_uv("uv 0.7.22\n"), None, "too old");
        assert_eq!(parse_uv("something else"), None);

        let text = r#"[{"key":"cpython-3.13.1-windows-x86_64-none"},{"key":"pypy-3.11.15-windows-x86_64-none"},
            {"key":"cpython-3.14.0-windows-x86_64-none"},{"key":"pyodide-3.13.2-emscripten-wasm32-musl"},{"key":"?"}]"#;
        let list = parse_list(text).unwrap();
        let versions: Vec<&str> = list.iter().map(|p| p.version.as_str()).collect();
        assert_eq!(versions, ["3.14.0", "3.13.1", "3.11.15"]);
        assert!(parse_list("error").is_err());

        i18n::set("en");
        let said = |line: &str| match step(line) {
            Some(Step::Output(t)) => t,
            Some(Step::Extracting) => "extracting".into(),
            _ => String::new(),
        };
        let line = "Downloading cpython-3.13.12-windows-x86_64-none (download) (20.7MiB)";
        assert_eq!(said(line), "Downloading (20.7MiB)…");
        assert_eq!(
            said(" Downloaded cpython-3.13.12-windows-x86_64-none (download)"),
            "extracting"
        );
        assert_eq!(said("Installed Python 3.13.12 in 3.47s"), "");
        assert_eq!(
            complaint("warning: x\nerror: No download\n  Caused by: y\n"),
            "No download\n  Caused by: y"
        );
        assert_eq!(complaint("odd\n"), "odd");
    }
}
