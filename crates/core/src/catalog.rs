//! The software MServer can install, always from the vendors' own servers.

use crate::paths::slash;
use crate::service::Service;
use crate::{sys, taskboard, Paths};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Kind {
    Server,
    Php,
    Tool,
}

#[derive(Clone, Debug)]
pub enum Source {
    /// Archives, or a single file; tried in order.
    Urls(Vec<String>),
    /// Files that nobody packs: the address of their folder, and each name with its SHA-256.
    Files(String, &'static [(&'static str, &'static str)]),
    /// Homebrew formula, for software with no official macOS build.
    Brew(String),
    /// Part of MServer itself.
    Included,
}

#[derive(Clone, Debug)]
pub struct App {
    pub name: String,
    pub kind: Kind,
    /// Directory name, for example `php-8.4`.
    pub dir: String,
    /// `8.4` for PHP and MySQL.
    pub series: String,
    /// The exact version that gets installed.
    pub version: String,
    pub source: Source,
}

/// series, exact version, compiler tag in the official Windows file name
const PHP: &[(&str, &str, &str)] = &[
    ("5.6", "5.6.40", "VC11"),
    ("7.0", "7.0.33", "VC14"),
    ("7.1", "7.1.33", "VC14"),
    ("7.2", "7.2.34", "VC15"),
    ("7.3", "7.3.33", "VC15"),
    ("7.4", "7.4.33", "vc15"),
    ("8.0", "8.0.30", "vs16"),
    ("8.1", "8.1.34", "vs16"),
    ("8.2", "8.2.37", "vs16"),
    ("8.3", "8.3.38", "vs16"),
    ("8.4", "8.4.29", "vs17"),
    ("8.5", "8.5.14", "vs17"),
];

pub fn php_compiler(series: &str) -> Option<&'static str> {
    PHP.iter().find(|p| p.0 == series).map(|p| p.2)
}

pub fn php_series() -> impl Iterator<Item = &'static str> {
    PHP.iter().map(|p| p.0)
}

/// `8.4` listens on 9084, so the port is easy to remember.
pub fn php_port(series: &str) -> Option<u16> {
    let (major, minor) = parse_series(series)?;
    (major < 10 && minor < 10).then(|| 9000 + major * 10 + minor)
}

pub fn parse_series(s: &str) -> Option<(u16, u16)> {
    let mut it = s.split('.');
    Some((it.next()?.parse().ok()?, it.next().unwrap_or("0").parse().ok()?))
}

fn app(name: &str, kind: Kind, dir: &str, series: &str, version: &str, source: Source) -> App {
    App {
        name: name.into(),
        kind,
        dir: dir.into(),
        series: series.into(),
        version: version.into(),
        source,
    }
}

fn urls(list: &[&str]) -> Source {
    Source::Urls(list.iter().map(|s| s.to_string()).collect())
}

pub fn all() -> Vec<App> {
    let mut v = if cfg!(windows) {
        windows()
    } else {
        macos(cfg!(target_arch = "aarch64"), sys::macos_version())
    };
    if taskboard::included() {
        v.push(app(
            taskboard::NAME,
            Kind::Server,
            "taskboard",
            "",
            "",
            Source::Included,
        ));
    }
    v
}

pub fn find(name: &str) -> Option<App> {
    all().into_iter().find(|a| a.name.eq_ignore_ascii_case(name))
}

