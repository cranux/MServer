use super::{Listener, Proc};
use anyhow::{bail, Context, Result};
use std::ffi::{c_void, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn init() {}

/// Only the ids: enough to see whether anything started or ended.
pub fn process_ids() -> Vec<u32> {
    unsafe {
        let n = libc::proc_listallpids(std::ptr::null_mut(), 0);
        let mut pids = vec![0u32; n.max(0) as usize + 64];
        let n = libc::proc_listallpids(pids.as_mut_ptr() as *mut c_void, (pids.len() * 4) as i32);
        pids.truncate(n.max(0) as usize);
        pids
    }
}

pub fn processes(want: &dyn Fn(&str) -> bool) -> Vec<Proc> {
    let mut out = vec![];
    for pid in process_ids() {
        let Some(path) = path_of(pid) else { continue };
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if want(&name) {
            out.push(Proc {
                pid,
                parent: parent_of(pid as i32),
                path,
            });
        }
    }
    out
}

fn parent_of(pid: i32) -> u32 {
    unsafe {
        let mut info: libc::proc_bsdinfo = std::mem::zeroed();
        let size = size_of::<libc::proc_bsdinfo>() as i32;
        let n = libc::proc_pidinfo(pid, libc::PROC_PIDTBSDINFO, 0, &mut info as *mut _ as *mut c_void, size);
        if n == size {
            info.pbi_ppid
        } else {
            0
        }
    }
}

pub fn path_of(pid: u32) -> Option<PathBuf> {
    let mut buf = [0u8; libc::PROC_PIDPATHINFO_MAXSIZE as usize];
    let n = unsafe { libc::proc_pidpath(pid as i32, buf.as_mut_ptr() as *mut c_void, buf.len() as u32) };
    (n > 0).then(|| Path::new(OsStr::from_bytes(&buf[..n as usize])).to_path_buf())
}

pub fn alive(pid: u32) -> bool {
    path_of(pid).is_some()
}

pub fn terminate(pid: u32) -> bool {
    signal(pid, libc::SIGKILL)
}

pub fn signal(pid: u32, sig: i32) -> bool {
    pid > 1 && unsafe { libc::kill(pid as i32, sig) == 0 }
}

pub fn listeners() -> Vec<Listener> {
    let Ok(out) = Command::new("/usr/sbin/lsof")
        .args(["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn"])
        .output()
    else {
        return vec![];
    };
    parse_lsof(&String::from_utf8_lossy(&out.stdout))
}

/// `p123` starts a process, each `n127.0.0.1:80` is one of its sockets.
fn parse_lsof(text: &str) -> Vec<Listener> {
    let mut out: Vec<Listener> = vec![];
    let mut pid = 0;
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') {
            pid = p.parse().unwrap_or(0);
        } else if let Some((addr, port)) = line.strip_prefix('n').and_then(|n| n.rsplit_once(':')) {
            if let Ok(port) = port.parse() {
                let l = Listener {
                    pid,
                    addr: addr.trim_matches(['[', ']']).into(),
                    port,
                };
                if !out.contains(&l) {
                    out.push(l);
                }
            }
        }
    }
    out
}

pub fn command(exe: impl AsRef<OsStr>) -> Command {
    Command::new(exe)
}

fn run_open(args: &[&OsStr]) -> Result<()> {
    let out = Command::new("/usr/bin/open").args(args).output()?;
    if !out.status.success() {
        bail!("{}", String::from_utf8_lossy(&out.stderr).trim());
    }
    Ok(())
}

pub fn open(target: impl AsRef<OsStr>) -> Result<()> {
    run_open(&[target.as_ref()])
}

pub fn open_text(editor: &str, file: &Path) -> Result<()> {
    if editor.is_empty() {
        run_open(&["-t".as_ref(), file.as_os_str()])
    } else {
        run_open(&["-a".as_ref(), editor.as_ref(), file.as_os_str()])
    }
}

/// Runs this program again as root and waits for it. macOS asks for the password itself, so
/// MServer never sees or stores it.
pub fn run_elevated(args: &[&str]) -> Result<()> {
    let exe = std::env::current_exe()?;
    let quote = |s: &str| format!("'{}'", s.replace('\'', "'\\''"));
    let mut cmd = quote(&exe.to_string_lossy());
    for a in args {
        cmd += " ";
        cmd += &quote(a);
    }
    let script = format!(
        "do shell script \"{}\" with administrator privileges",
        cmd.replace('\\', "\\\\").replace('"', "\\\"")
    );
    let out = Command::new("/usr/bin/osascript")
        .args(["-e", &script])
        .output()
        .context("osascript")?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        if err.contains("-128") {
            bail!(msg!("已取消授权", "Permission was not granted", "Autorisation refusée"));
        }
        bail!("{}", err.trim());
    }
    Ok(())
}

pub fn hosts_path() -> PathBuf {
    "/etc/hosts".into()
}

pub fn brew_prefix() -> PathBuf {
    let arm = Path::new("/opt/homebrew");
    if arm.join("bin/brew").exists() {
        arm.into()
    } else {
        "/usr/local".into()
    }
}

pub fn ui_language() -> &'static str {
    let out = Command::new("/usr/bin/defaults")
        .args(["read", "-g", "AppleLanguages"])
        .output();
    let text = out
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
        .unwrap_or_default();
    match text.split('"').nth(1).unwrap_or("").get(..2) {
        Some("zh") => "zh",
        Some("fr") => "fr",
        _ => "en",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lsof_output() {
        let l = parse_lsof("p12\nf3\nn*:80\nf4\nn*:80\np13\nf9\nn[::1]:3306\n");
        assert_eq!(l.len(), 2);
        assert_eq!((l[1].pid, l[1].addr.as_str(), l[1].port), (13, "::1", 3306));
    }
}

/// Whether macOS shows applications in dark colours.
pub fn dark_mode() -> bool {
    Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "Dark")
}

pub fn attach_console() {}

/// Opening a running bundle only activates it, and needs no permission.
pub fn to_front() {
    if let Some(bundle) = std::env::current_exe()
        .ok()
        .as_deref()
        .and_then(|p| p.ancestors().nth(3))
    {
        if bundle.extension().is_some_and(|e| e == "app") {
            let _ = Command::new("open").arg(bundle).spawn();
        }
    }
}
