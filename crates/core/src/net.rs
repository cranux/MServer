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
        .proxy(ureq::Proxy::try_from_env())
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
