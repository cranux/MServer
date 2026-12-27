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
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Diagnostics::Debug::{SetErrorMode, SEM_FAILCRITICALERRORS};
use windows_sys::Win32::System::Diagnostics::ToolHelp::*;
use windows_sys::Win32::System::Environment::ExpandEnvironmentStringsW;
use windows_sys::Win32::System::ProcessStatus::K32EnumProcesses;
use windows_sys::Win32::System::Services::*;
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

/// Replaces %NAME% by the value of that environment variable.
pub fn expand(text: &str) -> OsString {
    let from = wide(text);
    unsafe {
        let len = ExpandEnvironmentStringsW(from.as_ptr(), null_mut(), 0);
        let mut buf = vec![0u16; len as usize];
        let n = ExpandEnvironmentStringsW(from.as_ptr(), buf.as_mut_ptr(), len) as usize;
        OsString::from_wide(&buf[..n.clamp(1, buf.len().max(1)) - 1])
    }
}

/// The arguments (without the program) and working folder another process was started with.
pub fn started_with(pid: u32) -> Option<(Vec<String>, PathBuf)> {
    #[repr(C)]
    struct Basic {
        exit: usize,
        peb: usize,
        rest: [usize; 4],
    }
    #[link(name = "ntdll")]
    extern "system" {
        fn NtQueryInformationProcess(h: HANDLE, class: i32, out: *mut c_void, size: u32, used: *mut u32) -> i32;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid);
        if h.is_null() {
            return None;
        }
        let h = Handle(h);
        let read = |at: usize, size: usize| -> Option<Vec<u8>> {
            let mut b = vec![0u8; size];
            let mut n = 0;
            let ok = ReadProcessMemory(h.0, at as *const c_void, b.as_mut_ptr() as *mut c_void, size, &mut n);
            (ok != 0 && n == size).then_some(b)
        };
        let number = |at: usize| Some(usize::from_le_bytes(read(at, size_of::<usize>())?.try_into().ok()?));
        // A UNICODE_STRING: length in bytes, then the address of the text.
        let text = |at: usize| -> Option<OsString> {
            let len = u16::from_le_bytes(read(at, 2)?.try_into().ok()?) as usize;
            let bytes = read(number(at + 8)?, len)?;
            let units: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|c| u16::from_le_bytes(*c))
                .collect();
            Some(OsString::from_wide(&units))
        };
        let mut info: Basic = std::mem::zeroed();
        let size = size_of::<Basic>() as u32;
        if NtQueryInformationProcess(h.0, 0, &mut info as *mut _ as *mut c_void, size, null_mut()) != 0 {
            return None;
        }
        // Offsets in 64-bit PEB and RTL_USER_PROCESS_PARAMETERS, unchanged since Windows Vista.
        let params = number(info.peb + 0x20)?;
        let cwd = PathBuf::from(text(params + 0x38)?);
        let line = text(params + 0x70)?;
        let mut n = 0;
        let list = CommandLineToArgvW(wide(&line).as_ptr(), &mut n);
        if list.is_null() {
            return None;
        }
        let args = (1..n as usize)
            .map(|i| {
                let p = *list.add(i);
                let len = (0..).take_while(|k| *p.add(*k) != 0).count();
                String::from_utf16_lossy(std::slice::from_raw_parts(p, len))
            })
            .collect();
        LocalFree(list as _);
        Some((args, cwd))
    }
}

/// A Windows service that runs a program of its own.
pub struct WinService {
    pub name: String,
    /// Its full command line.
    pub command: String,
}

pub fn services() -> Vec<WinService> {
    use winreg::enums::*;
    let Ok(all) = winreg::RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey("SYSTEM\\CurrentControlSet\\Services") else {
        return vec![];
    };
    all.enum_keys()
        .flatten()
        .filter_map(|name| {
            let k = all.open_subkey(&name).ok()?;
            // 0x10 and 0x20: programs, as opposed to drivers.
            (k.get_value::<u32, _>("Type").ok()? & 0x30 != 0).then_some(())?;
            let command: String = k.get_value("ImagePath").ok()?;
            Some(WinService {
                command: expand(&command).to_string_lossy().into_owned(),
                name,
            })
        })
        .collect()
}

