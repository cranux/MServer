//! Redis configuration.

use crate::settings::write_atomic;
use crate::{App, Paths};
use anyhow::{bail, Result};
use std::io::{Read, Write};
use std::path::Path;
use std::time::Duration;

fn value(conf: &Path, key: &str) -> Option<String> {
    let text = std::fs::read_to_string(conf).ok()?;
    let line = text
        .lines()
        .map(str::trim)
        .rfind(|l| l.split_whitespace().next() == Some(key))?;
    Some(line[key.len()..].trim().trim_matches('"').to_string())
}

pub fn port(conf: &Path) -> u16 {
    value(conf, "port").and_then(|p| p.parse().ok()).unwrap_or(6379)
}

pub fn configure(paths: &Paths, app: &App, force: bool) -> Result<()> {
    std::fs::create_dir_all(paths.database().join(&app.dir))?;
    let conf = app.etc_dir(paths).join("redis.conf");
    if force || !conf.exists() {
        // Relative to this file's directory, where the server is started.
        let text = format!(
            "bind 127.0.0.1\nport 6379\ndir ../../database/{}\n\n# requirepass your-password\n# maxmemory 256mb\n\nsave 900 1\nsave 300 10\nsave 60 10000\nappendonly no\n",
            app.dir
        );
        write_atomic(&conf, text.as_bytes())?;
    }
    Ok(())
}

/// Asks the server to save its data and exit.
///
/// `port` must be one the server itself listens on, never the one in its configuration: that may
/// have been edited since, and then belong to somebody else's Redis.
pub fn shutdown(port: u16, password: Option<&str>) -> Result<()> {
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = std::net::TcpStream::connect_timeout(&addr, Duration::from_secs(1))?;
    s.set_read_timeout(Some(Duration::from_secs(5)))?;
    if let Some(p) = password.filter(|p| !p.is_empty()) {
        write!(s, "*2\r\n$4\r\nAUTH\r\n${}\r\n{p}\r\n", p.len())?;
    }
    s.write_all(b"*1\r\n$8\r\nSHUTDOWN\r\n")?;
    // It hangs up without an answer; anything after a `-` is a refusal.
    let mut reply = vec![];
    let mut buf = [0u8; 256];
    while let Ok(n @ 1..) = s.read(&mut buf) {
        reply.extend_from_slice(&buf[..n]);
        if let Some(line) = String::from_utf8_lossy(&reply).lines().find(|l| l.starts_with('-')) {
            bail!("{line}");
        }
    }
    Ok(())
}

pub fn password(conf: &Path) -> Option<String> {
    value(conf, "requirepass").map(|p| p.trim_matches('\'').to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_shutdown_is_an_error() {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let answers = std::thread::spawn(move || {
            for reply in ["-NOAUTH Authentication required.\r\n", ""] {
                let (mut s, _) = server.accept().unwrap();
                let _ = s.read(&mut [0u8; 64]);
                s.write_all(reply.as_bytes()).unwrap();
            }
        });
        assert!(shutdown(port, None).unwrap_err().to_string().contains("NOAUTH"));
        assert!(shutdown(port, None).is_ok());
        answers.join().unwrap();
    }
}
