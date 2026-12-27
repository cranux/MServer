//! PHP settings and extensions.

use crate::catalog::{self, parse_series, App};
use crate::paths::slash;
use crate::settings::write_atomic;
use crate::{net, sys, Paths};
use anyhow::{bail, Context, Result};
use regex_lite::Regex;
use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

fn app(series: &str) -> Result<App> {
    catalog::find(&format!("PHP-{series}")).with_context(|| format!("PHP-{series}"))
}

pub fn ini_path(paths: &Paths, series: &str) -> PathBuf {
    paths.etc().join(format!("php-{series}")).join("php.ini")
}

pub fn exe(paths: &Paths, series: &str) -> Result<PathBuf> {
    Ok(app(series)?
        .install_dir(paths)
        .join(if cfg!(windows) { "php.exe" } else { "bin/php" }))
}

/// Sets a directive in place, taking over the commented-out default when there is one.
pub fn set_ini(text: &str, key: &str, value: &str) -> String {
    let line = format!("{key} = {value}");
    let k = regex_lite::escape(key);
    for pattern in [
        format!(r"(?m)^[ \t]*{k}[ \t]*=.*?(\r?)$"),
        format!(r"(?m)^;[ \t]*{k}[ \t]*=.*?(\r?)$"),
    ] {
        let re = Regex::new(&pattern).unwrap();
        if let Some(m) = re.captures(text) {
            let (all, cr) = (m.get(0).unwrap(), m.get(1).map_or("", |c| c.as_str()));
            return format!("{}{line}{cr}{}", &text[..all.start()], &text[all.end()..]);
        }
    }
    let sep = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{text}{sep}{line}\n")
}

fn extension_line(series: &str, ext: &str, zend: bool) -> String {
    // Bare names are understood since 7.2.
    let old = parse_series(series).is_some_and(|v| v < (7, 2));
    let name = match (old, cfg!(windows)) {
        (false, _) => ext.to_string(),
        (true, true) => format!("php_{ext}.dll"),
        (true, false) => format!("{ext}.so"),
    };
    format!("{}={name}", if zend { "zend_extension" } else { "extension" })
}

/// Turns an extension on, once, reusing its commented-out line when there is one.
pub fn enable_ext(text: &str, series: &str, ext: &str, zend: bool) -> String {
    let key = if zend { "zend_extension" } else { "extension" };
    let e = regex_lite::escape(ext);
    let line = |comment: &str| {
        Regex::new(&format!(
            r"(?m)^{comment}[ \t]*{key}[ \t]*=[ \t]*(?:php_)?{e}(?:\.dll|\.so)?[ \t]*(\r?)$"
        ))
        .unwrap()
    };
    if line("").is_match(text) {
        return text.into();
    }
    let new = extension_line(series, ext, zend);
    if let Some(m) = line(";").captures(text) {
        let (all, cr) = (m.get(0).unwrap(), m.get(1).map_or("", |c| c.as_str()));
        return format!("{}{new}{cr}{}", &text[..all.start()], &text[all.end()..]);
    }
    let sep = if text.is_empty() || text.ends_with('\n') {
        ""
    } else {
        "\n"
    };
    format!("{text}{sep}{new}\n")
}

pub fn configure(paths: &Paths, app: &App, force: bool) -> Result<()> {
    let series = &app.series;
    let dir = app.install_dir(paths);
    let ini = ini_path(paths, series);
    if force || !ini.exists() {
        let shipped = if cfg!(windows) {
            dir.join("php.ini-development")
        } else {
            sys::brew_prefix().join(format!("etc/php/{series}/php.ini"))
        };
        let raw = std::fs::read(&shipped).with_context(|| shipped.display().to_string())?;
        let mut t = String::from_utf8_lossy(&raw).into_owned();
        let tmp = format!("\"{}\"", slash(paths.temp().join("php")));
        for (k, v) in [
            ("max_execution_time", "300"),
            ("memory_limit", "512M"),
            ("post_max_size", "256M"),
            ("upload_max_filesize", "200M"),
            ("date.timezone", "Asia/Shanghai"),
            ("upload_tmp_dir", &tmp),
            ("session.save_path", &tmp),
        ] {
            t = set_ini(&t, k, v);
        }
        if cfg!(windows) {
            let ext = dir.join("ext");
            t = set_ini(&t, "extension_dir", &format!("\"{}\"", slash(&ext)));
            for e in [
                "bz2",
                "curl",
                "fileinfo",
                "gd",
                "gd2",
                "intl",
                "mbstring",
                "exif",
                "mysqli",
                "openssl",
                "pdo_mysql",
                "pdo_sqlite",
                "sqlite3",
                "soap",
                "sockets",
                "sodium",
                "zip",
            ] {
                // What exists differs between versions, and some are built in.
                if ext.join(format!("php_{e}.dll")).exists() {
                    t = enable_ext(&t, series, e, false);
                }
            }
        }
        write_atomic(&ini, t.as_bytes())?;
    }
    if !cfg!(windows) {
        let fpm = ini.with_file_name("php-fpm.conf");
        if force || !fpm.exists() {
            write_atomic(&fpm, fpm_conf(paths, series).as_bytes())?;
        }
    }
    Ok(())
}

