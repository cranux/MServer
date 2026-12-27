use super::{is_app_bundle_or_name, merge, parse_netstat, Listener, Proc};
use anyhow::{bail, Context, Result};
use std::ffi::{c_void, OsStr};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::OnceLock;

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

/// The arguments (without the program) and working folder another process was started with.
pub fn started_with(pid: u32) -> Option<(Vec<String>, PathBuf)> {
    let mut mib = [libc::CTL_KERN, libc::KERN_PROCARGS2, pid as i32];
    let mut size = 1 << 20;
    let mut buf = vec![0u8; size];
    let cwd = unsafe {
        let r = libc::sysctl(
            mib.as_mut_ptr(),
            3,
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
            std::ptr::null_mut(),
            0,
        );
        if r != 0 {
            return None;
        }
        let mut info: libc::proc_vnodepathinfo = std::mem::zeroed();
        let want = size_of::<libc::proc_vnodepathinfo>() as i32;
        let got = libc::proc_pidinfo(
            pid as i32,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            &mut info as *mut _ as *mut c_void,
            want,
        );
        if got != want {
            return None;
        }
        let path = std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr() as *const libc::c_char);
        PathBuf::from(OsStr::from_bytes(path.to_bytes()))
    };
    Some((parse_procargs(&buf[..size])?, cwd))
}

/// The number of arguments, the program's path, zeros, then the arguments themselves.
fn parse_procargs(b: &[u8]) -> Option<Vec<String>> {
    let count = u32::from_ne_bytes(b.get(..4)?.try_into().ok()?) as usize;
    let rest = &b[4..];
    let path = rest.iter().position(|c| *c == 0)?;
    let first = path + rest[path..].iter().position(|c| *c != 0)?;
    let mut args = rest[first..]
        .split(|c| *c == 0)
        .map(|a| String::from_utf8_lossy(a).into_owned());
    args.next()?;
    Some(args.take(count.saturating_sub(1)).collect())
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

/// `lsof` knows every process that shares a socket, but only of this user; `netstat` knows the
/// sockets of all users.
pub fn listeners() -> Vec<Listener> {
    let print = |program: &str, args: &[&str]| {
        let out = Command::new(program).args(args).output();
        out.map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    };
    merge(
        parse_lsof(&print("/usr/sbin/lsof", &["-nP", "-iTCP", "-sTCP:LISTEN", "-Fpn"])),
        parse_netstat(&print("/usr/sbin/netstat", &["-anv", "-p", "tcp"])),
    )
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

/// A program together with everything it starts, all of which ends when this is dropped.
pub struct Group(i32, pub std::process::Child);

impl Drop for Group {
    fn drop(&mut self) {
        unsafe { libc::kill(-self.0, libc::SIGKILL) };
        let _ = self.1.wait();
    }
}

pub fn spawn_group(c: &mut Command) -> std::io::Result<Group> {
    use std::os::unix::process::CommandExt;
    let child = c.process_group(0).spawn()?;
    Ok(Group(child.id() as i32, child))
}

/// Like [`spawn_group`], and without the terminal MServer may have been started from, which an
/// interactive shell would wait for.
pub fn spawn_session(c: &mut Command) -> std::io::Result<Group> {
    use std::os::unix::process::CommandExt;
    unsafe {
        c.pre_exec(|| match libc::setsid() {
            -1 => Err(std::io::Error::last_os_error()),
            _ => Ok(()),
        });
    }
    let child = c.spawn()?;
    Ok(Group(child.id() as i32, child))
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
        return run_open(&["-t".as_ref(), file.as_os_str()]);
    }
    if is_app_bundle_or_name(editor) {
        return run_open(&["-a".as_ref(), editor.as_ref(), file.as_os_str()]);
    }
    if !Path::new(editor).is_file() {
        bail!("{editor} {}", msg!("不存在", "does not exist", "n'existe pas"));
    }
    // A command such as `code` or `zed`, some of which stay until the file is closed.
    let mut child = Command::new(editor)
        .arg(file)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .with_context(|| editor.to_string())?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

pub fn trash(path: &Path) -> Result<()> {
    use objc2_foundation::{NSFileManager, NSURL};
    let url = NSURL::from_file_path(path).context("path")?;
    NSFileManager::defaultManager()
        .trashItemAtURL_resultingItemURL_error(&url, None)
        .map_err(|e| anyhow::anyhow!("{}", e.localizedDescription()))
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

/// The major version, such as 15; 0 if macOS does not say.
pub fn macos_version() -> u32 {
    static VERSION: OnceLock<u32> = OnceLock::new();
    *VERSION.get_or_init(|| {
        let out = Command::new("/usr/bin/sw_vers").arg("-productVersion").output();
        let text = out
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default();
        text.trim().split('.').next().and_then(|v| v.parse().ok()).unwrap_or(0)
    })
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

/// Whether macOS shows applications in dark colours.
pub fn dark_mode() -> bool {
    Command::new("defaults")
        .args(["read", "-g", "AppleInterfaceStyle"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "Dark")
}

pub fn attach_console() {}

pub fn has_stdout() -> bool {
    true
}

/// Fills `buf` from the system's generator of random numbers.
pub fn random_bytes(buf: &mut [u8]) -> Result<()> {
    use std::io::Read;
    std::fs::File::open("/dev/urandom")?.read_exact(buf)?;
    Ok(())
}

/// Puts text on the clipboard.
pub fn set_clipboard(text: &str) -> Result<()> {
    use std::io::Write;
    let mut child = Command::new("pbcopy")
        .env("LANG", "en_US.UTF-8")
        .stdin(std::process::Stdio::piped())
        .spawn()?;
    child.stdin.take().context("pbcopy")?.write_all(text.as_bytes())?;
    anyhow::ensure!(child.wait()?.success(), "pbcopy");
    Ok(())
}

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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn process_arguments() {
        let raw = b"\x03\0\0\0/bin/x\0\0\0\0x\0-c\0my file\0HOME=/\0";
        assert_eq!(parse_procargs(raw).unwrap(), ["-c", "my file"]);
    }

    #[test]
    fn lsof_output() {
        let l = parse_lsof("p12\nf3\nn*:80\nf4\nn*:80\np13\nf9\nn[::1]:3306\n");
        assert_eq!(l.len(), 2);
        assert_eq!((l[1].pid, l[1].addr.as_str(), l[1].port), (13, "::1", 3306));
    }

    #[test]
    fn this_mac_has_a_version() {
        assert!(macos_version() >= 11, "{}", macos_version());
    }
}

/// Only Windows has a code page of its own for older programs.
pub fn ansi_name() -> String {
    String::new()
}

pub fn ansi_decode(_bytes: &[u8]) -> Option<String> {
    None
}

pub fn ansi_encode(_text: &str) -> Option<Vec<u8>> {
    None
}
