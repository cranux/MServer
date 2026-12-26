//! MySQL set-up and the root password.

use crate::catalog::{self, parse_series, App};
use crate::paths::slash;
use crate::settings::write_atomic;
use crate::{service, sys, Paths};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

pub const DEFAULT_PASSWORD: &str = "root";

pub fn conf_path(paths: &Paths, series: &str) -> PathBuf {
    let name = if cfg!(windows) { "my.ini" } else { "my.cnf" };
    paths.etc().join(format!("mysql-{series}")).join(name)
}

pub fn data_dir(paths: &Paths, series: &str) -> PathBuf {
    paths.database().join(format!("mysql-{series}-data"))
}

pub fn log_path(paths: &Paths, series: &str) -> PathBuf {
    paths.logs().join(format!("mysql-{series}.log"))
}

/// The port in the `[mysqld]` section.
pub fn port(paths: &Paths, series: &str) -> u16 {
    std::fs::read_to_string(conf_path(paths, series))
        .ok()
        .and_then(|t| parse_port(&t))
        .unwrap_or(3306)
}

fn parse_port(text: &str) -> Option<u16> {
    let mut section = "";
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            section = line;
        } else if section == "[mysqld]" {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "port" {
                    return v.trim().parse().ok();
                }
            }
        }
    }
    None
}

fn conf_text(paths: &Paths, app: &App) -> String {
    let s = &app.series;
    let v = parse_series(s).unwrap_or((8, 0));
    let mut t = format!(
        r#"[client]
port = 3306
default-character-set = utf8mb4

[mysqld]
port = 3306
bind-address = 127.0.0.1
basedir = "{base}"
datadir = "{data}"
log-error = "{log}"
character-set-server = utf8mb4
max_allowed_packet = 64M
max_connections = 100
innodb_buffer_pool_size = 128M

# Saves a lot of memory on a development machine.
performance_schema = OFF
"#,
        base = slash(app.install_dir(paths)),
        data = slash(data_dir(paths, s)),
        log = slash(log_path(paths, s)),
    );
    if v >= (8, 0) {
        t += "mysqlx = OFF\nskip-log-bin\n";
    }
    // PHP before 7.4 only speaks the older password scheme.
    if v == (8, 0) {
        t += "default_authentication_plugin = mysql_native_password\n";
    } else if v == (8, 4) {
        t += "mysql_native_password = ON\n";
    }
    t
}

pub fn configure(paths: &Paths, app: &App, force: bool) -> Result<()> {
    let conf = conf_path(paths, &app.series);
    if force || !conf.exists() {
        write_atomic(&conf, conf_text(paths, app).as_bytes())?;
    }
    let data = data_dir(paths, &app.series);
    if data.exists() {
        return Ok(());
    }
    let done = init(paths, app, &conf);
    if done.is_err() {
        // A half-made data directory would look finished next time.
        let _ = std::fs::remove_dir_all(&data);
    }
    done
}

fn init(paths: &Paths, app: &App, conf: &Path) -> Result<()> {
    std::fs::create_dir_all(paths.logs())?;
    run(paths, app, conf, &["--initialize-insecure"], Duration::from_secs(180))?;
    apply_password(paths, app, conf, DEFAULT_PASSWORD)
}

/// Starts mysqld, waits for it to finish by itself, and explains a failure from its log.
fn run(paths: &Paths, app: &App, conf: &Path, args: &[&str], limit: Duration) -> Result<()> {
    let svc = app.service(paths).context("service")?;
    let log = log_path(paths, &app.series);
    let seen = std::fs::metadata(&log).map_or(0, |m| m.len());
    let mut child = sys::command(&svc.exe)
        .arg(format!("--defaults-file={}", slash(conf)))
        .args(args)
        .current_dir(&svc.dir)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| svc.exe.display().to_string())?;
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait()? {
            break Some(s);
        }
        if start.elapsed() > limit {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(Duration::from_millis(100));
    };
    match status {
        Some(s) if s.success() => Ok(()),
        s => {
            let mut why = s.map_or_else(|| "timeout".into(), |s| service::explain_exit(&s));
            why += &errors_since(&log, seen);
            bail!(why)
        }
    }
}

fn errors_since(log: &Path, seen: u64) -> String {
    let bytes = std::fs::read(log).unwrap_or_default();
    let new = String::from_utf8_lossy(bytes.get(seen as usize..).unwrap_or_default()).into_owned();
    new.lines()
        .filter(|l| l.contains("[ERROR]"))
        .map(|l| format!("\n{l}"))
        .collect()
}

/// Lets a private instance change the password and stop again, so nobody has to know the old one.
fn apply_password(paths: &Paths, app: &App, conf: &Path, password: &str) -> Result<()> {
    if password.is_empty() || password.contains(['\n', '\r', '\0']) {
        bail!(msg!("密码无效", "Invalid password", "Mot de passe invalide"));
    }
    let quoted = password.replace('\\', "\\\\").replace('\'', "\\'");
    let file = paths.temp().join(format!("init-{}.sql", std::process::id()));
    std::fs::create_dir_all(paths.temp())?;
    std::fs::write(
        &file,
        format!("ALTER USER 'root'@'localhost' IDENTIFIED BY '{quoted}';\nSHUTDOWN;\n"),
    )?;
    // Any free port: the usual one may belong to another MySQL.
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let log = log_path(paths, &app.series);
    let seen = std::fs::metadata(&log).map_or(0, |m| m.len());
    let r = run(
        paths,
        app,
        conf,
        &[&format!("--port={port}"), &format!("--init-file={}", slash(&file))],
        Duration::from_secs(120),
    );
    let _ = std::fs::remove_file(&file);
    r?;
    // A failed statement is only logged, and mysqld still exits normally.
    let errors = errors_since(&log, seen);
    if !errors.is_empty() {
        bail!(errors.trim().to_string());
    }
    Ok(())
}

/// Sets the root password, stopping and restarting the server if it is running.
pub fn reset_password(paths: &Paths, series: &str, password: &str) -> Result<()> {
    let app = catalog::find(&format!("MySQL-{series}")).context("MySQL")?;
    let svc = app.service(paths).context("service")?;
    let running = service::pid(&svc).is_some();
    if running {
        service::stop(&svc)?;
    }
    let r = apply_password(paths, &app, &conf_path(paths, series), password);
    if running {
        service::start(paths, &svc)?;
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_comes_from_the_server_section() {
        assert_eq!(
            parse_port("[client]\nport=1\n[mysqld]\n#port=2\nport = 3307\n"),
            Some(3307)
        );
        assert_eq!(parse_port("[client]\nport=1\n"), None);
    }
}
