//! Editing the hosts file.

use crate::sys;
use anyhow::{Context, Result};
use std::path::Path;

pub fn read() -> Result<String> {
    let p = sys::hosts_path();
    match std::fs::read(&p) {
        Ok(b) => Ok(String::from_utf8_lossy(&b).into_owned()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(e) => Err(e).with_context(|| p.display().to_string()),
    }
}

/// Writes directly when allowed, otherwise asks the system for administrator rights.
pub fn write(text: &str) -> Result<()> {
    if std::fs::write(sys::hosts_path(), text).is_ok() {
        return Ok(());
    }
    let tmp = std::env::temp_dir().join(format!("mserver-hosts-{}.txt", std::process::id()));
    std::fs::write(&tmp, text)?;
    let r = sys::run_elevated(&["--write-hosts", &tmp.to_string_lossy()]);
    let _ = std::fs::remove_file(&tmp);
    r
}

/// The elevated half of [`write`].
pub fn install_from(file: &Path) -> Result<()> {
    let text = std::fs::read(file)?;
    std::fs::write(sys::hosts_path(), text).context("hosts")
}

pub fn sync(add: &[String], remove: &[String]) -> Result<()> {
    let old = read()?;
    let mut text = old.clone();
    for d in remove.iter().filter(|d| editable(d)) {
        text = without(&text, d);
    }
    for d in add.iter().filter(|d| editable(d)) {
        text = with(&text, d);
    }
    if text != old {
        write(&text)?;
    }
    Ok(())
}

fn editable(domain: &str) -> bool {
    !domain.is_empty() && domain != "localhost" && !domain.contains('*')
}

/// The names a line maps to 127.0.0.1.
fn local_names(line: &str) -> Vec<&str> {
    let mut words = line.split('#').next().unwrap_or("").split_whitespace();
    if words.next() == Some("127.0.0.1") {
        words.collect()
    } else {
        vec![]
    }
}

pub fn with(text: &str, domain: &str) -> String {
    if text
        .lines()
        .any(|l| local_names(l).iter().any(|n| n.eq_ignore_ascii_case(domain)))
    {
        return text.into();
    }
    let eol = if text.contains("\r\n") || (text.is_empty() && cfg!(windows)) {
        "\r\n"
    } else {
        "\n"
    };
    let mut out = text.to_string();
    if !out.is_empty() && !out.ends_with('\n') {
        out += eol;
    }
    out + "127.0.0.1 " + domain + eol
}

pub fn without(text: &str, domain: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let names = local_names(line);
        if !names.iter().any(|n| n.eq_ignore_ascii_case(domain)) {
            out += line;
            continue;
        }
        let rest: Vec<_> = names.into_iter().filter(|n| !n.eq_ignore_ascii_case(domain)).collect();
        if !rest.is_empty() {
            let eol = &line[line.trim_end_matches(['\r', '\n']).len()..];
            out += &format!("127.0.0.1 {}{eol}", rest.join(" "));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_once() {
        let a = with("# hosts\r\n10.0.0.1 x.test", "a.test");
        assert_eq!(a, "# hosts\r\n10.0.0.1 x.test\r\n127.0.0.1 a.test\r\n");
        assert_eq!(with(&a, "A.test"), a);
    }

    #[test]
    fn removes_only_the_exact_name() {
        let t = "127.0.0.1 a.test.com\n127.0.0.1 a.test b.test\n#127.0.0.1 a.test\n127.0.0.1 a.test\n10.0.0.1 a.test\n";
        assert_eq!(
            without(t, "a.test"),
            "127.0.0.1 a.test.com\n127.0.0.1 b.test\n#127.0.0.1 a.test\n10.0.0.1 a.test\n"
        );
    }
}