pub(crate) fn windows() -> Vec<App> {
    let mut v = vec![app(
        "Nginx",
        Kind::Server,
        "nginx",
        "",
        "1.30.9",
        urls(&["https://nginx.org/download/nginx-1.30.9.zip"]),
    )];
    for (series, version, cc) in PHP {
        let file = format!("php-{version}-nts-Win32-{cc}-x64.zip");
        v.push(app(
            &format!("PHP-{series}"),
            Kind::Php,
            &format!("php-{series}"),
            series,
            version,
            Source::Urls(vec![
                format!("https://downloads.php.net/~windows/releases/archives/{file}"),
                format!("https://windows.php.net/downloads/releases/archives/{file}"),
            ]),
        ));
    }
    for (series, version) in [("5.7", "5.7.44"), ("8.0", "8.0.44"), ("8.4", "8.4.8")] {
        v.push(app(
            &format!("MySQL-{series}"),
            Kind::Server,
            &format!("mysql-{series}"),
            series,
            version,
            Source::Urls(vec![
                format!("https://cdn.mysql.com/archives/mysql-{series}/mysql-{version}-winx64.zip"),
                format!("https://cdn.mysql.com/Downloads/MySQL-{series}/mysql-{version}-winx64.zip"),
            ]),
        ));
    }
    v.push(app(
        "Redis-5.0",
        Kind::Server,
        "redis-5.0",
        "5.0",
        "5.0.14.1",
        urls(&["https://github.com/tporadowski/redis/releases/download/v5.0.14.1/Redis-x64-5.0.14.1.zip"]),
    ));
    v.push(app(
        "Redis-8.12",
        Kind::Server,
        "redis-8.12",
        "8.12",
        "8.12.2",
        urls(&["https://github.com/redis-windows/redis-windows/releases/download/8.12.2/Redis-8.12.2-Windows-x64-msys2.zip"]),
    ));
    for (series, version) in MONGODB {
        v.push(mongodb(
            series,
            version,
            format!("windows/mongodb-windows-x86_64-{version}.zip"),
        ));
    }
    v.push(app(
        "Memcached",
        Kind::Server,
        "memcached",
        "",
        "1.6.47",
        Source::Files(MEMCACHED.0.into(), MEMCACHED.1),
    ));
    let (uv, conda) = if cfg!(target_arch = "aarch64") {
        ("aarch64-pc-windows-msvc.zip", "win-arm64.exe")
    } else {
        ("x86_64-pc-windows-msvc.zip", "win-64.exe")
    };
    v.extend(tools(uv, conda));
    v.push(app(
        "Notepad3",
        Kind::Tool,
        "Notepad3",
        "",
        "7.26.602.1",
        urls(&["https://github.com/rizonesoft/Notepad3/releases/download/RELEASE_7.26.602.1/Notepad3_7.26.602.1_x64_Portable.zip"]),
    ));
    v
}

/// There is no official one for Windows. These are the most used, always of the newest version; the
/// address names one state of them, which cannot change.
const MEMCACHED: (&str, &[(&str, &str)]) = (
    "https://raw.githubusercontent.com/nono303/memcached/1b995f3021b1c345c26221fb62b026bfe6635310/libevent-2.1/x64",
    &[
        (
            "memcached.exe",
            "c889458ccdd54b04838fd8118ecfe93388a9deb7d3b85c14b23031dcbe722325",
        ),
        (
            "cygwin1.dll",
            "7a7b0e88109ad8e48fffd1f6d2649f98635c50c3305acd5e456e3ccd7e912078",
        ),
        (
            "cygevent-2-1-7.dll",
            "318e82a16dc4cc04611d468335905fe577ab50d5fc3afbc040d65e5c564b7c4e",
        ),
    ],
);

/// series, exact version, system in the official file name. That is the system it was built on;
/// each also runs on the one before. Nothing newer than these exists for the older systems.
fn macos_mysql(system: u32) -> &'static [(&'static str, &'static str, &'static str)] {
    match system {
        12 => &[("8.0", "8.0.35", "macos13")],
        13 => &[("8.0", "8.0.40", "macos14"), ("8.4", "8.4.3", "macos14")],
        _ => &[("8.0", "8.0.44", "macos15"), ("8.4", "8.4.8", "macos15")],
    }
}

/// series, exact version
const MONGODB: &[(&str, &str)] = &[("7.0", "7.0.50"), ("8.0", "8.0.40"), ("9.0", "9.0.9")];

/// `file` is its place on MongoDB's server.
fn mongodb(series: &str, version: &str, file: String) -> App {
    app(
        &format!("MongoDB-{series}"),
        Kind::Server,
        &format!("mongodb-{series}"),
        series,
        version,
        Source::Urls(vec![format!("https://fastdl.mongodb.org/{file}")]),
    )
}