struct ScHandle(SC_HANDLE);
impl Drop for ScHandle {
    fn drop(&mut self) {
        unsafe { CloseServiceHandle(self.0) };
    }
}

fn open_service(name: &str, access: u32) -> std::io::Result<ScHandle> {
    unsafe {
        let m = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if m.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        let m = ScHandle(m);
        let s = OpenServiceW(m.0, wide(name).as_ptr(), access);
        if s.is_null() {
            return Err(std::io::Error::last_os_error());
        }
        Ok(ScHandle(s))
    }
}

fn status_of(s: &ScHandle) -> std::io::Result<SERVICE_STATUS_PROCESS> {
    unsafe {
        let mut st: SERVICE_STATUS_PROCESS = std::mem::zeroed();
        let (size, mut used) = (size_of::<SERVICE_STATUS_PROCESS>() as u32, 0);
        if QueryServiceStatusEx(
            s.0,
            SC_STATUS_PROCESS_INFO,
            &mut st as *mut _ as *mut u8,
            size,
            &mut used,
        ) == 0
        {
            return Err(std::io::Error::last_os_error());
        }
        Ok(st)
    }
}

/// Process id of a running service; `None` while it is stopped.
pub fn service_pid(name: &str) -> Option<u32> {
    let st = status_of(&open_service(name, SERVICE_QUERY_STATUS).ok()?).ok()?;
    (st.dwCurrentState != SERVICE_STOPPED).then_some(st.dwProcessId)
}