fn fpm_conf(paths: &Paths, series: &str) -> String {
    let logs = slash(paths.logs());
    let port = catalog::php_port(series).unwrap_or(9000);
    format!(
        "[global]\npid = {logs}/php-fpm-{series}.pid\nerror_log = {logs}/php-fpm-{series}.log\n\n\
         [www]\nlisten = 127.0.0.1:{port}\npm = ondemand\npm.max_children = 8\npm.process_idle_timeout = 60s\n"
    )
}

// ---- extensions ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ext {
    pub name: &'static str,
    pub zend: bool,
}

const fn ext(name: &'static str, zend: bool) -> Ext {
    Ext { name, zend }
}

impl Ext {
    /// What Homebrew calls it: one of them goes by another name there.
    pub fn brew_formula(&self, series: &str) -> String {
        let name = match self.name {
            "redis" => "phpredis",
            n => n,
        };
        format!("shivammathur/extensions/{name}@{series}")
    }
}

pub fn extensions() -> &'static [Ext] {
    if cfg!(windows) {
        const {
            &[
                ext("redis", false),
                ext("xdebug", true),
                ext("mongodb", false),
                ext("memcache", false),
                ext("memcached", false),
                ext("apcu", false),
                ext("xlswriter", false),
                ext("swoole", false),
            ]
        }
    } else {
        const {
            &[
                ext("redis", false),
                ext("xdebug", true),
                ext("mongodb", false),
                ext("memcache", false),
                ext("memcached", false),
                ext("apcu", false),
                ext("swoole", false),
                ext("imagick", false),
            ]
        }
    }
}

pub fn ext_dir(paths: &Paths, series: &str) -> Result<PathBuf> {
    let dir = app(series)?.install_dir(paths);
    Ok(if cfg!(windows) {
        dir.join("ext")
    } else {
        sys::brew_prefix().join(format!("etc/php/{series}/conf.d"))
    })
}

pub fn ext_installed(paths: &Paths, series: &str, e: &Ext) -> bool {
    let Ok(dir) = ext_dir(paths, series) else { return false };
    if cfg!(windows) {
        return dir.join(format!("php_{}.dll", e.name)).exists();
    }
    // Homebrew's extensions switch themselves on with `20-redis.ini`.
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .any(|f| f.file_name().to_string_lossy().ends_with(&format!("-{}.ini", e.name)))
}

pub fn install_ext(paths: &Paths, series: &str, e: &Ext, cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<()> {
    if !cfg!(windows) {
        let _turn = crate::install::brew_turn(cancel, log)?;
        crate::install::brew(&["tap", "shivammathur/extensions"], cancel, log)?;
        return crate::install::brew(&["install", &e.brew_formula(series)], cancel, log);
    }
    log(&msg!(
        "正在查找可用版本…",
        "Looking for a matching version…",
        "Recherche d'une version adaptée…"
    ));
    let url = find_ext(e.name, series)?;
    log(&url);
    let zip = paths.downloads().join(format!("php_{}-{series}.zip", e.name));
    std::fs::create_dir_all(paths.downloads())?;
    net::download(&[url], &zip, None, cancel, &|_| ())?;
    let dll = format!("php_{}.dll", e.name);
    let r = (|| {
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip)?)?;
        // Windows looks for these beside php.exe. The ones PHP came with stay as they are.
        let program = app(series)?.install_dir(paths);
        let libraries: Vec<String> = z.file_names().filter(|n| is_library(n)).map(Into::into).collect();
        for name in libraries.iter().filter(|n| !program.join(n).exists()) {
            write_atomic(&program.join(name), &unzip(&mut z, name)?)?;
        }
        write_atomic(&ext_dir(paths, series)?.join(&dll), &unzip(&mut z, &dll)?)
    })();
    let _ = std::fs::remove_file(&zip);
    r?;
    let ini = ini_path(paths, series);
    let text = String::from_utf8_lossy(&std::fs::read(&ini)?).into_owned();
    write_atomic(&ini, enable_ext(&text, series, e.name, e.zend).as_bytes())
}

/// Whether a file in an extension's archive is a library the extension needs: Swoole brings one.
fn is_library(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    n.ends_with(".dll") && !n.starts_with("php_") && !n.contains(['/', '\\', ':'])
}

fn unzip(z: &mut zip::ZipArchive<std::fs::File>, name: &str) -> Result<Vec<u8>> {
    let mut data = vec![];
    z.by_name(name)
        .with_context(|| name.to_string())?
        .read_to_end(&mut data)?;
    Ok(data)
}

