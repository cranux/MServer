//! Starting, stopping and watching servers.

#[cfg(windows)]
use crate::redis;
use crate::settings::SITE_PHP;
use crate::{custom, mongodb, nginx, sys, taskboard, Kind, Paths, Settings};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::process::{ExitStatus, Stdio};
use std::sync::OnceLock;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub struct Service {
    pub name: String,
    pub label: String,
    pub custom: bool,
    pub kind: Kind,
    /// The folder "open directory" shows.
    pub dir: PathBuf,
    pub cwd: PathBuf,
    /// The server's own program; its state is judged by this.
    pub exe: PathBuf,
    /// A separate program that starts and stops the server, such as `pg_ctl`.
    pub control: Option<PathBuf>,
    pub start_args: Vec<String>,
    pub stop_args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub port: Option<u16>,
    /// Several services share one program (for example `node`), so the port tells them apart.
    pub by_port: bool,
    /// What the program, an interpreter, runs. This tells the service, whichever copy or version
    /// of the interpreter it was started with, and also after its port was changed.
    pub script: Option<PathBuf>,
    /// Config and log files to offer: file name, path.
    pub files: Vec<(String, PathBuf)>,
    /// Someone else's database: better left running than ended by force.
    pub keeps_data: bool,
}

impl Default for Service {
    fn default() -> Self {
        Self {
            name: String::new(),
            label: String::new(),
            custom: false,
            kind: Kind::Server,
            dir: PathBuf::new(),
            cwd: PathBuf::new(),
            exe: PathBuf::new(),
            control: None,
            start_args: vec![],
            stop_args: vec![],
            env: vec![],
            port: None,
            by_port: false,
            script: None,
            files: vec![],
            keeps_data: false,
        }
    }
}

/// Another program already uses the port.
#[derive(Debug)]
pub struct PortInUse {
    pub port: u16,
    pub pid: u32,
    pub program: String,
}

impl std::fmt::Display for PortInUse {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str(&msg!(
            "端口 {} 已被占用：{}（PID {}）",
            "Port {} is in use by {} (PID {})",
            "Le port {} est utilisé par {} (PID {})",
            self.port,
            self.program,
            self.pid
        ))
    }
}
impl std::error::Error for PortInUse {}

static ON_EXIT: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// Called whenever a server started by this process ends, so nobody has to poll for it.
pub fn on_exit(f: impl Fn() + Send + Sync + 'static) {
    let _ = ON_EXIT.set(Box::new(f));
}

/// Installed and custom services.
pub fn all(paths: &Paths) -> Vec<Service> {
    let mut v: Vec<Service> = crate::catalog::all()
        .iter()
        .filter(|a| a.installed(paths))
        .filter_map(|a| a.service(paths))
        .collect();
    v.extend(
        custom::load(paths)
            .unwrap_or_default()
            .iter()
            .filter_map(|c| c.service()),
    );
    v
}

pub fn find(paths: &Paths, name: &str) -> Option<Service> {
    all(paths).into_iter().find(|s| s.name == name)
}

/// Process id of each service, `None` for those not running.
pub fn pids(services: &[Service]) -> Vec<Option<u32>> {
    let names: Vec<String> = services.iter().filter_map(|s| file_name(&s.exe)).collect();
    let procs = sys::processes(&|n| names.iter().any(|x| x.eq_ignore_ascii_case(n)));
    let ports = if services.iter().any(|s| s.by_port || s.script.is_some()) {
        sys::listeners()
    } else {
        vec![]
    };
    services
        .iter()
        .map(|s| {
            if let Some(script) = &s.script {
                // Not by the program's name: a version manager's `node` only starts the real one.
                let mut pids: Vec<u32> = ports.iter().map(|l| l.pid).collect();
                pids.sort_unstable();
                pids.dedup();
                return pids.into_iter().find(|pid| runs(*pid, script));
            }
            let exe = real(&s.exe);
            let mine: Vec<_> = procs.iter().filter(|p| sys::same_path(&p.path, &exe)).collect();
            if s.by_port {
                return mine
                    .iter()
                    .map(|p| p.pid)
                    .find(|pid| ports.iter().any(|l| l.pid == *pid && Some(l.port) == s.port));
            }
            // Workers run the same program as their master.
            mine.iter()
                .find(|p| !mine.iter().any(|q| q.pid == p.parent))
                .or(mine.first())
                .map(|p| p.pid)
        })
        .collect()
}