/// `system` is the major version of macOS, 0 if unknown.
pub(crate) fn macos(arm: bool, system: u32) -> Vec<App> {
    let brew = |f: String| Source::Brew(f);
    let mut v = vec![app("Nginx", Kind::Server, "nginx", "", "", brew("nginx".into()))];
    for (series, ..) in PHP {
        v.push(app(
            &format!("PHP-{series}"),
            Kind::Php,
            &format!("php-{series}"),
            series,
            "",
            brew(format!("shivammathur/php/php@{series}")),
        ));
    }
    let arch = if arm { "arm64" } else { "x86_64" };
    for (series, version, built_on) in macos_mysql(system) {
        v.push(app(
            &format!("MySQL-{series}"),
            Kind::Server,
            &format!("mysql-{series}"),
            series,
            version,
            Source::Urls(vec![format!(
                "https://cdn.mysql.com/archives/mysql-{series}/mysql-{version}-{built_on}-{arch}.tar.gz"
            )]),
        ));
    }
    v.push(app("Redis", Kind::Server, "redis", "", "", brew("redis".into())));
    for (series, version) in MONGODB {
        // Since 8.0 the programs are built for macOS 15 and later.
        if *series == "7.0" || !(1..15).contains(&system) {
            v.push(mongodb(
                series,
                version,
                format!("osx/mongodb-macos-{arch}-{version}.tgz"),
            ));
        }
    }
    v.push(app(
        "Memcached",
        Kind::Server,
        "memcached",
        "",
        "",
        brew("memcached".into()),
    ));
    let (uv, conda) = if arm {
        ("aarch64-apple-darwin.tar.gz", "osx-arm64")
    } else {
        ("x86_64-apple-darwin.tar.gz", "osx-64")
    };
    v.extend(tools(uv, conda));
    v
}

/// `uv` and `conda` are the ends of their file names for this system. uv only knows the Python
/// versions there were when it was made, so it is always the newest one; so is the other.
fn tools(uv: &str, conda: &str) -> Vec<App> {
    let newest = "releases/latest/download";
    vec![
        app(
            "Composer",
            Kind::Tool,
            "Composer",
            "",
            "",
            urls(&["https://getcomposer.org/download/latest-stable/composer.phar"]),
        ),
        app(
            UV,
            Kind::Tool,
            "uv",
            "",
            "",
            urls(&[&format!("https://github.com/astral-sh/uv/{newest}/uv-{uv}")]),
        ),
        app(
            MICROMAMBA,
            Kind::Tool,
            MICROMAMBA,
            "",
            "",
            urls(&[&format!(
                "https://github.com/mamba-org/micromamba-releases/{newest}/micromamba-{conda}"
            )]),
        ),
    ]
}

pub const UV: &str = "uv";
pub use crate::conda::choose::MICROMAMBA;

impl App {
    pub fn is_php(&self) -> bool {
        self.kind == Kind::Php
    }
    pub fn is_mysql(&self) -> bool {
        self.dir.starts_with("mysql-")
    }
    pub fn is_redis(&self) -> bool {
        self.dir.starts_with("redis")
    }
    pub fn is_mongodb(&self) -> bool {
        self.dir.starts_with("mongodb-")
    }
    pub fn is_memcached(&self) -> bool {
        self.dir == "memcached"
    }
    pub fn is_nginx(&self) -> bool {
        self.dir == "nginx"
    }

    pub fn label(&self) -> String {
        match self.kind {
            Kind::Php => format!("PHP-FPM-{}", self.series),
            _ => self.name.clone(),
        }
    }

    pub fn install_dir(&self, paths: &Paths) -> PathBuf {
        match &self.source {
            Source::Urls(_) | Source::Files(..) | Source::Included => paths.type_dir(self.kind).join(&self.dir),
            Source::Brew(formula) => {
                let short = formula.rsplit('/').next().unwrap_or(formula);
                sys::brew_prefix().join("opt").join(short)
            }
        }
    }

    pub fn etc_dir(&self, paths: &Paths) -> PathBuf {
        paths.etc().join(&self.dir)
    }

