//! Downloads.

use anyhow::{bail, Context, Result};
use sha2::{Digest, Sha256};
use std::io::{Read, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, Default)]
pub struct Transfer {
    pub done: u64,
    /// 0 when the server does not say.
    pub total: u64,
    pub per_second: u64,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_connect(Some(Duration::from_secs(20)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .proxy(ureq::Proxy::try_from_env().or_else(system_proxy))
        .user_agent("mserver")
        .tls_config(
            ureq::tls::TlsConfig::builder()
                .provider(ureq::tls::TlsProvider::NativeTls)
                // The certificates this computer trusts, which its owner or company may have added to.
                .root_certs(ureq::tls::RootCerts::PlatformVerifier)
                .build(),
        )
        .build()
        .new_agent()
}

/// Programs started from the Dock do not get the variables a terminal has.
fn system_proxy() -> Option<ureq::Proxy> {
    #[cfg(target_os = "macos")]
    {
        let out = std::process::Command::new("/usr/sbin/scutil")
            .arg("--proxy")
            .output()
            .ok()?;
        let url = parse_scutil_proxy(&String::from_utf8_lossy(&out.stdout))?;
        ureq::Proxy::new(&url).ok()
    }
    #[cfg(not(target_os = "macos"))]
    None
}

/// The proxy for web pages in macOS's network settings, as `scutil --proxy` prints them.
#[cfg(any(target_os = "macos", test))]
fn parse_scutil_proxy(text: &str) -> Option<String> {
    let mut values = std::collections::HashMap::new();
    let mut depth = 0;
    for line in text.lines().map(str::trim) {
        if line.ends_with('{') {
            depth += 1;
        } else if line == "}" {
            depth -= 1;
        } else if let (0 | 1, Some((key, value))) = (depth, line.split_once(" : ")) {
            // Deeper down are exceptions, and settings of single network connections.
            values.insert(key.trim(), value.trim());
        }
    }
    // Like macOS itself, the `h` leaves looking up names to the proxy.
    [("HTTPS", "http"), ("HTTP", "http"), ("SOCKS", "socks5h")]
        .iter()
        .find_map(|(kind, scheme)| {
            let get = |what: &str| values.get(format!("{kind}{what}").as_str()).copied();
            let host = get("Proxy").filter(|h| get("Enable") == Some("1") && !h.is_empty())?;
            let host = if host.contains(':') && !host.starts_with('[') {
                format!("[{host}]")
            } else {
                host.to_string()
            };
            let port = get("Port").and_then(|p| p.parse::<u16>().ok()).filter(|p| *p != 0);
            Some(match port {
                Some(port) => format!("{scheme}://{host}:{port}"),
                None => format!("{scheme}://{host}"),
            })
        })
}

pub fn get_text(url: &str) -> Result<String> {
    agent()
        .get(url)
        .call()
        .and_then(|mut r| r.body_mut().read_to_string())
        .with_context(|| url.to_string())
}

pub fn cancelled() -> anyhow::Error {
    anyhow::anyhow!(msg!("已取消", "Cancelled", "Annulé"))
}

/// Tries each address in turn. The file only appears under its final name once complete.
pub fn download(
    urls: &[String],
    dest: &Path,
    sha256: Option<&str>,
    cancel: &AtomicBool,
    progress: &dyn Fn(Transfer),
) -> Result<()> {
    let mut last = None;
    for url in urls {
        match fetch(url, dest, sha256, cancel, progress) {
            Ok(()) => return Ok(()),
            Err(_) if cancel.load(Ordering::Relaxed) => return Err(cancelled()),
            Err(e) => last = Some(e),
        }
    }
    let e = last.unwrap_or_else(|| anyhow::anyhow!("no address"));
    Err(e.context(msg!("下载失败", "Download failed", "Échec du téléchargement")))
}

fn fetch(url: &str, dest: &Path, sha256: Option<&str>, cancel: &AtomicBool, progress: &dyn Fn(Transfer)) -> Result<()> {
    let part = dest.with_extension("part");
    let r = (|| {
        let mut resp = agent().get(url).call().with_context(|| url.to_string())?;
        let total = resp.body().content_length().unwrap_or(0);
        let mut body = resp.body_mut().as_reader();
        let mut file = std::fs::File::create(&part).with_context(|| part.display().to_string())?;
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 128 * 1024];
        let (mut done, mut mark, mut at) = (0u64, 0u64, Instant::now());
        progress(Transfer {
            done,
            total,
            per_second: 0,
        });
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(cancelled());
            }
            let n = body.read(&mut buf).with_context(|| url.to_string())?;
            if n == 0 {
                break;
            }
            file.write_all(&buf[..n])?;
            hash.update(&buf[..n]);
            done += n as u64;
            let t = at.elapsed();
            if t >= Duration::from_millis(500) {
                let per_second = ((done - mark) as f64 / t.as_secs_f64()) as u64;
                progress(Transfer {
                    done,
                    total,
                    per_second,
                });
                (mark, at) = (done, Instant::now());
            }
        }
        if total != 0 && done != total {
            bail!("{url}: {done}/{total} bytes");
        }
        file.sync_all()?;
        drop(file);
        let got = hex(&hash.finalize());
        if sha256.is_some_and(|want| !want.eq_ignore_ascii_case(&got)) {
            bail!(msg!(
                "{} 校验失败，文件可能损坏或被篡改",
                "{} failed its checksum: damaged or tampered with",
                "Somme de contrôle incorrecte pour {} : fichier endommagé ou altéré",
                url
            ));
        }
        progress(Transfer {
            done,
            total: done,
            per_second: 0,
        });
        std::fs::rename(&part, dest).with_context(|| dest.display().to_string())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn proxy_in_the_network_settings() {
        let all = "<dictionary> {
  ExceptionsList : <array> {
    0 : *.local
    1 : 169.254/16
  }
  FTPPassive : 1
  HTTPEnable : 1
  HTTPPort : 7890
  HTTPProxy : 127.0.0.1
  HTTPSEnable : 1
  HTTPSPort : 7891
  HTTPSProxy : proxy.example.com
  SOCKSEnable : 1
  SOCKSPort : 7892
  SOCKSProxy : 127.0.0.1
}
";
        let get = |t: &str| parse_scutil_proxy(t);
        assert_eq!(get(all).as_deref(), Some("http://proxy.example.com:7891"));
        let no_https = all.replace("HTTPSEnable : 1", "HTTPSEnable : 0");
        assert_eq!(get(&no_https).as_deref(), Some("http://127.0.0.1:7890"));
        let socks = no_https.replace("HTTPEnable : 1", "HTTPEnable : 0");
        assert_eq!(get(&socks).as_deref(), Some("socks5h://127.0.0.1:7892"));
        assert_eq!(get(&socks.replace("SOCKSEnable : 1", "")), None);
        assert_eq!(get("<dictionary> {\n  HTTPEnable : 0\n}\n"), None);
        assert_eq!(get(""), None);

        // Only one network connection has a proxy, and it need not be the one in use.
        let scoped = "<dictionary> {
  HTTPEnable : 0
  __SCOPED__ : <dictionary> {
    en5 : <dictionary> {
      HTTPEnable : 1
      HTTPPort : 1
      HTTPProxy : other
    }
  }
}
";
        assert_eq!(get(scoped), None);
        let v6 = "<dictionary> {\n  HTTPEnable : 1\n  HTTPPort : 8080\n  HTTPProxy : ::1\n}\n";
        assert_eq!(get(v6).as_deref(), Some("http://[::1]:8080"));
        for url in [
            "http://proxy.example.com:7891",
            "http://[::1]:8080",
            "socks5h://127.0.0.1:7892",
        ] {
            assert!(ureq::Proxy::new(url).is_ok(), "{url}");
        }
    }
}