const PECL: &str = "https://downloads.php.net/~windows/pecl/releases";

/// The newest stable release that has a build for this PHP.
fn find_ext(name: &str, series: &str) -> Result<String> {
    let cc = catalog::php_compiler(series)
        .context("PHP version")?
        .to_ascii_lowercase();
    let versions = stable_versions(&net::get_text(&format!("{PECL}/{name}/"))?);
    for some in versions.chunks(6) {
        let found = std::thread::scope(|s| {
            let jobs: Vec<_> = some
                .iter()
                .map(|v| {
                    let file = format!("php_{name}-{v}-{series}-nts-{cc}-x64.zip");
                    s.spawn(move || {
                        let dir = format!("{PECL}/{name}/{v}/");
                        let list = net::get_text(&dir).ok()?.to_ascii_lowercase();
                        list.contains(&format!("\"{file}\"")).then(|| dir + &file)
                    })
                })
                .collect();
            jobs.into_iter()
                .filter_map(|j| j.join().ok().flatten())
                .collect::<Vec<_>>()
        });
        if let Some(url) = found.into_iter().next() {
            return Ok(url);
        }
    }
    bail!(msg!(
        "没有找到适用于 PHP-{} 的 {} 扩展",
        "There is no build of {1} for PHP-{0}",
        "Aucune version de {1} pour PHP-{0}",
        series,
        name
    ))
}

/// Version directories in an index page, newest first, without betas and release candidates.
fn stable_versions(html: &str) -> Vec<String> {
    let re = Regex::new(r#"href="(\d+(?:\.\d+)+)/""#).unwrap();
    let mut v: Vec<(Vec<u32>, String)> = re
        .captures_iter(html)
        .map(|c| {
            (
                c[1].split('.').filter_map(|n| n.parse().ok()).collect(),
                c[1].to_string(),
            )
        })
        .collect();
    v.sort_by(|a, b| b.0.cmp(&a.0));
    v.dedup();
    v.into_iter().map(|x| x.1).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ini_directives() {
        let t =
            "; memory_limit = x is explained here\r\n;memory_limit = 1\r\nmemory_limit = 128M\r\n;date.timezone =\r\n";
        let t = set_ini(t, "memory_limit", "512M");
        assert!(t.contains("\r\nmemory_limit = 512M\r\n") && t.contains(";memory_limit = 1\r\n"));
        let t = set_ini(&t, "date.timezone", "UTC");
        assert!(t.ends_with("\r\ndate.timezone = UTC\r\n"));
        assert!(set_ini("a=1", "b", "2") == "a=1\nb = 2\n");
    }

    #[test]
    fn extensions_are_enabled_once() {
        let t = ";extension=mysqli\n;extension=pdo_mysql\n";
        let t = enable_ext(t, "8.4", "mysqli", false);
        assert_eq!(t, "extension=mysqli\n;extension=pdo_mysql\n");
        assert_eq!(enable_ext(&t, "8.4", "mysqli", false), t);
        assert_eq!(enable_ext("", "8.4", "xdebug", true), "zend_extension=xdebug\n");
        if cfg!(windows) {
            assert_eq!(
                enable_ext(";extension=php_curl.dll\r\n", "5.6", "curl", false),
                "extension=php_curl.dll\r\n"
            );
        }
    }

    #[test]
    fn homebrew_names_of_extensions() {
        for (name, formula) in [
            ("redis", "shivammathur/extensions/phpredis@8.4"),
            ("xdebug", "shivammathur/extensions/xdebug@8.4"),
            ("mongodb", "shivammathur/extensions/mongodb@8.4"),
            ("memcache", "shivammathur/extensions/memcache@8.4"),
            ("memcached", "shivammathur/extensions/memcached@8.4"),
            ("apcu", "shivammathur/extensions/apcu@8.4"),
            ("swoole", "shivammathur/extensions/swoole@8.4"),
            ("imagick", "shivammathur/extensions/imagick@8.4"),
        ] {
            assert_eq!(ext(name, false).brew_formula("8.4"), formula);
        }
    }

    #[test]
    fn libraries_of_an_extension() {
        for (name, needed) in [
            ("brotlienc.dll", true),
            ("php_swoole.dll", false),
            ("brotlienc.pdb", false),
            ("docs/x.dll", false),
            ("..\\x.dll", false),
            ("C:x.dll", false),
        ] {
            assert_eq!(is_library(name), needed, "{name}");
        }
    }

    #[test]
    fn newest_stable_first() {
        let html = r#"<a href="5.3.7/"> <a href="6.4.0RC1/"> <a href="6.10.0/"> <a href="6.3.0/"> <a href="/x/">"#;
        assert_eq!(stable_versions(html), ["6.10.0", "6.3.0", "5.3.7"]);
    }
}