    /// Homebrew's software may have been here before MServer, so it also has to be set up.
    pub fn installed(&self, paths: &Paths) -> bool {
        self.install_dir(paths).is_dir() && (!matches!(self.source, Source::Brew(_)) || self.set_up(paths))
    }

    /// Whether MServer has a configuration for this Homebrew software and still uses it.
    pub(crate) fn set_up(&self, paths: &Paths) -> bool {
        let conf = if self.is_nginx() {
            paths.nginx_conf().join("nginx.conf")
        } else if self.is_php() {
            self.etc_dir(paths).join("php.ini")
        } else if self.is_memcached() {
            crate::memcached::conf_path(paths, self)
        } else {
            self.etc_dir(paths).join("redis.conf")
        };
        conf.is_file() && !self.detached_mark(paths).exists()
    }

    /// Says that MServer had Homebrew install this, and may have it removed again.
    pub fn brewed_mark(&self, paths: &Paths) -> PathBuf {
        self.etc_dir(paths).join(".brew-installed")
    }

    /// Says that MServer no longer uses this, although the program and the configuration are there.
    pub(crate) fn detached_mark(&self, paths: &Paths) -> PathBuf {
        self.etc_dir(paths).join(".detached")
    }

    /// The program to run for a tool that has a window of its own.
    pub fn open_path(&self, paths: &Paths) -> Option<PathBuf> {
        (self.name == "Notepad3").then(|| self.install_dir(paths).join("Notepad3.exe"))
    }

