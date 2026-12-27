//! The launcher behind `node`, `npm` and the like in MServer's `bin` folder: finds the version the
//! current folder uses, and becomes that program. Compiled by `build.rs`, standard library only.

#[path = "../src/node/choose.rs"]
#[allow(dead_code)]
mod choose;

use choose::*;
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let args: Vec<OsString> = std::env::args_os().collect();
    match run(&args) {
        Ok(code) => std::process::exit(code),
        Err(e) => {
            eprintln!("MServer: {e}");
            std::process::exit(1);
        }
    }
}

fn run(args: &[OsString]) -> Result<i32, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let bin = exe.parent().ok_or("no folder")?;
    let root = bin.parent().ok_or("no data folder")?;
    // Unix keeps the name it was called by in the first argument.
    let called = if cfg!(windows) {
        exe.clone()
    } else {
        args.first().map(PathBuf::from).unwrap_or_else(|| exe.clone())
    };
    let name = called.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let name = name.strip_suffix(std::env::consts::EXE_SUFFIX).unwrap_or(&name);
    let rest = args.get(1..).unwrap_or_default();

    let config = Config::parse(&std::fs::read_to_string(conf_file(root)).unwrap_or_default());
    let say = |zh: String, en: String, fr: String| match config.lang.as_str() {
        "zh" => zh,
        "fr" => fr,
        _ => en,
    };
    let here = std::env::current_dir().unwrap_or_default();
    let Some((spec, from)) = wanted(&config, &here) else {
        // No version chosen: stay out of the way of another Node on this computer.
        let program = next_on_path(name, bin).ok_or_else(|| {
            say(
                "还没有选择 Node 版本，请在 MServer 的 Node 页面设置全局版本。".into(),
                "No Node version is chosen; set a global one on MServer's Node page.".into(),
                "Aucune version de Node choisie ; définissez-en une sur la page Node de MServer.".into(),
            )
        })?;
        let mut c = Command::new(program);
        c.args(rest);
        return start(c, false);
    };
    let Some(node) = find(root, &config, &spec) else {
        let from = if from.as_os_str().is_empty() {
            say("全局版本".into(), "the global version".into(), "version globale".into())
        } else {
            from.display().to_string()
        };
        if is_folder(&spec) {
            return Err(say(
                format!("{spec} 里没有 Node（{from}）。请在 MServer 的 Node 页面另选一个。"),
                format!("There is no Node in {spec} ({from}); choose another one on MServer's Node page."),
                format!("Aucun Node dans {spec} ({from}) ; choisissez-en un autre sur la page Node de MServer."),
            ));
        }
        return Err(say(
            format!("需要 Node {spec}（{from}），但没有安装。请在 MServer 的 Node 页面安装。"),
            format!("Node {spec} is needed ({from}) but not installed; install it on MServer's Node page."),
            format!("Node {spec} est requis ({from}) mais absent ; installez-le depuis la page Node de MServer."),
        ));
    };
    let version = &node.version;
    // What other Nodes install globally is somewhere else on PATH.
    let elsewhere = || next_on_path(name, bin).filter(|_| !node.own).map(|p| (p, vec![]));
    let Some((program, lead)) = target(&node.commands, name).or_else(elsewhere) else {
        return Err(say(
            format!("Node {version} 没有安装 {name}，可以运行：npm install -g {name}"),
            format!("{name} is not installed for Node {version}; try: npm install -g {name}"),
            format!("{name} n'est pas installé pour Node {version} ; essayez : npm install -g {name}"),
        ));
    };
    let mut c = Command::new(program);
    c.args(lead).args(rest);
    // Whatever it starts gets the same version.
    let old = std::env::var_os("PATH").unwrap_or_default();
    let dirs = std::iter::once(node.commands.clone()).chain(std::env::split_paths(&old));
    if let Ok(path) = std::env::join_paths(dirs) {
        c.env("PATH", path);
    }
    let global = rest
        .iter()
        .any(|a| a == "-g" || a == "--global" || a == "--location=global");
    let relink = (name == "npm" && global) || name == "corepack";
    let code = start(c, relink)?;
    if relink {
        let _ = link_commands(root, &exe);
    }
    Ok(code)
}

