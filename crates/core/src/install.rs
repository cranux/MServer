//! Installing and removing software.

use crate::catalog::{App, Source};
use crate::net::{self, Transfer};
use crate::settings::write_atomic;
use crate::{catalog, memcached, mongodb, mysql, nginx, php, redis, service, sys, taskboard, Paths};
use anyhow::{bail, Context, Result};
use std::collections::VecDeque;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

#[derive(Clone, Debug)]
pub enum Step {
    Downloading(Transfer),
    Extracting,
    Configuring,
    /// A line of output from Homebrew.
    Output(String),
}

/// Published by the vendors next to the files.
const SHA256: &[(&str, &str)] = &[
    (
        "php-7.4.33-nts-Win32-vc15-x64.zip",
        "14ae3250d4447c8ccfc4c45a70d90adfbcd61e728d85f0be56a7ddf8f9c8aace",
    ),
    (
        "php-8.0.30-nts-Win32-vs16-x64.zip",
        "dfb70498ffa2c617f2f655a155564697e3c9cca41709938fd1a5997d1d5b0785",
    ),
    (
        "php-8.1.34-nts-Win32-vs16-x64.zip",
        "9cfe246cb144076c16f5913a3ef88a474c3dd7e60f0f0c8bb95faf68674016cc",
    ),
    (
        "php-8.2.37-nts-Win32-vs16-x64.zip",
        "bd1a97d7330c7d4561a20cd632b8b52241570d63e191015451549062f724d4e7",
    ),
    (
        "php-8.3.38-nts-Win32-vs16-x64.zip",
        "609140c75d5a7af995ab350be3f5a0013940b9c36bfb5d7396ce11c94a50ca03",
    ),
    (
        "php-8.4.29-nts-Win32-vs17-x64.zip",
        "ed349675f2a8d34dd19867285465ee594e24157c4969c1fe7538366892f0eaa6",
    ),
    (
        "php-8.5.14-nts-Win32-vs17-x64.zip",
        "4cebe0d74f4945e2713062466d5d7cd32c50868ea38bc5606fe95360d582d8ae",
    ),
    (
        "Notepad3_7.26.602.1_x64_Portable.zip",
        "4f8d02c5c1d5943cd0495c4322ee2e3d07c4734f15d29e2e24ae6f5fcbc1a9eb",
    ),
    (
        "mongodb-windows-x86_64-7.0.50.zip",
        "7f38e36c17d83b3cdb41298c559c6cff5175ca2e984d3a6618ba4ff0262e9868",
    ),
    (
        "mongodb-windows-x86_64-8.0.40.zip",
        "24f564e8287ffde78bf7504452ca077f81e3f9f80412fac52b278691da9b2720",
    ),
    (
        "mongodb-windows-x86_64-9.0.9.zip",
        "ca8fc7941378a7a18aeffcdf02761b13da0d5affc87972354e42fcdb4463efb8",
    ),
    (
        "mongodb-macos-arm64-7.0.50.tgz",
        "1f1b71e1d8b288de8d854ca38f7a176d1d024dfb1fffe2015e11857232599097",
    ),
    (
        "mongodb-macos-arm64-8.0.40.tgz",
        "fce61aed3543cbd0cf1578130742b2df21d384bc7ceae3a310f2109c716bf015",
    ),
    (
        "mongodb-macos-arm64-9.0.9.tgz",
        "7d56e21e2f1bc5557baac54baeb77ee43886f4201dff68a7f202178b67145a7c",
    ),
    (
        "mongodb-macos-x86_64-7.0.50.tgz",
        "af1eaf8756bff55d56c1b9a3436d3ca8a6065ecc33ad47c9f8d4efddd46a485a",
    ),
    (
        "mongodb-macos-x86_64-8.0.40.tgz",
        "bb835285f84ad9e477c2272e8a33a0772941739a9174f02717047f9f8ea1060b",
    ),
    (
        "mongodb-macos-x86_64-9.0.9.tgz",
        "de77f5502b2b723cc05214af525024f4f965a3637083d34da8f8b2af7b111fb7",
    ),
];

