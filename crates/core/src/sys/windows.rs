use super::{Listener, Proc};
use anyhow::{bail, Context, Result};
use std::ffi::{c_void, OsStr, OsString};
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::Networking::WinSock::{AF_INET, AF_INET6};
use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Shell::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

const CREATE_NO_WINDOW_FLAG: u32 = 0x0800_0000;

pub fn wide(s: impl AsRef<OsStr>) -> Vec<u16> {
    s.as_ref().encode_wide().chain(Some(0)).collect()
}

struct Handle(HANDLE);
impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

/// Missing DLLs then end a child with an exit code we can explain, not a system dialog.
pub fn init() {
    unsafe { SetErrorMode(SEM_FAILCRITICALERRORS) };
}

/// Only the ids: far cheaper than [`processes`], enough to see whether anything started or ended.
pub fn process_ids() -> Vec<u32> {
    let mut ids = vec![0u32; 1024];
    loop {
        let mut used = 0;
        let size = (ids.len() * 4) as u32;
        if unsafe { K32EnumProcesses(ids.as_mut_ptr(), size, &mut used) } == 0 {
            return vec![];
        }
        if used < size {
            ids.truncate(used as usize / 4);
            return ids;
        }
        ids.resize(ids.len() * 2, 0);
    }
}

/// Running processes whose file name passes `want`. Paths are only looked up for those, which
/// keeps polling cheap.
pub fn processes(want: &dyn Fn(&str) -> bool) -> Vec<Proc> {
    let mut out = vec![];
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap == INVALID_HANDLE_VALUE {
            return out;
        }
        let snap = Handle(snap);
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        let mut ok = Process32FirstW(snap.0, &mut e);
        while ok != 0 {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(e.szExeFile.len());
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            if want(&name) {
                out.push(Proc {
                    pid: e.th32ProcessID,
                    parent: e.th32ParentProcessID,
                    path: path_of(e.th32ProcessID).unwrap_or_else(|| name.into()),
                });
            }
            ok = Process32NextW(snap.0, &mut e);
        }
    }
    out
}

pub fn path_of(pid: u32) -> Option<PathBuf> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let h = Handle(h);
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        (QueryFullProcessImageNameW(h.0, 0, buf.as_mut_ptr(), &mut len) != 0)
            .then(|| OsString::from_wide(&buf[..len as usize]).into())
    }
}

pub fn alive(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if h.is_null() {
            // Exists, but belongs to somebody we may not touch.
            return GetLastError() == ERROR_ACCESS_DENIED;
        }
        let h = Handle(h);
        WaitForSingleObject(h.0, 0) == WAIT_TIMEOUT
    }
}

/// Ends one process at once.
pub fn terminate(pid: u32) -> bool {
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h.is_null() {
            return false;
        }
        let h = Handle(h);
        TerminateProcess(h.0, 1) != 0
    }
}

/// Signals a named event another process waits on; mysqld shuts down cleanly this way.
pub fn signal_event(name: &str) -> bool {
    unsafe {
        let h = OpenEventW(EVENT_MODIFY_STATE, 0, wide(name).as_ptr());
        if h.is_null() {
            return false;
        }
        let h = Handle(h);
        SetEvent(h.0) != 0
    }
}

pub fn listeners() -> Vec<Listener> {
    let mut out = vec![];
    unsafe {
        let port = |p: u32| u16::from_be(p as u16);
        if let Some(buf) = tcp_table(AF_INET as u32) {
            let t = buf.as_ptr() as *const MIB_TCPTABLE_OWNER_PID;
            let rows = std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize);
            for r in rows {
                out.push(Listener {
                    pid: r.dwOwningPid,
                    addr: std::net::Ipv4Addr::from(r.dwLocalAddr.to_ne_bytes()).to_string(),
                    port: port(r.dwLocalPort),
                });
            }
        }
        if let Some(buf) = tcp_table(AF_INET6 as u32) {
            let t = buf.as_ptr() as *const MIB_TCP6TABLE_OWNER_PID;
            let rows = std::slice::from_raw_parts((*t).table.as_ptr(), (*t).dwNumEntries as usize);
            for r in rows {
                out.push(Listener {
                    pid: r.dwOwningPid,
                    addr: std::net::Ipv6Addr::from(r.ucLocalAddr).to_string(),
                    port: port(r.dwLocalPort),
                });
            }
        }
    }
    out
}

