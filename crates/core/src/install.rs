//! Installing and removing software.

use crate::catalog::{App, Source};
use crate::net::{self, Transfer};
use crate::settings::write_atomic;
use crate::{catalog, mysql, nginx, php, redis, service, sys, Paths};
use anyhow::{bail, Context, Result};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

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
            let sha = SHA256.iter().find(|h| h.0 == name).map(|h| h.1);
            net::download(urls, &file, sha, cancel, &|t| on(Step::Downloading(t)))?;
            let r = unpack(paths, app, &file, on);
            let _ = std::fs::remove_file(&file);
            r?;
        }
        // Here already: it only needs a configuration.
        Source::Brew(_) if app.install_dir(paths).is_dir() => {}
        Source::Brew(formula) => {
            let log = |l: &str| on(Step::Output(l.into()));
            if let Some((tap, _)) = formula.rsplit_once('/') {
                brew(&["tap", tap], cancel, &log)?;
            }
            brew(&["install", formula], cancel, &log)?;
            write_atomic(&app.brewed_mark(paths), b"")?;
        }
    }
    if cancel.load(Ordering::Relaxed) {
        return Err(net::cancelled());
    }
    on(Step::Configuring);
    configure(paths, app, false)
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
    unpack_to(file, &app.install_dir(paths))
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
        if dest.exists() {
            std::fs::remove_dir_all(dest).with_context(|| dest.display().to_string())?;
        }
        move_dir(&from, dest)
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    r.with_context(|| msg!("解压失败", "Unpacking failed", "Échec de l'extraction"))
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
pub fn uninstall(paths: &Paths, app: &App) -> Result<()> {
    if let Some(s) = app.service(paths) {
        service::stop(&s)?;
    }
    match &app.source {
        Source::Brew(_) if keeps_program(paths, app) => detach(paths, app)?,
        Source::Brew(f) => {
            brew(&["uninstall", f], &AtomicBool::new(false), &|_| ())?;
            let _ = std::fs::remove_file(app.brewed_mark(paths));
        }
        Source::Urls(_) => {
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

pub fn brew(args: &[&str], cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<()> {
    let exe = sys::brew_prefix().join("bin/brew");
    if !exe.exists() {
        bail!(msg!(
            "未安装 Homebrew，请先按 https://brew.sh 的说明安装",
            "Homebrew is not installed; follow https://brew.sh first",
            "Homebrew n'est pas installé ; suivez d'abord https://brew.sh"
        ));
    }
    let mut child = brew_command()
        .args(args)
        .env("NONINTERACTIVE", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut last = vec![];
    for line in BufReader::new(child.stderr.take().unwrap())
        .lines()
        .map_while(Result::ok)
    {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(net::cancelled());
        }
        log(&line);
        last.push(line);
    }
    if !child.wait()?.success() {
        let from = last.len().saturating_sub(8);
        bail!("brew {}\n{}", args.join(" "), last[from..].join("\n"));
    }
    Ok(())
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
        assert_eq!(name("composer.phar").as_deref(), Some("Composer"));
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