/// The program to run for a command, and the arguments that come before the user's.
#[cfg(windows)]
fn target(dir: &Path, name: &str) -> Option<(PathBuf, Vec<OsString>)> {
    let node = dir.join("node.exe");
    if name.eq_ignore_ascii_case("node") {
        return Some((node, vec![]));
    }
    let modules = dir.join("node_modules");
    let script = match name.to_ascii_lowercase().as_str() {
        n @ ("npm" | "npx") => {
            let cli = Path::new("npm\\bin").join(format!("{n}-cli.js"));
            let newer = global_folder(&modules).map(|g| g.join("node_modules").join(&cli));
            newer.filter(|f| f.is_file()).or(Some(modules.join(cli)))
        }
        "corepack" => Some(modules.join("corepack\\dist\\corepack.js")),
        _ => None,
    };
    if let Some(s) = script.filter(|s| s.is_file()) {
        return Some((node, vec![s.into()]));
    }
    let cmd = dir.join(format!("{name}.cmd"));
    let text = std::fs::read_to_string(&cmd).ok()?;
    // Going around cmd.exe keeps every argument intact, and Ctrl+C from asking about a batch job.
    let script = text.lines().rev().find_map(|l| {
        let (_, tail) = l.rsplit_once("\"%dp0%\\")?;
        let file = dir.join(tail.split('"').next()?);
        let ext = file.extension()?.to_string_lossy().to_ascii_lowercase();
        (matches!(ext.as_str(), "js" | "cjs" | "mjs") && file.is_file()).then_some(file)
    });
    Some(match script {
        Some(s) => (node, vec![s.into()]),
        None => (cmd, vec![]),
    })
}

/// Where the npm of Node's installer keeps global packages, a newer npm among them. It is set in a
/// file beside npm, as in `prefix=${APPDATA}\npm`.
#[cfg(windows)]
fn global_folder(modules: &Path) -> Option<PathBuf> {
    let text = std::fs::read_to_string(modules.join("npm\\npmrc")).ok()?;
    let value = text.lines().find_map(|l| l.trim().strip_prefix("prefix"))?;
    let value = value.trim_start().strip_prefix('=')?.trim();
    let path = match value.strip_prefix("${").and_then(|v| v.split_once('}')) {
        Some((variable, rest)) => std::env::var(variable).ok()? + rest,
        None => value.into(),
    };
    Some(path.into())
}

#[cfg(unix)]
fn target(dir: &Path, name: &str) -> Option<(PathBuf, Vec<OsString>)> {
    let p = dir.join(name);
    p.exists().then_some((p, vec![]))
}

fn next_on_path(name: &str, own: &Path) -> Option<PathBuf> {
    let endings: &[&str] = if cfg!(windows) { &[".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(&std::env::var_os("PATH")?)
        .filter(|d| !same_dir(d, own))
        .find_map(|d| {
            endings
                .iter()
                .map(|e| d.join(format!("{name}{e}")))
                .find(|p| p.is_file())
        })
}

#[cfg(unix)]
fn start(mut c: Command, wait: bool) -> Result<i32, String> {
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    let program = c.get_program().to_string_lossy().into_owned();
    if !wait {
        // Replaces this process, so signals and exit codes need no care.
        return Err(format!("{program}: {}", c.exec()));
    }
    let s = c.status().map_err(|e| format!("{program}: {e}"))?;
    Ok(s.code().unwrap_or(128 + s.signal().unwrap_or(0)))
}

#[cfg(windows)]
fn start(mut c: Command, _wait: bool) -> Result<i32, String> {
    use std::os::windows::io::AsRawHandle;
    let program = c.get_program().to_string_lossy().into_owned();
    // The program itself decides what Ctrl+C means.
    unsafe { win::SetConsoleCtrlHandler(Some(win::ignore), 1) };
    let mut child = c.spawn().map_err(|e| format!("{program}: {e}"))?;
    // Ending this launcher ends the program too, as if there were only one process.
    unsafe {
        let job = win::CreateJobObjectW(std::ptr::null(), std::ptr::null());
        let mut limits = win::Limits {
            times: [0; 2],
            flags: win::KILL_ON_JOB_CLOSE | win::SILENT_BREAKAWAY_OK,
            pad: 0,
            rest: [0; 15],
        };
        win::SetInformationJobObject(
            job,
            win::EXTENDED_LIMITS,
            &mut limits as *mut _ as *mut _,
            size_of::<win::Limits>() as u32,
        );
        win::AssignProcessToJobObject(job, child.as_raw_handle());
    }
    let s = child.wait().map_err(|e| format!("{program}: {e}"))?;
    Ok(s.code().unwrap_or(1))
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;

    pub const EXTENDED_LIMITS: i32 = 9;
    pub const KILL_ON_JOB_CLOSE: u32 = 0x2000;
    /// Programs started by the program are not tied to this launcher.
    pub const SILENT_BREAKAWAY_OK: u32 = 0x1000;

    /// JOBOBJECT_EXTENDED_LIMIT_INFORMATION on 64-bit Windows; only the flags matter here.
    #[repr(C)]
    pub struct Limits {
        pub times: [i64; 2],
        pub flags: u32,
        pub pad: u32,
        pub rest: [u64; 15],
    }

    pub unsafe extern "system" fn ignore(_: u32) -> i32 {
        1
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
        pub fn CreateJobObjectW(security: *const c_void, name: *const u16) -> *mut c_void;
        pub fn SetInformationJobObject(job: *mut c_void, class: i32, info: *mut c_void, size: u32) -> i32;
        pub fn AssignProcessToJobObject(job: *mut c_void, process: *mut c_void) -> i32;
    }
}