/// The raw table, in a buffer aligned for the structures inside it.
unsafe fn tcp_table(family: u32) -> Option<Vec<u64>> {
    let mut size = 0u32;
    GetExtendedTcpTable(null_mut(), &mut size, 0, family, TCP_TABLE_OWNER_PID_LISTENER, 0);
    // The table can grow between the two calls.
    for _ in 0..4 {
        let mut buf = vec![0u64; size as usize / 8 + 64];
        size = (buf.len() * 8) as u32;
        let r = GetExtendedTcpTable(
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
            0,
            family,
            TCP_TABLE_OWNER_PID_LISTENER,
            0,
        );
        if r == NO_ERROR {
            return Some(buf);
        }
        if r != ERROR_INSUFFICIENT_BUFFER {
            return None;
        }
    }
    None
}

/// Runs without a console window.
pub fn command(exe: impl AsRef<OsStr>) -> Command {
    use std::os::windows::process::CommandExt;
    let mut c = Command::new(exe);
    c.creation_flags(CREATE_NO_WINDOW_FLAG);
    c
}

/// Opens a file, folder or address with whatever the user has set up for it.
pub fn open(target: impl AsRef<OsStr>) -> Result<()> {
    let t = target.as_ref();
    let r = unsafe {
        ShellExecuteW(
            null_mut(),
            wide("open").as_ptr(),
            wide(t).as_ptr(),
            null(),
            null(),
            SW_SHOWNORMAL,
        )
    } as isize;
    if r <= 32 {
        bail!(msg!(
            "无法打开 {}（错误码 {}）",
            "Cannot open {} (error {})",
            "Impossible d'ouvrir {} (erreur {})",
            t.to_string_lossy(),
            r
        ));
    }
    Ok(())
}

pub fn open_text(editor: &str, file: &Path) -> Result<()> {
    let editor = if editor.is_empty() { "notepad.exe" } else { editor };
    Command::new(editor)
        .arg(file)
        .spawn()
        .with_context(|| editor.to_string())?;
    Ok(())
}

/// Runs this program again as administrator and waits for it. Windows asks the user first.
pub fn run_elevated(args: &[&str]) -> Result<()> {
    let exe = std::env::current_exe()?;
    let params = args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ");
    unsafe {
        let (verb, file, params) = (wide("runas"), wide(&exe), wide(params));
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        info.fMask = SEE_MASK_NOCLOSEPROCESS;
        info.lpVerb = verb.as_ptr();
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = SW_HIDE;
        if ShellExecuteExW(&mut info) == 0 {
            if GetLastError() == ERROR_CANCELLED {
                bail!(msg!("已取消授权", "Permission was not granted", "Autorisation refusée"));
            }
            return Err(std::io::Error::last_os_error().into());
        }
        let h = Handle(info.hProcess);
        WaitForSingleObject(h.0, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(h.0, &mut code);
        if code != 0 {
            bail!(msg!(
                "管理员操作失败（代码 {}）",
                "The administrator step failed (code {})",
                "L'étape administrateur a échoué (code {})",
                code
            ));
        }
    }
    Ok(())
}

pub fn hosts_path() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32\\drivers\\etc\\hosts")
}

pub fn brew_prefix() -> PathBuf {
    PathBuf::new()
}

/// Whether the interface language is Chinese, French or something else.
pub fn ui_language() -> &'static str {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
    }
    match unsafe { GetUserDefaultUILanguage() } & 0x3ff {
        0x04 => "zh",
        0x0c => "fr",
        _ => "en",
    }
}

/// Tells Explorer that environment variables changed, so new terminals see them.
pub fn broadcast_env_change() {
    let name = wide("Environment");
    unsafe {
        let mut r = 0;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            name.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            1000,
            &mut r,
        );
    }
}

/// Whether Windows shows applications in dark colours.
pub fn dark_mode() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize")
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .is_ok_and(|light| light == 0)
}

/// Lets a program without a console answer on the one it was started from.
pub fn attach_console() {
    #[link(name = "kernel32")]
    extern "system" {
        fn AttachConsole(process: u32) -> i32;
    }
    unsafe { AttachConsole(u32::MAX) };
}

/// Brings this program's window to the front.
pub fn to_front() {
    unsafe extern "system" fn found(w: HWND, _: LPARAM) -> i32 {
        let mut pid = 0;
        GetWindowThreadProcessId(w, &mut pid);
        if pid == std::process::id() && IsWindowVisible(w) != 0 {
            SetForegroundWindow(w);
            return 0;
        }
        1
    }
    unsafe { EnumWindows(Some(found), 0) };
}
