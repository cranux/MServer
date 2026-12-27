//! The launcher behind `node`, `npm`, `python`, `java` and the like in MServer's `bin` folder: finds
//! the version the current folder uses, and becomes that program. Compiled by `build.rs`, standard
//! library only.

#[path = "../src/node/choose.rs"]
#[allow(dead_code)]
mod node_choose;
#[path = "../src/python/choose.rs"]
#[allow(dead_code)]
mod python_choose;
#[path = "../src/conda/choose.rs"]
#[allow(dead_code)]
mod conda_choose;
#[path = "../src/java/choose.rs"]
#[allow(dead_code)]
mod java_choose;

// Where they find each other in MServer.
mod node {
    pub(crate) use crate::node_choose as choose;
}
mod python {
    pub(crate) use crate::python_choose as choose;
}
mod conda {
    pub(crate) use crate::conda_choose as choose;
}
mod java {
    pub(crate) use crate::java_choose as choose;
}

use node::choose::*;
use python::choose::Wanted;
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
    if python::choose::commands(root).contains(&name) {
        return if python::choose::UV.contains(&name) {
            run_uv(root, &exe, name, rest)
        } else {
            run_python(root, bin, name, rest)
        };
    }
    if java::choose::commands(root).contains(&name) {
        return run_java(root, bin, name, rest);
    }
    if name == conda::choose::MICROMAMBA {
        let mut c = Command::new(conda::choose::own_program(root).ok_or("micromamba")?);
        c.args(rest);
        if std::env::var_os(conda::choose::ROOT).is_none() {
            c.env(conda::choose::ROOT, conda::choose::own_root(root));
        }
        return start(c, false);
    }

    let config = Config::parse(&std::fs::read_to_string(conf_file(root)).unwrap_or_default());
    let say = |zh, en, fr| say(&config.lang, zh, en, fr);
    let here = std::env::current_dir().unwrap_or_default();
    let Some((spec, from)) = wanted(&config, &here) else {
        let missing = say(
            "还没有选择 Node 版本，请在 MServer 的 Node 页面设置全局版本。".into(),
            "No Node version is chosen; set a global one on MServer's Node page.".into(),
            "Aucune version de Node choisie ; définissez-en une sur la page Node de MServer.".into(),
        );
        return pass_on(bin, name, rest, missing);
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
    put_first(&mut c, &[node.commands]);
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

fn say(lang: &str, zh: String, en: String, fr: String) -> String {
    match lang {
        "zh" => zh,
        "fr" => fr,
        _ => en,
    }
}

/// No version is chosen: stays out of the way of another one on this computer.
fn pass_on(bin: &Path, name: &str, rest: &[OsString], missing: String) -> Result<i32, String> {
    let mut c = Command::new(next_on_path(name, bin).ok_or(missing)?);
    c.args(rest);
    start(c, false)
}

/// Whatever a program starts gets the same version.
fn put_first(c: &mut Command, dirs: &[PathBuf]) {
    let old = std::env::var_os("PATH").unwrap_or_default();
    let dirs = dirs.iter().cloned().chain(std::env::split_paths(&old));
    if let Ok(path) = std::env::join_paths(dirs) {
        c.env("PATH", path);
    }
}

/// `python` and `pip`, the latter as the module that belongs to that Python.
fn run_python(root: &Path, bin: &Path, name: &str, rest: &[OsString]) -> Result<i32, String> {
    use python::choose::*;
    let config = Config::parse(&std::fs::read_to_string(conf_file(root)).unwrap_or_default());
    let say = |zh, en, fr| say(&config.lang, zh, en, fr);
    let here = std::env::current_dir().unwrap_or_default();
    let mut c = match wanted(&config, &here) {
        None => {
            let missing = say(
                "还没有选择 Python 版本，请在 MServer 的 Python 页面设置全局版本。".into(),
                "No Python version is chosen; set a global one on MServer's Python page.".into(),
                "Aucune version de Python choisie ; définissez-en une sur la page Python de MServer.".into(),
            );
            return pass_on(bin, name, rest, missing);
        }
        Some(Wanted::Folder(env)) => {
            let python = program(&env).ok_or_else(|| {
                let env = env.display();
                say(
                    format!("conda 环境 {env} 里没有 Python。请在 MServer 的 Python 页面另选一个。"),
                    format!("The conda environment {env} has no Python; choose another one on MServer's Python page."),
                    format!("L'environnement conda {env} n'a pas de Python ; choisissez-en un autre sur la page Python de MServer."),
                )
            })?;
            let mut c = Command::new(python);
            put_first(&mut c, &conda::choose::path_dirs(&env));
            c.env("CONDA_PREFIX", &env);
            c
        }
        Some(Wanted::Version(spec, from)) => {
            let list = installed(&config.dir);
            let known = matching(&spec, &list).and_then(|p| program(&config.dir.join(&p.key)));
            let found = known.or_else(|| ask_uv(&config, root, bin, &spec));
            let python = found.ok_or_else(|| {
                let from = from.display();
                say(
                    format!("需要 Python {spec}（{from}），但没有安装。请在 MServer 的 Python 页面安装。"),
                    format!("Python {spec} is needed ({from}) but not installed; install it on MServer's Python page."),
                    format!("Python {spec} est requis ({from}) mais absent ; installez-le depuis la page Python de MServer."),
                )
            })?;
            let mut c = Command::new(&python);
            // Others may lie in a folder that is on PATH already, in the place it should have.
            if let Some(dir) = python.parent().filter(|d| d.starts_with(&config.dir)) {
                put_first(&mut c, &[dir.into()]);
            }
            c
        }
    };
    if name.starts_with("pip") {
        c.args(["-m", "pip"]);
    }
    c.args(rest);
    start(c, false)
}

fn run_java(root: &Path, bin: &Path, name: &str, rest: &[OsString]) -> Result<i32, String> {
    use java::choose::*;
    let config = Config::parse(&std::fs::read_to_string(conf_file(root)).unwrap_or_default());
    let say = |zh, en, fr| say(&config.lang, zh, en, fr);
    let here = std::env::current_dir().unwrap_or_default();
    let home = match wanted(&config, &here) {
        None => {
            let missing = say(
                "还没有选择 Java 版本，请在 MServer 的 Java 页面设置全局版本。".into(),
                "No Java version is chosen; set a global one on MServer's Java page.".into(),
                "Aucune version de Java choisie ; définissez-en une sur la page Java de MServer.".into(),
            );
            return pass_on(bin, name, rest, missing);
        }
        Some(Wanted::Folder(home)) if is_home(&home) => home,
        Some(Wanted::Folder(home)) => {
            let home = home.display();
            return Err(say(
                format!("{home} 里没有 Java。请在 MServer 的 Java 页面另选一个。"),
                format!("There is no Java in {home}; choose another one on MServer's Java page."),
                format!("Aucun Java dans {home} ; choisissez-en un autre sur la page Java de MServer."),
            ));
        }
        Some(Wanted::Version(spec, from)) => matching(&spec, &config.homes).ok_or_else(|| {
            let from = from.display();
            say(
                format!("需要 Java {spec}（{from}），但没有安装。请在 MServer 的 Java 页面安装。"),
                format!("Java {spec} is needed ({from}) but not installed; install it on MServer's Java page."),
                format!("Java {spec} est requis ({from}) mais absent ; installez-le depuis la page Java de MServer."),
            )
        })?,
    };
    let program = command(&home, name);
    if !program.is_file() {
        let home = home.display();
        return Err(say(
            format!("这个 Java 没有 {name}：{home}"),
            format!("This Java has no {name}: {home}"),
            format!("Ce Java n'a pas de {name} : {home}"),
        ));
    }
    let mut c = Command::new(program);
    c.args(rest);
    put_first(&mut c, &[home.join("bin")]);
    // Maven, Gradle and others go by this one.
    c.env("JAVA_HOME", &home);
    start(c, false)
}

/// uv understands more ways to write a version, and also knows Pythons that it did not install.
fn ask_uv(config: &python::choose::Config, root: &Path, bin: &Path, spec: &str) -> Option<PathBuf> {
    if !python::choose::is_version(spec) {
        return None;
    }
    // It must not ask this launcher.
    let path = std::env::var_os("PATH")?;
    let others = std::env::join_paths(std::env::split_paths(&path).filter(|d| !same_dir(d, bin))).ok()?;
    let out = Command::new(&config.uv)
        .args(["python", "find", "--system", "--no-project", "--no-python-downloads", "--", spec])
        .env("PATH", others)
        .env("UV_PYTHON_INSTALL_DIR", &config.dir)
        .current_dir(root)
        .stdin(std::process::Stdio::null())
        .output()
        .ok()?;
    let found = PathBuf::from(String::from_utf8_lossy(&out.stdout).trim());
    (out.status.success() && found.is_file()).then_some(found)
}

/// The uv MServer installed.
fn run_uv(root: &Path, launcher: &Path, name: &str, rest: &[OsString]) -> Result<i32, String> {
    use python::choose::*;
    let config = Config::parse(&std::fs::read_to_string(conf_file(root)).unwrap_or_default());
    let uv = own_uv(root, &config).ok_or("uv")?;
    let mut c = Command::new(beside(&uv, name));
    c.args(rest);
    // The first Python brings its commands along, and the last one takes them away.
    let relink = name == "uv" && rest.first().is_some_and(|a| a == "python");
    let code = start(c, relink)?;
    if relink {
        let _ = link_commands(root, launcher);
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