fn file_of(url: &str) -> &str {
    url.rsplit('/').next().unwrap_or(url)
}

pub fn install(paths: &Paths, app: &App, cancel: &AtomicBool, on: &dyn Fn(Step)) -> Result<()> {
    paths.prepare()?;
    match &app.source {
        Source::Urls(urls) => {
            let name = file_of(&urls[0]);
            let file = paths.downloads().join(name);
            let known = SHA256.iter().find(|h| h.0 == name).map(|h| h.1.to_string());
            let sha = match known {
                // What is newest today is not known here, but published beside it.
                None if [catalog::UV, catalog::MICROMAMBA].contains(&app.name.as_str()) => {
                    Some(published_checksum(&urls[0])?)
                }
                known => known,
            };
            net::download(urls, &file, sha.as_deref(), cancel, &|t| on(Step::Downloading(t)))?;
            let r = unpack(paths, app, &file, on);
            let _ = std::fs::remove_file(&file);
            r?;
        }
        Source::Files(folder, files) => {
            let dir = paths.downloads().join(&app.dir);
            let _ = std::fs::remove_dir_all(&dir);
            let r = (|| {
                std::fs::create_dir_all(&dir)?;
                for (name, sha) in *files {
                    let url = format!("{folder}/{name}");
                    net::download(&[url], &dir.join(name), Some(sha), cancel, &|t| {
                        on(Step::Downloading(t))
                    })?;
                }
                put_in_place(&dir, &app.install_dir(paths))
            })();
            let _ = std::fs::remove_dir_all(&dir);
            r?;
        }
        Source::Included => {
            on(Step::Extracting);
            taskboard::unpack(paths, &app.install_dir(paths))?;
        }
        // Here already: it only needs a configuration.
        Source::Brew(_) if app.install_dir(paths).is_dir() => {}
        Source::Brew(formula) => {
            let log = |l: &str| on(Step::Output(l.into()));
            let _turn = brew_turn(cancel, &log)?;
            if let Some((tap, _)) = formula.rsplit_once('/') {
                brew(&["tap", tap], cancel, &log)?;
            }
            let r = brew(&["install", formula], cancel, &log);
            // Homebrew can also fail after the program is there, in one of its last steps.
            if r.is_ok() || app.install_dir(paths).is_dir() {
                write_atomic(&app.brewed_mark(paths), b"")?;
            }
            r?;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(net::cancelled());
    }
    on(Step::Configuring);
    configure(paths, app, false)
}

/// The checksum in the small file next to a download: `<sum>  <name>`.
fn published_checksum(url: &str) -> Result<String> {
    let url = url.trim_end_matches(".exe");
    let text = net::get_text(&format!("{url}.sha256"))?;
    let sum = text.split_whitespace().next().unwrap_or_default();
    if sum.len() != 64 {
        bail!("{url}.sha256: {text}");
    }
    Ok(sum.into())
}

/// Installs from a file the user downloaded; the app is recognised by the file's name.
pub fn install_file(paths: &Paths, file: &Path, on: &dyn Fn(Step)) -> Result<App> {
    paths.prepare()?;
    let name = file
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let app = recognise(&name).with_context(|| {
        msg!(
            "无法识别安装包 {}，请保留官方原始文件名",
            "{} is not recognised; keep the vendor's original file name",
            "{} n'est pas reconnu ; gardez le nom d'origine du fichier",
            name
        )
    })?;
    if app.installed(paths) {
        bail!(msg!(
            "{} 已经安装",
            "{} is already installed",
            "{} est déjà installé",
            app.name
        ));
    }
    unpack(paths, &app, file, on)?;
    on(Step::Configuring);
    configure(paths, &app, false)?;
    Ok(app)
}

/// `mysql-8.4.8-winx64.zip` is MySQL-8.4: the product, then a version in the same series.
fn recognise(file: &str) -> Option<App> {
    recognise_in(catalog::all(), file)
}

fn recognise_in(list: Vec<App>, file: &str) -> Option<App> {
    let f = file.to_ascii_lowercase();
    list.into_iter()
        .filter(|a| matches!(a.source, Source::Urls(_)))
        .find(|a| {
            let product = a.name.split('-').next().unwrap_or("").to_ascii_lowercase();
            let Some(rest) = f.strip_prefix(&product) else {
                return false;
            };
            if a.series.is_empty() {
                return true;
            }
            let digits = rest
                .find(|c: char| c.is_ascii_digit())
                .map(|i| &rest[i..])
                .unwrap_or("");
            // `Redis-x64-5.0.14.1.zip` puts the architecture first.
            [digits, digits.split_once('-').map_or("", |x| x.1)]
                .iter()
                .any(|d| d.strip_prefix(a.series.as_str()).is_some_and(|r| r.starts_with('.')))
        })
}

fn unpack(paths: &Paths, app: &App, file: &Path, on: &dyn Fn(Step)) -> Result<()> {
    on(Step::Extracting);
    let dir = app.install_dir(paths);
    unpack_to(file, &dir)?;
    if app.name == catalog::MICROMAMBA {
        // The name it is published under tells the systems apart.
        let program = dir.join(crate::node::choose::exe_name(catalog::MICROMAMBA));
        std::fs::rename(dir.join(file.file_name().context("file name")?), &program)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

/// Unpacks an archive, or copies a single file, into a folder it replaces.
pub(crate) fn unpack_to(file: &Path, dest: &Path) -> Result<()> {
    let mut tmp = dest.as_os_str().to_owned();
    tmp.push(".new");
    let tmp = PathBuf::from(tmp);
    let _ = std::fs::remove_dir_all(&tmp);
    let r = (|| {
        std::fs::create_dir_all(&tmp)?;
        let name = file.to_string_lossy().to_ascii_lowercase();
        if name.ends_with(".zip") {
            extract_zip(file, &tmp)?;
        } else if name.contains(".tar") || name.ends_with(".tgz") {
            // Both systems ship a tar that reads gzip and xz.
            let out = sys::command("tar")
                .arg("-xf")
                .arg(file)
                .arg("-C")
                .arg(&tmp)
                .output()
                .context("tar")?;
            if !out.status.success() {
                bail!("tar: {}", String::from_utf8_lossy(&out.stderr).trim());
            }
        } else {
            std::fs::copy(file, tmp.join(file.file_name().context("file name")?))?;
        }
        let from = single_folder(&tmp)?.unwrap_or_else(|| tmp.clone());
        put_in_place(&from, dest)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r.with_context(|| msg!("解压失败", "Unpacking failed", "Échec de l'extraction"))
}

/// Moves a complete folder to where another version of it may be.
fn put_in_place(from: &Path, dest: &Path) -> Result<()> {
    if dest.exists() {
        std::fs::remove_dir_all(dest).with_context(|| dest.display().to_string())?;
    }
    move_dir(from, dest)
}

/// Virus scanners briefly hold on to files that were just written.
fn move_dir(from: &Path, to: &Path) -> Result<()> {
    let mut tries = 0;
    loop {
        match std::fs::rename(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if tries >= 25 => return Err(e).with_context(|| to.display().to_string()),
            Err(_) => tries += 1,
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

/// Most archives wrap everything in one versioned folder.
fn single_folder(dir: &Path) -> Result<Option<PathBuf>> {
    let list: Vec<_> = std::fs::read_dir(dir)?.collect::<std::io::Result<_>>()?;
    Ok(match list.as_slice() {
        [one] if one.file_type()?.is_dir() => Some(one.path()),
        _ => None,
    })
}

fn extract_zip(file: &Path, dest: &Path) -> Result<()> {
    let mut z = zip::ZipArchive::new(BufReader::new(std::fs::File::open(file)?))?;
    for i in 0..z.len() {
        let mut e = z.by_index(i)?;
        // Names that climb out of the target are refused.
        let rel = e
            .enclosed_name()
            .with_context(|| format!("unsafe path in archive: {}", e.name()))?;
        // Debug symbols are most of MySQL's archive and useless here.
        if rel.extension().is_some_and(|x| x.eq_ignore_ascii_case("pdb")) {
            continue;
        }
        let path = dest.join(rel);
        if e.is_dir() {
            std::fs::create_dir_all(&path)?;
            continue;
        }
        if let Some(p) = path.parent() {
            std::fs::create_dir_all(p)?;
        }
        let mut out = std::fs::File::create(&path).with_context(|| path.display().to_string())?;
        std::io::copy(&mut e, &mut out)?;
        #[cfg(unix)]
        if let Some(mode) = e.unix_mode() {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode))?;
        }
    }
    Ok(())
}

/// Nginx and PHP both touch the default website, and may be installed at the same time.
static SITES: Mutex<()> = Mutex::new(());

/// Writes the configuration a freshly installed app needs. `force` resets existing files.
pub fn configure(paths: &Paths, app: &App, force: bool) -> Result<()> {
    let _guard = (!app.is_mysql()).then(|| SITES.lock().unwrap_or_else(|e| e.into_inner()));
    // Gone first, because the default website only gets a PHP that counts as installed.
    let detached = std::fs::remove_file(app.detached_mark(paths)).is_ok();
    let r = if app.is_nginx() {
        nginx::configure(paths, &app.install_dir(paths), force)
    } else if app.is_php() {
        php::configure(paths, app, force).and_then(|_| nginx::fill_default_php(paths))
    } else if app.is_mysql() {
        mysql::configure(paths, app, force)
    } else if app.is_redis() {
        redis::configure(paths, app, force)
    } else if app.is_mongodb() {
        mongodb::configure(paths, app, force)
    } else if app.is_memcached() {
        memcached::configure(paths, app, force)
    } else {
        Ok(())
    };
    if r.is_err() && detached {
        let _ = detach(paths, app);
    }
    r.with_context(|| {
        msg!(
            "{} 配置失败",
            "Setting up {} failed",
            "Échec de la configuration de {}",
            app.name
        )
    })
}

/// Resets the configuration of everything installed; websites and databases are kept.
pub fn configure_all(paths: &Paths) -> Result<()> {
    paths.prepare()?;
    for app in catalog::all().iter().filter(|a| a.installed(paths)) {
        configure(paths, app, true)?;
    }
    Ok(())
}

/// Homebrew software that was here before MServer is not MServer's to remove.
pub fn keeps_program(paths: &Paths, app: &App) -> bool {
    matches!(app.source, Source::Brew(_)) && !app.brewed_mark(paths).exists()
}

/// Stops using software without touching it or its configuration.
fn detach(paths: &Paths, app: &App) -> Result<()> {
    write_atomic(&app.detached_mark(paths), b"")
}

/// Removes the program; its configuration and databases stay for a later reinstall.
pub fn uninstall(paths: &Paths, app: &App, log: &dyn Fn(&str)) -> Result<()> {
    let never = AtomicBool::new(false);
    // First of all, so that a server keeps running while this waits.
    let _turn = match &app.source {
        Source::Brew(_) if !keeps_program(paths, app) => Some(brew_turn(&never, log)?),
        _ => None,
    };
    if let Some(s) = app.service(paths) {
        service::stop(&s)?;
    }
    match &app.source {
        Source::Brew(_) if keeps_program(paths, app) => detach(paths, app)?,
        Source::Brew(f) => {
            brew(&["uninstall", f], &never, &|_| ())?;
            let _ = std::fs::remove_file(app.brewed_mark(paths));
        }
        Source::Urls(_) | Source::Files(..) | Source::Included => {
            let dir = app.install_dir(paths);
            if dir.is_dir() {
                std::fs::remove_dir_all(&dir).with_context(|| {
                    msg!(
                        "无法删除 {}，请关闭占用它的程序后重试",
                        "Cannot delete {}; close the programs using it and try again",
                        "Impossible de supprimer {} ; fermez les programmes qui l'utilisent",
                        dir.display()
                    )
                })?;
            }
        }
    }
    Ok(())
}

/// Those who want to change Homebrew's software, in the order they came; the first one may.
static TURNS: Mutex<(u64, VecDeque<u64>)> = Mutex::new((0, VecDeque::new()));

fn turns() -> MutexGuard<'static, (u64, VecDeque<u64>)> {
    TURNS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The right to change Homebrew's software, until this is dropped.
#[must_use]
#[derive(Debug)]
pub struct Turn(u64);

impl Drop for Turn {
    fn drop(&mut self) {
        turns().1.retain(|t| *t != self.0);
    }
}

/// Waits until nobody else in MServer changes Homebrew's software. Homebrew itself does not wait:
/// of two installations that need the same library, one fails.
pub fn brew_turn(cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<Turn> {
    let turn = {
        let mut t = turns();
        t.0 += 1;
        let id = t.0;
        t.1.push_back(id);
        Turn(id)
    };
    let mut waited = false;
    while turns().1.front() != Some(&turn.0) {
        if cancel.load(Ordering::Relaxed) {
            return Err(net::cancelled());
        }
        if !waited {
            waited = true;
            log(&msg!(
                "排队中，等待其他 Homebrew 操作完成…",
                "Waiting for Homebrew to finish something else…",
                "En attente d'une autre opération de Homebrew…"
            ));
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    if waited {
        log(&msg!("处理中…", "Working…", "En cours…"));
    }
    Ok(turn)
}

fn brew_command() -> std::process::Command {
    let exe = sys::brew_prefix().join("bin/brew");
    // The Intel version of MServer on a Mac with Apple silicon: translated, Homebrew would
    // download a second Ruby for itself first.
    let mut c = if cfg!(target_arch = "x86_64") && exe.starts_with("/opt/homebrew") {
        let mut c = sys::command("/usr/bin/arch");
        c.arg("-arm64").arg(&exe);
        c
    } else {
        sys::command(&exe)
    };
    c.env("HOMEBREW_NO_AUTO_UPDATE", "1")
        .env("HOMEBREW_NO_ENV_HINTS", "1")
        .env("HOMEBREW_NO_COLOR", "1");
    c
}

/// Runs Homebrew. What installs, upgrades or removes software needs a [`brew_turn`] first.
pub fn brew(args: &[&str], cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<()> {
    let exe = sys::brew_prefix().join("bin/brew");
    if !exe.exists() {
        bail!(msg!(
            "未安装 Homebrew，请先按 https://brew.sh 的说明安装",
            "Homebrew is not installed; follow https://brew.sh first",
            "Homebrew n'est pas installé ; suivez d'abord https://brew.sh"
        ));
    }
    let mut c = brew_command();
    c.args(args).env("NONINTERACTIVE", "1");
    let Some(last) = run(c, cancel, log)? else {
        return Ok(());
    };
    if cancel.load(Ordering::Relaxed) {
        return Err(net::cancelled());
    }
    let from = last.len().saturating_sub(8);
    bail!("brew {}\n{}", args.join(" "), last[from..].join("\n"))
}

/// Hands on what a program writes to its error output, and returns it if the program failed.
fn run(mut c: std::process::Command, cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<Option<Vec<String>>> {
    if cancel.load(Ordering::Relaxed) {
        return Err(net::cancelled());
    }
    sys::own_group(&mut c);
    let mut child = c
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let pid = child.id();
    let output = BufReader::new(child.stderr.take().unwrap());
    let ended = AtomicBool::new(false);
    let mut last = vec![];
    std::thread::scope(|s| {
        // It may write nothing for minutes, so cancelling cannot wait for the next line.
        s.spawn(|| interrupt_when(cancel, &ended, pid));
        for line in output.lines().map_while(Result::ok) {
            log(&line);
            last.push(line);
        }
        ended.store(true, Ordering::Relaxed);
    });
    Ok((!child.wait()?.success()).then_some(last))
}

/// Like Ctrl+C in a terminal: Homebrew stops its downloads, tidies up and ends. The next one in
/// the queue relies on that, so it is only killed if it does not answer.
fn interrupt_when(cancel: &AtomicBool, ended: &AtomicBool, pid: u32) {
    let mut asked: Option<Instant> = None;
    while !ended.load(Ordering::Relaxed) {
        match asked {
            None if cancel.load(Ordering::Relaxed) => {
                sys::interrupt_group(pid);
                asked = Some(Instant::now());
            }
            Some(t) if t.elapsed() > Duration::from_secs(30) => return sys::kill_group(pid),
            _ => {}
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// What a question to Homebrew answers.
pub fn brew_output(args: &[&str]) -> Result<String> {
    let out = brew_command()
        .args(args)
        .stdin(Stdio::null())
        .output()
        .context("brew")?;
    if !out.status.success() {
        bail!(
            "brew {}\n{}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_official_file_names() {
        let name = |f: &str| recognise_in(catalog::windows(), f).map(|a| a.name);
        assert_eq!(name("php-8.4.30-nts-Win32-vs17-x64.zip").as_deref(), Some("PHP-8.4"));
        assert_eq!(name("nginx-1.31.0.zip").as_deref(), Some("Nginx"));
        assert_eq!(name("mysql-5.7.44-winx64.zip").as_deref(), Some("MySQL-5.7"));
        assert_eq!(name("Redis-x64-5.0.14.1.zip").as_deref(), Some("Redis-5.0"));
        assert_eq!(
            name("Redis-8.12.2-Windows-x64-msys2.zip").as_deref(),
            Some("Redis-8.12")
        );

        let name = |f: &str| recognise_in(catalog::macos(true, 15), f).map(|a| a.name);
        assert_eq!(name("mysql-8.0.44-macos15-arm64.tar.gz").as_deref(), Some("MySQL-8.0"));
        assert_eq!(name("mysql-8.4.8-macos15-x86_64.tar.gz").as_deref(), Some("MySQL-8.4"));
        assert_eq!(name("mongodb-macos-arm64-8.0.41.tgz").as_deref(), Some("MongoDB-8.0"));
        assert_eq!(name("composer.phar").as_deref(), Some("Composer"));
        assert_eq!(name("uv-aarch64-apple-darwin.tar.gz").as_deref(), Some("uv"));
        assert_eq!(name("nginx-1.31.0.tar.gz"), None, "comes from Homebrew");

        for list in [catalog::windows(), catalog::macos(true, 15), catalog::macos(false, 13)] {
            for a in &list {
                if let Source::Urls(u) = &a.source {
                    let got = recognise_in(list.clone(), file_of(&u[0]));
                    assert_eq!(got.map(|g| g.name).as_ref(), Some(&a.name));
                }
            }
        }
        assert_eq!(recognise("php-9.9.1.zip").map(|a| a.name), None);
        assert_eq!(recognise("setup.exe").map(|a| a.name), None);
        assert_eq!(
            recognise("mongodb-windows-x86_64-enterprise-8.0.40.zip").map(|a| a.name),
            None
        );
    }

    #[test]
    fn homebrew_software_is_changed_one_at_a_time() {
        let go = AtomicBool::new(false);
        let first = brew_turn(&go, &|_| panic!("nothing to wait for")).unwrap();
        let order = Mutex::new(vec![]);
        std::thread::scope(|s| {
            let wait_for = |n: usize| {
                while turns().1.len() != n {
                    std::thread::sleep(Duration::from_millis(5));
                }
            };
            for i in 0..3 {
                let (order, go) = (&order, &go);
                s.spawn(move || {
                    let _turn = brew_turn(go, &|_| ()).unwrap();
                    order.lock().unwrap().push(i);
                });
                wait_for(i + 2);
            }
            // Giving up neither needs the first one to end, nor holds up those behind.
            let told = AtomicBool::new(false);
            let r = brew_turn(&AtomicBool::new(true), &|_| told.store(true, Ordering::Relaxed));
            assert!(r.is_err() && !told.load(Ordering::Relaxed));
            assert!(order.lock().unwrap().is_empty());
            drop(first);
        });
        assert_eq!(*order.lock().unwrap(), [0, 1, 2]);
        assert!(turns().1.is_empty());
    }

    /// The program is quiet, and what it started would go on without it.
    #[cfg(unix)]
    #[test]
    fn cancelling_ends_a_quiet_program_and_what_it_started() {
        let sh = |script: &str| {
            let mut c = sys::command("/bin/sh");
            c.args(["-c", script]);
            c
        };
        let cancel = AtomicBool::new(false);
        assert_eq!(run(sh("echo a >&2"), &cancel, &|_| ()).unwrap(), None);
        let failed = run(sh("echo a >&2; echo b >&2; exit 3"), &cancel, &|_| ()).unwrap();
        assert_eq!(failed.unwrap(), ["a", "b"]);

        let start = Instant::now();
        let r = run(
            sh("trap 'echo tidy >&2; exit 130' INT; echo ready >&2; sleep 60; echo late >&2"),
            &cancel,
            &|_| cancel.store(true, Ordering::Relaxed),
        );
        assert_eq!(r.unwrap().unwrap(), ["ready", "tidy"]);
        assert!(start.elapsed() < Duration::from_secs(20));
        assert!(
            run(sh("exit 0"), &cancel, &|_| ()).is_err(),
            "cancelled before it began"
        );
    }

    /// Nothing here may start, stop or remove what this computer really has.
    #[test]
    fn homebrew_software_is_taken_over_and_let_go() {
        let p = Paths::new(std::env::temp_dir().join(format!("mserver-brew-{}", std::process::id())));
        let list = catalog::macos(true, 15);
        let app = |name: &str| list.iter().find(|a| a.name == name).unwrap();
        let redis = app("Redis");
        assert!(!redis.set_up(&p), "only Homebrew knows it");
        configure(&p, redis, false).unwrap();
        assert!(redis.set_up(&p) && keeps_program(&p, redis));

        let conf = redis.etc_dir(&p).join("redis.conf");
        std::fs::write(&conf, "port 6400\n").unwrap();
        detach(&p, redis).unwrap();
        assert!(!redis.set_up(&p));
        configure(&p, redis, false).unwrap();
        assert!(redis.set_up(&p));
        assert_eq!(std::fs::read_to_string(&conf).unwrap(), "port 6400\n");

        write_atomic(&redis.brewed_mark(&p), b"").unwrap();
        assert!(!keeps_program(&p, redis), "MServer had it installed");

        for (name, conf) in [
            ("Memcached", p.etc().join("memcached/memcached.conf")),
            ("Nginx", p.nginx_conf().join("nginx.conf")),
            ("PHP-8.4", p.etc().join("php-8.4/php.ini")),
        ] {
            assert!(!app(name).set_up(&p));
            write_atomic(&conf, b"").unwrap();
            assert!(app(name).set_up(&p), "{name}");
        }
        std::fs::remove_dir_all(p.root()).unwrap();
    }
}