/// Whether this process was told to run the script.
fn runs(pid: u32, script: &Path) -> bool {
    sys::started_with(pid).is_some_and(|(args, _)| args.iter().any(|a| sys::same_path(Path::new(a), script)))
}

pub fn pid(s: &Service) -> Option<u32> {
    pids(std::slice::from_ref(s))[0]
}

fn file_name(p: &Path) -> Option<String> {
    real(p).file_name().map(|n| n.to_string_lossy().into_owned())
}

/// The path the system reports for a program, with links resolved.
pub(crate) fn real(p: &Path) -> PathBuf {
    match p.canonicalize() {
        // Windows returns the `\\?\` form here, which process paths never have.
        Ok(c) => match c.to_string_lossy().strip_prefix(r"\\?\") {
            Some(plain) => PathBuf::from(plain),
            None => c,
        },
        Err(_) => p.to_path_buf(),
    }
}

/// Turns the codes Windows uses for "a DLL is missing" into something actionable.
pub fn explain_exit(s: &ExitStatus) -> String {
    let code = s.code().unwrap_or(-1);
    if matches!(code as u32, 0xC000_0135 | 0xC000_007B) {
        return msg!(
            "缺少 Visual C++ 运行库，请安装后重试（PHP 5.6 需要 2012 版，MySQL 5.7 需要 2013 版，其余需要 2015-2022 版）：\nhttps://learn.microsoft.com/cpp/windows/latest-supported-vc-redist",
            "The Visual C++ runtime is missing (PHP 5.6 needs 2012, MySQL 5.7 needs 2013, everything else 2015-2022):\nhttps://learn.microsoft.com/cpp/windows/latest-supported-vc-redist",
            "Le runtime Visual C++ est absent (PHP 5.6 : 2012, MySQL 5.7 : 2013, le reste : 2015-2022) :\nhttps://learn.microsoft.com/cpp/windows/latest-supported-vc-redist"
        );
    }
    if code as u32 == 0xC000_001D {
        return msg!(
            "这台电脑的处理器不支持程序需要的指令（MongoDB 需要 AVX）",
            "This computer's processor lacks instructions the program needs (MongoDB needs AVX)",
            "Le processeur de cet ordinateur n'a pas les instructions nécessaires au programme (MongoDB exige AVX)"
        );
    }
    msg!(
        "程序已退出（代码 {}）",
        "The program exited (code {})",
        "Le programme s'est arrêté (code {})",
        code
    )
}

/// Where the server of this name writes what it would show in a terminal.
pub fn output_log(paths: &Paths, name: &str) -> PathBuf {
    let safe: String = name
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "-._".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    paths.logs().join(format!("{safe}.out.log"))
}

fn tail(file: &Path) -> String {
    let bytes = std::fs::read(file).unwrap_or_default();
    let all = mongodb::errors_only(&String::from_utf8_lossy(&bytes));
    let from = (0..=all.len().saturating_sub(1500))
        .rev()
        .find(|i| all.is_char_boundary(*i));
    let text = all[from.unwrap_or(0)..].trim().to_string();
    if text.is_empty() {
        text
    } else {
        format!("\n{text}")
    }
}

