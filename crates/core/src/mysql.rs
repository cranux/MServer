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

pub const CONF_NAME: &str = if cfg!(windows) { "my.ini" } else { "my.cnf" };

pub fn conf_path(paths: &Paths, series: &str) -> PathBuf {
    paths.etc().join(format!("mysql-{series}")).join(CONF_NAME)
}

pub fn data_dir(paths: &Paths, series: &str) -> PathBuf {
    paths.database().join(format!("mysql-{series}-data"))
}

pub fn log_path(paths: &Paths, series: &str) -> PathBuf {
    paths.logs().join(format!("mysql-{series}.log"))
}

/// Otherwise every MySQL on a Mac would use `/tmp/mysql.sock`.
pub fn socket_path(paths: &Paths, series: &str) -> PathBuf {
    use std::hash::{Hash, Hasher};
    let own = paths.temp().join(format!("mysql-{series}.sock"));
    if crate::paths::fits_socket(&own) {
        return own;
    }
    let mut h = std::hash::DefaultHasher::new();
    paths.root().hash(&mut h);
    crate::paths::temp_socket(&format!("mserver-{:08x}-mysql-{series}.sock", h.finish() as u32))
}

pub fn pid_path(paths: &Paths, series: &str) -> PathBuf {
    paths.temp().join(format!("mysql-{series}.pid"))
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

fn conf_text(paths: &Paths, app: &App, unix: bool) -> String {
    let s = &app.series;
    let v = parse_series(s).unwrap_or((8, 0));
    let (mut socket, mut pid) = (String::new(), String::new());
    if unix {
        socket = format!("socket = \"{}\"\n", slash(socket_path(paths, s)));
        pid = format!("pid-file = \"{}\"\n", slash(pid_path(paths, s)));
    }
    let mut t = format!(
        r#"[client]
port = 3306
{socket}default-character-set = utf8mb4

[mysqld]
port = 3306
{socket}{pid}bind-address = 127.0.0.1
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
        write_atomic(&conf, conf_text(paths, app, !cfg!(windows)).as_bytes())?;
    }
    std::fs::create_dir_all(paths.temp())?;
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
    // Two versions can be set up at the same time.
    let unique = format!("{}-{}", std::process::id(), app.series);
    let file = paths.temp().join(format!("init-{unique}.sql"));
    std::fs::create_dir_all(paths.temp())?;
    std::fs::write(
        &file,
        format!("ALTER USER 'root'@'localhost' IDENTIFIED BY '{quoted}';\nSHUTDOWN;\n"),
    )?;
    // Any free port: the usual one may belong to another MySQL.
    let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
    let log = log_path(paths, &app.series);
    let seen = std::fs::metadata(&log).map_or(0, |m| m.len());
    let mut args = vec![format!("--port={port}"), format!("--init-file={}", slash(&file))];
    let mut left = vec![file];
    if !cfg!(windows) {
        let socket = crate::paths::temp_socket(&format!("mserver-{unique}.sock"));
        let pid = socket.with_extension("pid");
        args.push(format!("--socket={}", socket.display()));
        args.push(format!("--pid-file={}", pid.display()));
        // MySQL's own, beside the socket.
        let lock = format!("{}.lock", socket.display()).into();
        left.extend([socket, pid, lock]);
    }
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let r = run(paths, app, conf, &args, Duration::from_secs(120));
    for f in left {
        let _ = std::fs::remove_file(f);
    }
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

    #[test]
    fn each_mysql_has_its_own_socket() {
        let app = catalog::find("MySQL-8.0").unwrap();
        let p = Paths::new("/Users/me/MServer");
        let text = conf_text(&p, &app, true);
        let socket = "socket = \"/Users/me/MServer/temp/mysql-8.0.sock\"\n";
        let (client, server) = text.split_once("[mysqld]").unwrap();
        assert!(client.contains(socket) && server.contains(socket), "{text}");
        assert!(
            server.contains("pid-file = \"/Users/me/MServer/temp/mysql-8.0.pid\"\n"),
            "{text}"
        );
        assert!(!client.contains("pid-file"));
        assert_eq!(parse_port(&text), Some(3306));
        let windows = conf_text(&p, &app, false);
        assert!(!windows.contains("socket") && !windows.contains("pid-file"));
    }

    #[test]
    fn sockets_have_short_paths() {
        let long = |c: &str| Paths::new(format!("/Volumes/{}/MServer", c.repeat(150)));
        let (a, b) = (long("a"), long("b"));
        for s in ["8.0", "8.4"] {
            let path = socket_path(&a, s);
            assert!(path.as_os_str().len() <= 100, "{}", path.display());
            assert_eq!(path, socket_path(&a, s), "the same every time");
            assert_ne!(path, socket_path(&b, s));
        }
        assert_ne!(socket_path(&a, "8.0"), socket_path(&a, "8.4"));
    }
}