/// Starts or stops a Windows service and waits until it has.
pub fn control_service(name: &str, start: bool) -> std::io::Result<()> {
    let right = if start { SERVICE_START } else { SERVICE_STOP };
    let s = open_service(name, right | SERVICE_QUERY_STATUS)?;
    let goal = if start { SERVICE_RUNNING } else { SERVICE_STOPPED };
    let ok = unsafe {
        if start {
            StartServiceW(s.0, 0, null())
        } else {
            let mut st: SERVICE_STATUS = std::mem::zeroed();
            ControlService(s.0, SERVICE_CONTROL_STOP, &mut st)
        }
    };
    if ok == 0 {
        let e = std::io::Error::last_os_error();
        let done = if start {
            ERROR_SERVICE_ALREADY_RUNNING
        } else {
            ERROR_SERVICE_NOT_ACTIVE
        };
        if e.raw_os_error() != Some(done as i32) {
            return Err(e);
        }
    }
    for _ in 0..300 {
        let st = status_of(&s)?;
        if st.dwCurrentState == goal {
            return Ok(());
        }
        if start && st.dwCurrentState == SERVICE_STOPPED {
            let code = match st.dwWin32ExitCode {
                ERROR_SERVICE_SPECIFIC_ERROR => st.dwServiceSpecificExitCode,
                c => c,
            };
            return Err(std::io::Error::from_raw_os_error(code as i32));
        }
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
    Err(std::io::ErrorKind::TimedOut.into())
}

/// Stops a service and removes it.
pub fn delete_service(name: &str) -> std::io::Result<()> {
    const DELETE: u32 = 0x0001_0000;
    // Asked for first, so that nothing is stopped without the right to remove it.
    let s = open_service(name, DELETE)?;
    control_service(name, false)?;
    if unsafe { DeleteService(s.0) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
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

/// A program together with everything it starts, all of which ends when this is dropped.
pub struct Group(#[allow(dead_code)] Option<Handle>, pub std::process::Child);

impl Drop for Group {
    fn drop(&mut self) {
        self.0 = None;
        let _ = self.1.kill();
        let _ = self.1.wait();
    }
}

pub fn spawn_group(c: &mut Command) -> std::io::Result<Group> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::JobObjects::*;
    let child = c.spawn()?;
    unsafe {
        let job = CreateJobObjectW(null(), null());
        if job.is_null() {
            return Ok(Group(None, child));
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let size = size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
        SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const c_void,
            size,
        );
        AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
        Ok(Group(Some(Handle(job)), child))
    }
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

/// Runs a program and waits for it. `None` if Windows asked the user for permission in vain.
fn shell_run(as_admin: bool, program: &Path, params: &str, show: SHOW_WINDOW_CMD) -> Result<Option<u32>> {
    let (verb, file, params) = (wide("runas"), wide(program), wide(params));
    unsafe {
        let mut info: SHELLEXECUTEINFOW = std::mem::zeroed();
        info.cbSize = size_of::<SHELLEXECUTEINFOW>() as u32;
        // Without the last one, Windows itself shows what went wrong, and waits for an answer.
        info.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI;
        if as_admin {
            info.lpVerb = verb.as_ptr();
        }
        info.lpFile = file.as_ptr();
        info.lpParameters = params.as_ptr();
        info.nShow = show;
        if ShellExecuteExW(&mut info) == 0 {
            if GetLastError() == ERROR_CANCELLED {
                return Ok(None);
            }
            let e = std::io::Error::last_os_error();
            return Err(e).with_context(|| program.display().to_string());
        }
        let h = Handle(info.hProcess);
        WaitForSingleObject(h.0, INFINITE);
        let mut code = 0;
        GetExitCodeProcess(h.0, &mut code);
        Ok(Some(code))
    }
}

/// Runs this program again as administrator and waits for it. Windows asks the user first.
pub fn run_elevated(args: &[&str]) -> Result<()> {
    let exe = std::env::current_exe()?;
    let params = args.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(" ");
    match shell_run(true, &exe, &params, SW_HIDE)? {
        Some(0) => Ok(()),
        None => bail!(msg!("已取消授权", "Permission was not granted", "Autorisation refusée")),
        Some(code) => bail!(msg!(
            "管理员操作失败（代码 {}）",
            "The administrator step failed (code {})",
            "L'étape administrateur a échoué (code {})",
            code
        )),
    }
}

/// Runs a program with its windows, as administrator if it wants that, and waits for it.
pub fn run_program(program: &Path, params: &str) -> Result<Option<u32>> {
    shell_run(false, program, params, SW_SHOWNORMAL)
}

/// Moves a file or folder to the Recycle Bin. Where there is none, Windows asks whether to delete
/// it for good.
pub fn trash(path: &Path) -> Result<()> {
    // A list, which another zero ends.
    let mut from = wide(path);
    from.push(0);
    let r = unsafe {
        let mut op: SHFILEOPSTRUCTW = std::mem::zeroed();
        op.wFunc = FO_DELETE;
        op.pFrom = from.as_ptr();
        op.fFlags = (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_WANTNUKEWARNING | FOF_NOERRORUI) as u16;
        SHFileOperationW(&mut op)
    };
    if r != 0 {
        // Mostly codes of its own, which nothing can put into words.
        bail!(msg!("错误码 {}", "error {}", "erreur {}", r));
    }
    Ok(())
}

/// `C:`, `D:` and so on, without removable and network drives.
pub fn fixed_drives() -> Vec<String> {
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (b'A'..=b'Z')
        .filter(|c| mask >> (c - b'A') & 1 == 1)
        .map(|c| format!("{}:", c as char))
        .filter(|d| unsafe { GetDriveTypeW(wide(format!("{d}\\")).as_ptr()) } == FIXED)
        .collect()
}

pub fn hosts_path() -> PathBuf {
    let root = std::env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
    Path::new(&root).join("System32\\drivers\\etc\\hosts")
}

pub fn brew_prefix() -> PathBuf {
    PathBuf::new()
}

pub fn macos_version() -> u32 {
    0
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

/// Whether whoever started this program reads what it prints, through a pipe or a file.
pub fn has_stdout() -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn GetStdHandle(which: u32) -> HANDLE;
    }
    const STD_OUTPUT_HANDLE: u32 = -11i32 as u32;
    let h = unsafe { GetStdHandle(STD_OUTPUT_HANDLE) };
    !h.is_null() && h != INVALID_HANDLE_VALUE
}

/// Fills `buf` from the system's generator of random numbers.
pub fn random_bytes(buf: &mut [u8]) -> Result<()> {
    use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
    let r = unsafe {
        BCryptGenRandom(
            null_mut(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            BCRYPT_USE_SYSTEM_PREFERRED_RNG,
        )
    };
    anyhow::ensure!(r == 0, "BCryptGenRandom {r:#x}");
    Ok(())
}

/// Puts text on the clipboard.
pub fn set_clipboard(text: &str) -> Result<()> {
    use windows_sys::Win32::System::DataExchange::*;
    use windows_sys::Win32::System::Memory::*;
    const CF_UNICODETEXT: u32 = 13;
    let w = wide(text);
    unsafe {
        // Another program may hold it for a moment.
        let mut tries = 20;
        while OpenClipboard(null_mut()) == 0 {
            tries -= 1;
            if tries == 0 {
                bail!(msg!(
                    "剪贴板正被其他程序占用",
                    "Another program holds the clipboard",
                    "Un autre programme occupe le presse-papiers"
                ));
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        EmptyClipboard();
        let mem = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2);
        let mut ok = false;
        if !mem.is_null() {
            let p = GlobalLock(mem) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                GlobalUnlock(mem);
                // From here on the memory belongs to the system.
                ok = !SetClipboardData(CF_UNICODETEXT, mem as HANDLE).is_null();
            }
            if !ok {
                GlobalFree(mem);
            }
        }
        CloseClipboard();
        anyhow::ensure!(ok, "SetClipboardData");
    }
    Ok(())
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

/// The code page Windows uses for programs that are not Unicode.
fn ansi_page() -> u32 {
    unsafe { windows_sys::Win32::Globalization::GetACP() }
}

pub fn ansi_name() -> String {
    match ansi_page() {
        936 => "GBK".into(),
        950 => "Big5".into(),
        932 => "Shift_JIS".into(),
        949 => "EUC-KR".into(),
        874 => "Windows-874".into(),
        p @ 1250..=1258 => format!("Windows-{p}"),
        p => format!("CP{p}"),
    }
}

/// Text in that code page, if all of it is valid there.
pub fn ansi_decode(bytes: &[u8]) -> Option<String> {
    use windows_sys::Win32::Globalization::{MultiByteToWideChar, CP_ACP, CP_UTF8, MB_ERR_INVALID_CHARS};
    if ansi_page() == CP_UTF8 {
        return None;
    }
    if bytes.is_empty() {
        return Some(String::new());
    }
    let len = i32::try_from(bytes.len()).ok()?;
    unsafe {
        let n = MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, bytes.as_ptr(), len, null_mut(), 0);
        if n <= 0 {
            return None;
        }
        let mut w = vec![0u16; n as usize];
        let n = MultiByteToWideChar(CP_ACP, MB_ERR_INVALID_CHARS, bytes.as_ptr(), len, w.as_mut_ptr(), n);
        w.truncate(usize::try_from(n).ok().filter(|&n| n > 0)?);
        String::from_utf16(&w).ok()
    }
}

/// The text in that code page, if it has every character.
pub fn ansi_encode(text: &str) -> Option<Vec<u8>> {
    use windows_sys::Win32::Globalization::{WideCharToMultiByte, CP_ACP, WC_NO_BEST_FIT_CHARS};
    let w: Vec<u16> = text.encode_utf16().collect();
    if w.is_empty() {
        return Some(vec![]);
    }
    let len = i32::try_from(w.len()).ok()?;
    let mut lost: windows_sys::core::BOOL = 0;
    unsafe {
        let n = WideCharToMultiByte(
            CP_ACP,
            WC_NO_BEST_FIT_CHARS,
            w.as_ptr(),
            len,
            null_mut(),
            0,
            null(),
            &mut lost,
        );
        if n <= 0 || lost != 0 {
            return None;
        }
        let mut out = vec![0u8; n as usize];
        let n = WideCharToMultiByte(
            CP_ACP,
            WC_NO_BEST_FIT_CHARS,
            w.as_ptr(),
            len,
            out.as_mut_ptr(),
            n,
            null(),
            &mut lost,
        );
        if n <= 0 || lost != 0 {
            return None;
        }
        out.truncate(n as usize);
        Some(out)
    }
}