pub fn start(paths: &Paths, s: &Service) -> Result<()> {
    if pid(s).is_some() {
        return Ok(());
    }
    let prepared;
    let s = if taskboard::is(s) {
        prepared = taskboard::prepare(paths, s)?;
        &prepared
    } else {
        s
    };
    let program = s.control.as_ref().unwrap_or(&s.exe);
    if !program.exists() {
        bail!(
            "{} {}",
            program.display(),
            msg!("不存在", "does not exist", "n'existe pas")
        );
    }
    if let Some(port) = s.port {
        check_port(port)?;
    }
    std::fs::create_dir_all(paths.logs())?;
    if !cfg!(windows) {
        // For MySQL's socket.
        std::fs::create_dir_all(paths.temp())?;
    }
    let log = output_log(paths, &s.name);
    let out = std::fs::File::create(&log).with_context(|| log.display().to_string())?;
    let mut child = sys::command(program)
        .args(&s.start_args)
        .envs(s.env.iter().map(|(k, v)| (k, v)))
        .current_dir(&s.cwd)
        .stdin(Stdio::null())
        .stdout(out.try_clone()?)
        .stderr(out)
        .spawn()
        .with_context(|| program.display().to_string())?;

    let begun = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(100));
        if let Some(status) = child.try_wait()? {
            // A control program is meant to end once the server is up.
            if s.control.is_some() && status.success() {
                break;
            }
            bail!("{}{}", explain_exit(&status), tail(&log));
        }
        let up = match s.port {
            Some(p) => sys::listeners().iter().any(|l| l.port == p),
            None => begun.elapsed() > Duration::from_millis(700),
        };
        // Still alive but silent: a changed port or a long recovery. Not a failure.
        if up || begun.elapsed() > Duration::from_secs(10) {
            break;
        }
    }
    std::thread::Builder::new().stack_size(128 * 1024).spawn(move || {
        let _ = child.wait();
        if let Some(f) = ON_EXIT.get() {
            f();
        }
    })?;
    Ok(())
}

fn check_port(port: u16) -> Result<()> {
    if let Some(l) = sys::listeners().into_iter().find(|l| l.port == port) {
        let program = sys::path_of(l.pid).map(|p| p.display().to_string());
        let program = program.unwrap_or_else(|| {
            if l.pid == 4 {
                "Windows HTTP (IIS)".into()
            } else {
                "?".into()
            }
        });
        return Err(PortInUse {
            port,
            pid: l.pid,
            program,
        }
        .into());
    }
    Ok(())
}

/// Ends the program that holds a port. Only ever called after the user agreed.
pub fn free_port(p: &PortInUse) -> Result<()> {
    // Port 80 held by the kernel means IIS.
    if cfg!(windows) && p.pid == 4 {
        sys::run_elevated(&["--stop-iis"])?;
    } else {
        kill(p.pid)?;
    }
    wait_until(Duration::from_secs(5), || {
        !sys::listeners().iter().any(|l| l.port == p.port)
    });
    check_port(p.port)
}

/// Ends a process and everything it started, at once.
pub fn kill(pid: u32) -> Result<()> {
    if pid <= 4 || pid == std::process::id() {
        bail!(msg!(
            "不能结束系统进程",
            "System processes cannot be ended",
            "Impossible d'arrêter un processus système"
        ));
    }
    let list = sys::tree(&sys::processes(&|_| true), pid);
    let ok = sys::terminate(pid);
    for p in &list[1..] {
        sys::terminate(*p);
    }
    if !ok && sys::alive(pid) {
        bail!(msg!(
            "无法结束进程 {}，可能需要管理员权限",
            "Cannot end process {}; administrator rights may be needed",
            "Impossible d'arrêter le processus {} ; des droits administrateur sont peut-être nécessaires",
            pid
        ));
    }
    Ok(())
}