    pub fn service(&self, paths: &Paths) -> Option<Service> {
        if self.kind == Kind::Tool {
            return None;
        }
        let dir = self.install_dir(paths);
        if matches!(self.source, Source::Included) {
            return Some(taskboard::service(paths, dir));
        }
        let etc = self.etc_dir(paths);
        let win = cfg!(windows);
        let mut s = Service {
            name: self.name.clone(),
            label: self.label(),
            kind: self.kind,
            dir: dir.clone(),
            cwd: dir.clone(),
            ..Default::default()
        };
        let conf = |p: PathBuf| (p.file_name().unwrap().to_string_lossy().into_owned(), p);

        if self.is_nginx() {
            s.exe = dir.join(if win { "nginx.exe" } else { "bin/nginx" });
            let main = paths.nginx_conf().join("nginx.conf");
            s.start_args = vec![
                "-p".into(),
                slash(paths.nginx_run()),
                "-c".into(),
                slash(&main),
                "-g".into(),
                "daemon off;".into(),
            ];
            s.cwd = paths.nginx_run();
            s.port = Some(crate::nginx::default_port(paths));
            s.files = vec![
                conf(main),
                conf(paths.nginx_logs().join("access.log")),
                conf(paths.nginx_logs().join("error.log")),
            ];
        } else if self.is_php() {
            let ini = etc.join("php.ini");
            let port = php_port(&self.series)?;
            s.port = Some(port);
            s.files = vec![conf(ini.clone())];
            if win {
                s.exe = dir.join("php-cgi.exe");
                s.start_args = vec!["-c".into(), slash(&ini), "-b".into(), format!("127.0.0.1:{port}")];
                // Since 7.1 php-cgi supervises its own workers when asked to.
                s.env = vec![
                    ("PHP_FCGI_CHILDREN".into(), "4".into()),
                    ("PHP_FCGI_MAX_REQUESTS".into(), "0".into()),
                ];
            } else {
                let fpm = etc.join("php-fpm.conf");
                s.exe = dir.join("sbin/php-fpm");
                s.start_args = vec!["-c".into(), slash(&ini), "-y".into(), slash(&fpm), "-F".into()];
                s.files.push(conf(fpm));
            }
        } else if self.is_mysql() {
            let ini = crate::mysql::conf_path(paths, &self.series);
            s.exe = dir.join(if win { "bin/mysqld.exe" } else { "bin/mysqld" });
            s.start_args = vec![format!("--defaults-file={}", slash(&ini))];
            s.port = Some(crate::mysql::port(paths, &self.series));
            s.files = vec![conf(ini), conf(crate::mysql::log_path(paths, &self.series))];
        } else if self.is_redis() {
            let cfg = etc.join("redis.conf");
            s.exe = dir.join(if win { "redis-server.exe" } else { "bin/redis-server" });
            // The Windows builds emulate POSIX and mistake `C:/…` for a relative path.
            s.cwd = etc.clone();
            s.start_args = vec!["redis.conf".into()];
            s.port = Some(crate::redis::port(&cfg));
            s.files = vec![conf(cfg)];
        } else if self.is_mongodb() {
            let cfg = crate::mongodb::conf_path(paths, self);
            s.exe = dir.join(if win { "bin/mongod.exe" } else { "bin/mongod" });
            s.start_args = vec!["--config".into(), slash(&cfg)];
            s.port = Some(crate::mongodb::port(&cfg));
            s.files = vec![conf(cfg), conf(crate::service::output_log(paths, &s.name))];
        } else if self.is_memcached() {
            let cfg = crate::memcached::conf_path(paths, self);
            s.exe = dir.join(if win { "memcached.exe" } else { "bin/memcached" });
            s.start_args = crate::memcached::args(&cfg);
            s.port = Some(crate::memcached::port(&s.start_args));
            // Empty, unless the options have a `-v`.
            s.files = vec![conf(cfg), conf(crate::service::output_log(paths, &s.name))];
        }
        // `join` leaves mixed separators behind; the OS reports only native ones.
        s.exe = s.exe.components().collect();
        Some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_catalogues_are_consistent() {
        for list in [windows(), macos(true, 15), macos(false, 13), macos(true, 12)] {
            let mut names: Vec<_> = list.iter().map(|a| a.dir.to_lowercase()).collect();
            names.sort();
            let n = names.len();
            names.dedup();
            assert_eq!(names.len(), n, "duplicate directory");
            for a in &list {
                if let Source::Urls(u) = &a.source {
                    assert!(
                        !u.is_empty() && u.iter().all(|u| u.starts_with("https://")),
                        "{}",
                        a.name
                    );
                }
                if let Source::Files(folder, files) = &a.source {
                    assert!(folder.starts_with("https://") && !folder.ends_with('/'));
                    assert!(files.iter().all(|f| f.1.len() == 64), "{}", a.name);
                }
            }
        }
    }

    #[test]
    fn mysql_suits_the_mac() {
        let url = |arm, system, series: &str| {
            let app = macos(arm, system)
                .into_iter()
                .find(|a| a.is_mysql() && a.series == series)?;
            match app.source {
                Source::Urls(u) => Some(u[0].rsplit('/').next()?.to_string()),
                _ => None,
            }
        };
        for new in [0, 14, 15, 26] {
            assert_eq!(
                url(true, new, "8.4").unwrap(),
                "mysql-8.4.8-macos15-arm64.tar.gz",
                "{new}"
            );
        }
        assert_eq!(url(false, 15, "8.0").unwrap(), "mysql-8.0.44-macos15-x86_64.tar.gz");
        assert_eq!(url(true, 13, "8.4").unwrap(), "mysql-8.4.3-macos14-arm64.tar.gz");
        assert_eq!(url(true, 12, "8.0").unwrap(), "mysql-8.0.35-macos13-arm64.tar.gz");
        assert_eq!(url(true, 12, "8.4"), None);
    }

    #[test]
    fn mongodb_suits_the_mac() {
        let names = |system| -> Vec<String> {
            let list = macos(true, system).into_iter().filter(App::is_mongodb);
            list.map(|a| a.series).collect()
        };
        for new in [0, 15, 26] {
            assert_eq!(names(new), ["7.0", "8.0", "9.0"], "{new}");
        }
        for old in [12, 13, 14] {
            assert_eq!(names(old), ["7.0"], "{old}");
        }
    }

    #[test]
    fn php_ports_are_readable_and_unique() {
        assert_eq!(php_port("8.4"), Some(9084));
        assert_eq!(php_port("5.6"), Some(9056));
        assert_eq!(php_port("x"), None);
    }
}