pub(crate) fn wait_until(limit: Duration, done: impl Fn() -> bool) -> bool {
    let begun = Instant::now();
    loop {
        if done() {
            return true;
        }
        if begun.elapsed() > limit {
            return false;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
}

/// Asks the server to finish properly, and only forces it if that does not help.
pub fn stop(s: &Service) -> Result<()> {
    #[cfg(not(windows))]
    if !s.custom {
        crate::local::release(&s.exe);
    }
    let Some(main) = pid(s) else { return Ok(()) };
    let patience = match (ask_to_stop(s, main), s.keeps_data) {
        (true, false) => 20,
        (true, true) => 60,
        _ => 0,
    };
    let gone = || !sys::alive(main);
    if !wait_until(Duration::from_secs(patience), gone) {
        if s.keeps_data {
            bail!(msg!(
                "{} 没有正常退出。为避免丢失数据，MServer 没有强制结束它。请用它原来的工具停止。",
                "{} did not shut down. MServer did not end it by force, as that can lose data. Stop it with its own tools.",
                "{} ne s'est pas arrêté. MServer n'a pas forcé l'arrêt, qui peut faire perdre des données. Arrêtez-le avec ses propres outils.",
                s.label
            ));
        }
        kill(main)?;
        if !wait_until(Duration::from_secs(5), gone) {
            bail!(msg!(
                "{} 没有成功停止",
                "{} did not stop",
                "{} ne s'est pas arrêté",
                s.label
            ));
        }
    }
    // Workers can outlive their master for a moment and still hold the port.
    if !s.by_port && !s.keeps_data && !wait_until(Duration::from_secs(3), || pid(s).is_none()) {
        if let Some(p) = pid(s) {
            kill(p)?;
        }
    }
    Ok(())
}

/// Whether the server was told to stop in a way it understands.
fn ask_to_stop(s: &Service, main: u32) -> bool {
    if !s.stop_args.is_empty() {
        let program = s.control.as_ref().unwrap_or(&s.exe);
        return sys::command(program)
            .args(&s.stop_args)
            .current_dir(&s.cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|x| x.success());
    }
    #[cfg(windows)]
    {
        match file_name(&s.exe).unwrap_or_default().to_ascii_lowercase().as_str() {
            "nginx.exe" if !s.custom => signal_nginx(s, "stop").is_ok(),
            "mysqld.exe" => {
                // 5.7 listens for the first name, the monitor process of 8.0 and later for the second.
                [format!("MySQLShutdown{main}"), format!("mysqld{main}_shutdown")]
                    .iter()
                    .any(|name| sys::signal_event(name))
            }
            // Every MongoDB on Windows waits for this one.
            "mongod.exe" => sys::signal_event(&format!("Global\\Mongo_{main}")),
            "redis-server.exe" if !s.custom => {
                let given = s.start_args.iter().position(|a| a == "--requirepass");
                let password = given
                    .and_then(|i| s.start_args.get(i + 1).cloned())
                    .or_else(|| s.files.first().and_then(|f| redis::password(&f.1)));
                sys::listeners()
                    .iter()
                    .find(|l| l.pid == main)
                    .is_some_and(|l| redis::shutdown(l.port, password.as_deref()).is_ok())
            }
            _ => false,
        }
    }
    #[cfg(unix)]
    {
        sys::signal(main, libc::SIGTERM)
    }
}

fn signal_nginx(s: &Service, signal: &str) -> Result<()> {
    nginx_command(s, &["-s", signal])
}

/// Runs the nginx program for a moment; its complaint is the error.
fn nginx_command(s: &Service, extra: &[&str]) -> Result<()> {
    let out = sys::command(&s.exe)
        .args(&s.start_args)
        .args(extra)
        .current_dir(&s.cwd)
        .output()?;
    if !out.status.success() {
        let text = String::from_utf8_lossy(&out.stderr);
        bail!(
            "{}",
            text.lines()
                .filter(|l| !l.contains("[notice]"))
                .collect::<Vec<_>>()
                .join("\n")
        );
    }
    Ok(())
}

/// Checks the configuration and applies it without dropping connections.
pub fn reload_nginx(paths: &Paths) -> Result<()> {
    let Some(s) = find(paths, "Nginx") else { return Ok(()) };
    nginx_command(&s, &["-t"])?;
    if pid(&s).is_some() {
        signal_nginx(&s, "reload")?;
    }
    Ok(())
}

pub fn restart(paths: &Paths, s: &Service) -> Result<()> {
    stop(s)?;
    start(paths, s)
}

/// The services the one-click buttons act on.
pub fn one_click(paths: &Paths, settings: &Settings) -> Vec<Service> {
    let sites = settings.one_click.iter().any(|n| n == SITE_PHP);
    let used = if sites { nginx::php_in_use(paths) } else { vec![] };
    all(paths)
        .into_iter()
        .filter(|s| {
            settings.one_click.contains(&s.name)
                || (s.kind == Kind::Php && used.iter().any(|v| s.name.eq_ignore_ascii_case(&format!("PHP-{v}"))))
        })
        .collect()
}

/// Runs `f` for all services at once and returns the failures.
pub fn each(services: &[Service], f: impl Fn(&Service) -> Result<()> + Sync) -> Vec<(Service, anyhow::Error)> {
    std::thread::scope(|scope| {
        let jobs: Vec<_> = services.iter().map(|s| (s, scope.spawn(|| f(s)))).collect();
        jobs.into_iter()
            .filter_map(|(s, j)| match j.join() {
                Ok(Ok(())) => None,
                Ok(Err(e)) => Some((s.clone(), e)),
                Err(_) => Some((s.clone(), anyhow::anyhow!("panic"))),
            })
            .collect()
    })
}
