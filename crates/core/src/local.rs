//! Software that was on this computer already: finding it, and controlling its servers.
//!
//! Nothing here installs, moves or configures anything. What Homebrew installed is started,
//! stopped and upgraded through Homebrew, Windows services through Windows.

use crate::category::Category;
use crate::settings::write_atomic;
use crate::{install, sys, Paths, Service};
#[cfg(windows)]
use anyhow::Context;
use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Origin {
    Plain,
    WinService(String),
    Brew { formula: String, cask: bool },
}

/// How to start a server nobody else looks after.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Launch {
    pub args: Vec<String>,
    pub cwd: PathBuf,
    /// Taken from the running server, so better than any guess.
    pub seen: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Found {
    pub id: String,
    /// Its entry in [`SPECS`]; empty for other Homebrew software.
    pub kind: String,
    pub name: String,
    pub version: String,
    /// The program, or the folder of Homebrew software without a known one.
    pub exe: PathBuf,
    pub origin: Origin,
    pub server: bool,
    /// A newer version Homebrew offers.
    pub latest: String,
    pub launch: Option<Launch>,
    /// Homebrew's own view at the last scan; some of its services run inside another program.
    pub started: bool,
    /// Homebrew's description, in English.
    #[serde(default)]
    pub about: String,
    /// Homebrew installed it because something else needs it.
    #[serde(default)]
    pub dependency: bool,
    #[serde(skip)]
    pub category: Category,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    pub running: bool,
    pub port: Option<u16>,
}

/// Starts the id of everything here, and tells it from MServer's own services.
pub const PREFIX: &str = "local:";

struct Spec {
    kind: &'static str,
    label: &'static str,
    /// Names of the program, best first.
    exes: &'static [&'static str],
    args: &'static [&'static str],
    /// What comes right before the version in its output.
    mark: &'static str,
    server: bool,
    /// Homebrew formulae, without `@version`.
    brew: &'static [&'static str],
}

const fn tool(
    kind: &'static str,
    label: &'static str,
    exes: &'static [&'static str],
    args: &'static [&'static str],
    mark: &'static str,
    brew: &'static [&'static str],
) -> Spec {
    Spec {
        kind,
        label,
        exes,
        args,
        mark,
        server: false,
        brew,
    }
}

const fn server(
    kind: &'static str,
    label: &'static str,
    exes: &'static [&'static str],
    args: &'static [&'static str],
    mark: &'static str,
    brew: &'static [&'static str],
) -> Spec {
    Spec {
        server: true,
        ..tool(kind, label, exes, args, mark, brew)
    }
}

const SPECS: &[Spec] = &[
    server("nginx", "Nginx", &["nginx"], &["-v"], "nginx/", &["nginx"]),
    server("apache", "Apache", &["httpd"], &["-v"], "Apache/", &["httpd"]),
    server("mysql", "MySQL", &["mysqld"], &["--version"], "Ver ", &["mysql"]),
    server(
        "mariadb",
        "MariaDB",
        &["mariadbd"],
        &["--version"],
        "Ver ",
        &["mariadb"],
    ),
    server(
        "postgresql",
        "PostgreSQL",
        &["postgres"],
        &["--version"],
        "(PostgreSQL) ",
        &["postgresql"],
    ),
    server("redis", "Redis", &["redis-server"], &["-v"], "v=", &["redis"]),
    server(
        "mongodb",
        "MongoDB",
        &["mongod"],
        &["--version"],
        "db version v",
        &["mongodb-community"],
    ),
    server(
        "memcached",
        "Memcached",
        &["memcached"],
        &["-V"],
        "memcached ",
        &["memcached"],
    ),
    tool("node", "Node.js", &["node"], &["--version"], "v", &["node"]),
    tool(
        "python",
        "Python",
        &["python3", "python"],
        &["--version"],
        "Python ",
        &["python"],
    ),
    tool("go", "Go", &["go"], &["version"], "go version go", &["go"]),
    tool(
        "rust",
        "Rust",
        &["rustc"],
        &["--version"],
        "rustc ",
        &["rust", "rustup"],
    ),
    tool("java", "Java", &["java"], &["-version"], "version \"", &["openjdk"]),
    tool("php", "PHP", &["php"], &["-v"], "PHP ", &["php"]),
    tool("ruby", "Ruby", &["ruby"], &["--version"], "ruby ", &["ruby"]),
    tool("deno", "Deno", &["deno"], &["--version"], "deno ", &["deno"]),
    tool("bun", "Bun", &["bun"], &["--version"], "", &["bun"]),
];

/// Ending one of these by force can lose data.
const KEEPS_DATA: &[&str] = &["mysql", "mariadb", "postgresql", "redis", "mongodb"];

/// Usual places, besides PATH. `~` is the home folder, `?:` every fixed drive.
#[cfg(windows)]
const PLACES: &[&str] = &[
    r"%ProgramFiles%\nodejs",
    r"%NVM_HOME%\v*",
    r"%APPDATA%\nvm\v*",
    r"%APPDATA%\fnm\node-versions\*\installation",
    r"%LOCALAPPDATA%\Volta\tools\image\node\*",
    r"%VP_HOME%\js_runtime\node\*",
    r"%LOCALAPPDATA%\vite-plus\data\js_runtime\node\*",
    r"~\.vite-plus\js_runtime\node\*",
    r"%LOCALAPPDATA%\Programs\Python\Python*",
    r"%APPDATA%\uv\python\*",
    r"%ProgramFiles%\Python*",
    r"?:\Python*",
    r"~\.pyenv\pyenv-win\versions\*",
    r"~\miniconda3",
    r"~\anaconda3",
    r"~\miniforge3",
    r"~\mambaforge",
    r"%LOCALAPPDATA%\miniconda3",
    r"%LOCALAPPDATA%\anaconda3",
    r"%LOCALAPPDATA%\miniforge3",
    r"%ProgramData%\miniconda3",
    r"%ProgramData%\anaconda3",
    r"%ProgramData%\miniforge3",
    r"%ProgramFiles%\Go\bin",
    r"?:\Go\bin",
    r"~\sdk\go*\bin",
    r"~\.cargo\bin",
    r"~\.deno\bin",
    r"~\.bun\bin",
    r"?:\Ruby*\bin",
    r"%JAVA_HOME%\bin",
    r"%ProgramFiles%\Java\*\bin",
    r"%ProgramFiles(x86)%\Java\*\bin",
    r"%ProgramFiles%\Eclipse Adoptium\*\bin",
    r"%LOCALAPPDATA%\Programs\Eclipse Adoptium\*\bin",
    r"%ProgramFiles%\Microsoft\jdk*\bin",
    r"%ProgramFiles%\Zulu\*\bin",
    r"%ProgramFiles%\Amazon Corretto\*\bin",
    r"%ProgramFiles%\BellSoft\*\bin",
    r"~\.jdks\*\bin",
    r"%ProgramFiles%\MySQL\MySQL Server *\bin",
    r"%ProgramFiles%\MariaDB *\bin",
    r"%ProgramFiles%\PostgreSQL\*\bin",
    r"%ProgramFiles%\MongoDB\Server\*\bin",
    r"%ProgramFiles%\Redis*",
    r"%ProgramFiles%\nginx*",
    r"?:\nginx*",
    r"?:\redis*",
    r"?:\mysql*\bin",
    r"?:\pgsql\bin",
    r"?:\php*",
    r"?:\Apache24\bin",
    r"?:\tools\nginx*",
    r"?:\tools\php*",
    r"?:\tools\redis*",
    r"?:\tools\mysql\*\bin",
    r"?:\tools\Apache24\bin",
    r"?:\xampp\apache\bin",
    r"?:\xampp\mysql\bin",
    r"?:\xampp\php",
    r"?:\laragon\bin\*\*",
    r"?:\laragon\bin\*\*\bin",
    r"~\scoop\apps\*\current",
    r"~\scoop\apps\*\current\bin",
];
#[cfg(not(windows))]
const PLACES: &[&str] = &[
    "/usr/local/bin",
    "/usr/local/sbin",
    "/usr/local/go/bin",
    "/usr/local/mysql/bin",
    "~/.nvm/versions/node/*/bin",
    "~/Library/Application Support/fnm/node-versions/*/installation/bin",
    "~/.local/share/fnm/node-versions/*/installation/bin",
    "~/.volta/tools/image/node/*/bin",
    "~/.local/share/vite-plus/js_runtime/node/*/bin",
    "~/.vite-plus/js_runtime/node/*/bin",
    "/Library/Frameworks/Python.framework/Versions/*/bin",
    "~/.pyenv/versions/*/bin",
    "~/.local/share/uv/python/*/bin",
    "~/miniconda3/bin",
    "~/anaconda3/bin",
    "~/miniforge3/bin",
    "/opt/miniconda3/bin",
    "/opt/anaconda3/bin",
    "/opt/miniforge3/bin",
    "~/sdk/go*/bin",
    "~/.cargo/bin",
    "~/.deno/bin",
    "~/.bun/bin",
    "~/.rbenv/versions/*/bin",
    "/Library/Java/JavaVirtualMachines/*/Contents/Home/bin",
    "~/Library/Java/JavaVirtualMachines/*/Contents/Home/bin",
    "~/.sdkman/candidates/java/*/bin",
    "/Applications/Postgres.app/Contents/Versions/*/bin",
    "/Library/PostgreSQL/*/bin",
];

/// Folders matching a pattern in which `*` stands for any part of one name.
pub(crate) fn glob(pattern: &Path) -> Vec<PathBuf> {
    let mut found = vec![PathBuf::new()];
    for part in pattern.components() {
        let name = part.as_os_str().to_string_lossy();
        let Some((before, after)) = name.split_once('*') else {
            found.iter_mut().for_each(|p| p.push(part));
            continue;
        };
        let (before, after) = (before.to_lowercase(), after.to_lowercase());
        found = found
            .iter()
            .flat_map(|p| std::fs::read_dir(p).into_iter().flatten().flatten())
            .filter(|e| {
                let n = e.file_name().to_string_lossy().to_lowercase();
                n.len() >= before.len() + after.len() && n.starts_with(&before) && n.ends_with(&after)
            })
            .map(|e| e.path())
            .collect();
    }
    found.retain(|p| p.is_dir());
    found
}

/// The usual places there are on this computer.
fn places(home: &str) -> Vec<PathBuf> {
    let mut v = vec![];
    for place in PLACES {
        let place = place.replacen('~', home, 1);
        #[cfg(windows)]
        let places: Vec<PathBuf> = match place.strip_prefix("?:") {
            Some(rest) => sys::fixed_drives()
                .iter()
                .map(|d| format!("{d}{rest}").into())
                .collect(),
            None => vec![sys::expand(&place).into()],
        };
        #[cfg(not(windows))]
        let places = [PathBuf::from(place)];
        v.extend(places.iter().filter(|p| p.is_absolute()).flat_map(|p| glob(p)));
    }
    v
}

fn folders() -> Vec<PathBuf> {
    let home = std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap_or_default();
    let mut v: Vec<PathBuf> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default()).collect();
    // An app has fewer of them on its own PATH than a terminal, above all one opened from the Finder.
    v.extend(crate::envvar::search_path());
    // These hold stand-ins, whose real programs are found elsewhere. Apple's offer to install
    // something when they are run.
    let skipped: &[&str] = if cfg!(windows) {
        &[r"\chocolatey\bin", r"\scoop\shims", r"\Java\javapath"]
    } else {
        &["/usr/bin", "/bin", "/usr/sbin", "/sbin"]
    };
    v.retain(|p| {
        let s = p.to_string_lossy();
        let s = s.trim_end_matches(['\\', '/']);
        p.is_absolute()
            && !skipped.iter().any(|x| {
                if cfg!(windows) {
                    s.to_lowercase().ends_with(&x.to_lowercase())
                } else {
                    s == *x
                }
            })
    });
    v.extend(places(&home));
    #[cfg(windows)]
    v.extend(registered_pythons());
    v
}

#[cfg(windows)]
fn registered_pythons() -> Vec<PathBuf> {
    use winreg::enums::*;
    [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
        .into_iter()
        .filter_map(|root| {
            winreg::RegKey::predef(root)
                .open_subkey("SOFTWARE\\Python\\PythonCore")
                .ok()
        })
        .flat_map(|k| {
            k.enum_keys()
                .flatten()
                .filter_map(|v| {
                    k.open_subkey(format!("{v}\\InstallPath"))
                        .ok()?
                        .get_value::<String, _>("")
                        .ok()
                })
                .map(PathBuf::from)
                .collect::<Vec<_>>()
        })
        .collect()
}

pub(crate) fn program(dir: &Path, name: &str) -> PathBuf {
    dir.join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
}

/// The version-like text after `mark`.
fn parse_version(output: &str, mark: &str) -> Option<String> {
    let rest = output
        .match_indices(mark)
        .map(|(i, _)| &output[i + mark.len()..])
        .find(|r| r.starts_with(|c: char| c.is_ascii_digit()))?;
    let end = rest
        .find(|c: char| !(c.is_ascii_digit() || c == '.' || c == '_'))
        .unwrap_or(rest.len());
    Some(rest[..end].trim_end_matches(['.', '_']).to_string())
}

/// Whether a program is what its name says, as far as that can be told without running it.
///
/// Other programs share some names. BusyBox also has an `httpd`, which takes a question for its
/// version as an order to start serving files.
fn plausible(spec: &Spec, exe: &Path) -> bool {
    let dir = exe.parent().unwrap_or(exe);
    match spec.kind {
        "apache" if cfg!(windows) => dir.join("libhttpd.dll").is_file(),
        "apache" => dir.parent().is_some_and(|b| b.join("modules").is_dir()),
        _ => true,
    }
}

/// What a program prints, or nothing if it fails to answer in time. Whatever it may have started
/// is ended with it.
pub(crate) fn output_of(exe: &Path, args: &[&str]) -> Option<String> {
    let mut command = sys::command(exe);
    command
        .args(args)
        // A folder with a `go.mod` or `rust-toolchain` could make them download another version.
        .current_dir(std::env::temp_dir())
        .env("GOTOOLCHAIN", "local")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    answer(&mut command, Duration::from_secs(10))
}

/// The same for any command whose output is piped.
pub(crate) fn answer(command: &mut Command, patience: Duration) -> Option<String> {
    let mut group = sys::spawn_group(command).ok()?;
    let streams: [Box<dyn Read + Send>; 2] = [Box::new(group.1.stdout.take()?), Box::new(group.1.stderr.take()?)];
    std::thread::scope(|s| {
        let readers = streams.map(|mut r| {
            s.spawn(move || {
                let mut b = vec![];
                let _ = r.read_to_end(&mut b);
                String::from_utf8_lossy(&b).into_owned()
            })
        });
        let begun = Instant::now();
        let ended = loop {
            match group.1.try_wait() {
                Ok(Some(_)) => break true,
                Ok(None) if begun.elapsed() < patience => std::thread::sleep(Duration::from_millis(20)),
                _ => break false,
            }
        };
        // Closes the output of anything left behind, or reading it would never end.
        drop(group);
        let text = readers.map(|r| r.join().unwrap_or_default()).concat();
        ended.then_some(text)
    })
}

/// A program that may be worth showing, before its version is known.
struct Candidate {
    spec: &'static Spec,
    /// With links resolved, as the system reports running programs.
    exe: PathBuf,
    /// By this name it was found; some programs behave according to it.
    found: PathBuf,
    /// The Windows service that runs it.
    service: Option<String>,
    /// Seen running or registered as a service, so it is shown even without a version.
    sure: bool,
}

/// Looks for everything again. `old` keeps what only a running server could tell.
pub fn scan(paths: &Paths, old: &[Found]) -> Vec<Found> {
    let own = crate::service::real(paths.root());
    let mut list: Vec<Candidate> = vec![];
    let mut add = |c: Candidate| {
        let empty = std::fs::metadata(&c.exe).map_or(true, |m| m.len() == 0);
        let homebrew = cfg!(not(windows)) && c.exe.components().any(|p| p.as_os_str() == "Cellar");
        let known = c.service.is_none() && list.iter().any(|x| sys::same_path(&x.exe, &c.exe));
        if !(empty || homebrew || known || inside(&c.exe, &own)) && plausible(c.spec, &c.exe) {
            list.push(c);
        }
    };
    let (brewed, _) = std::thread::scope(|s| {
        let brewed = s.spawn(homebrew);
        #[cfg(windows)]
        for w in sys::services() {
            if let Some((spec, exe)) = served_by(&w.command) {
                add(Candidate {
                    spec,
                    exe: crate::service::real(&exe),
                    found: exe,
                    service: Some(w.name),
                    sure: true,
                });
            }
        }
        let folders = folders();
        for spec in SPECS {
            for dir in &folders {
                if let Some(exe) = spec.exes.iter().map(|n| program(dir, n)).find(|p| p.is_file()) {
                    add(Candidate {
                        spec,
                        exe: crate::service::real(&exe),
                        found: exe,
                        service: None,
                        sure: false,
                    });
                }
            }
        }
        for (spec, p) in running_servers() {
            add(Candidate {
                spec,
                exe: crate::service::real(&p.path),
                found: p.path,
                service: None,
                sure: true,
            });
        }
        for f in old.iter().filter(|f| f.origin == Origin::Plain && f.server) {
            if let Some(spec) = spec(&f.kind) {
                add(Candidate {
                    spec,
                    exe: f.exe.clone(),
                    found: f.exe.clone(),
                    service: None,
                    sure: true,
                });
            }
        }
        (brewed.join().unwrap_or_default(), ())
    });

    let mut found = vec![];
    // Each asks a program for its version, which is mostly waiting.
    for part in list.chunks(8) {
        std::thread::scope(|s| {
            let jobs: Vec<_> = part.iter().map(|c| s.spawn(|| inspect(c, old))).collect();
            found.extend(jobs.into_iter().filter_map(|j| j.join().ok()?));
        });
    }
    let (mut brewed, casks) = brewed;
    for f in &mut found {
        // Java from a cask lives outside Homebrew's folder, but is still upgraded by it.
        let cask = casks
            .iter()
            .find(|c| f.kind == "java" && c.version.split(['+', ',']).next() == Some(f.version.as_str()));
        if let Some(c) = cask {
            f.latest = c.latest.clone();
            f.origin = Origin::Brew {
                formula: c.token.clone(),
                cask: true,
            };
        }
    }
    brewed.append(&mut found);
    sort(&mut brewed);
    brewed
}

/// Sorts everything into its category. In there, what MServer knows comes first with the newest
/// version on top, then the rest by name.
fn sort(list: &mut [Found]) {
    for f in list.iter_mut() {
        f.category = f.find_category();
    }
    let rank = |f: &Found| SPECS.iter().position(|s| s.kind == f.kind).unwrap_or(SPECS.len());
    let version = |f: &Found| (!f.kind.is_empty()).then(|| version_key(&f.version));
    list.sort_by(|a, b| {
        (rank(a), version(b), a.name.to_lowercase(), &a.exe).cmp(&(rank(b), version(a), b.name.to_lowercase(), &b.exe))
    });
}

fn version_key(v: &str) -> Vec<u32> {
    v.split(['.', '_']).map(|n| n.parse().unwrap_or(0)).collect()
}

fn spec(kind: &str) -> Option<&'static Spec> {
    SPECS.iter().find(|s| s.kind == kind)
}

pub(crate) fn inside(p: &Path, dir: &Path) -> bool {
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    Path::new(&lower(p)).starts_with(lower(dir))
}

fn spec_of_program(exe: &Path) -> Option<&'static Spec> {
    let name = exe.file_name()?.to_string_lossy().to_lowercase();
    let name = name.strip_suffix(std::env::consts::EXE_SUFFIX).unwrap_or(&name);
    SPECS.iter().find(|s| s.server && s.exes.contains(&name))
}

/// The server a Windows service runs, from its command line.
#[cfg(windows)]
fn served_by(command: &str) -> Option<(&'static Spec, PathBuf)> {
    let command = command.trim();
    let exe = match command.strip_prefix('"') {
        Some(rest) => rest.split('"').next()?,
        // Paths with spaces are not always quoted.
        None => &command[..command.to_lowercase().find(".exe")? + 4],
    };
    let mut exe = PathBuf::from(exe);
    if exe.file_name()?.eq_ignore_ascii_case("pg_ctl.exe") {
        exe.set_file_name("postgres.exe");
    }
    Some((spec_of_program(&exe)?, exe))
}

/// The first process of each server that is running.
fn running_servers() -> Vec<(&'static Spec, sys::Proc)> {
    let procs = sys::processes(&|n| spec_of_program(Path::new(n)).is_some());
    procs
        .iter()
        .filter(|p| p.path.is_absolute() && !procs.iter().any(|q| q.pid == p.parent && q.path == p.path))
        .filter_map(|p| Some((spec_of_program(&p.path)?, p.clone())))
        .collect()
}

fn inspect(c: &Candidate, old: &[Found]) -> Option<Found> {
    let text = output_of(&c.found, c.spec.args).unwrap_or_default();
    let version = parse_version(&text, c.spec.mark);
    if version.is_none() && !c.sure {
        return None;
    }
    let name = if c.spec.kind == "mysql" && text.contains("MariaDB") {
        "MariaDB"
    } else {
        c.spec.label
    };
    let mut f = Found {
        id: format!("{PREFIX}{}", c.exe.display()),
        kind: c.spec.kind.into(),
        name: name.into(),
        version: version.unwrap_or_default(),
        exe: if c.spec.server { &c.exe } else { &c.found }.clone(),
        origin: Origin::Plain,
        server: c.spec.server,
        latest: String::new(),
        launch: None,
        started: false,
        about: String::new(),
        dependency: false,
        category: Category::default(),
    };
    if let Some(service) = &c.service {
        f.id = format!("{PREFIX}service:{service}");
        f.name = service_label(name, service);
        f.origin = Origin::WinService(service.clone());
    } else if f.server {
        observe(&mut f);
        if !f.launch.as_ref().is_some_and(|l| l.seen) {
            let before = old.iter().find(|o| o.id == f.id).and_then(|o| o.launch.clone());
            f.launch = before.filter(|l| l.seen).or_else(|| guess(&f));
        }
    }
    Some(f)
}

/// `MySQL80` says more than `MySQL` when there are several.
fn service_label(name: &str, service: &str) -> String {
    let rest = service.get(..name.len()).filter(|s| s.eq_ignore_ascii_case(name));
    match rest.map(|_| service.len() - name.len()) {
        Some(0) => name.into(),
        Some(1..=4) => service.into(),
        _ => format!("{name} ({service})"),
    }
}

/// Remembers how a running server was started, so that it can be started the same way again.
pub fn observe(f: &mut Found) {
    if f.origin != Origin::Plain || !f.server {
        return;
    }
    let Some(p) = running_servers()
        .into_iter()
        .find(|(_, p)| sys::same_path(&crate::service::real(&p.path), &f.exe))
    else {
        return;
    };
    if let Some((args, mut cwd)) = sys::started_with(p.1.pid) {
        // On Windows, Nginx leaves the folder it was started in, which is where it found its files.
        if f.kind == "nginx" && !cwd.join("conf/nginx.conf").is_file() {
            cwd = f.folder().into();
        }
        f.launch = Some(Launch { args, cwd, seen: true });
    }
}

/// Arguments for a server found stopped, if its usual files are where they belong.
fn guess(f: &Found) -> Option<Launch> {
    let dir = f.exe.parent()?;
    let base = dir.parent()?;
    let first = |names: &[&str]| names.iter().map(|n| dir.join(n)).find(|p| p.is_file());
    let launch = |cwd: &Path, args: Vec<String>| {
        Some(Launch {
            args,
            cwd: cwd.into(),
            seen: false,
        })
    };
    match f.kind.as_str() {
        "nginx" if dir.join("conf/nginx.conf").is_file() => launch(dir, vec![]),
        "redis" => {
            let conf = first(&["redis.windows.conf", "redis.conf"]);
            let name = conf.and_then(|c| Some(c.file_name()?.to_string_lossy().into_owned()));
            launch(dir, name.into_iter().collect())
        }
        "mysql" | "mariadb" => {
            let ini = ["my.ini", "my.cnf", "data/my.ini"]
                .iter()
                .map(|n| base.join(n))
                .find(|p| p.is_file());
            match ini {
                Some(ini) => launch(base, vec![format!("--defaults-file={}", ini.display())]),
                None if base.join("data/mysql").is_dir() => launch(base, vec![]),
                None => None,
            }
        }
        "postgresql" if base.join("data/PG_VERSION").is_file() => {
            launch(base, vec!["-D".into(), base.join("data").display().to_string()])
        }
        "mongodb" => {
            let conf = first(&["mongod.cfg", "mongod.conf"])?;
            launch(dir, vec!["--config".into(), conf.display().to_string()])
        }
        "apache" if base.join("conf/httpd.conf").is_file() => launch(base, vec![]),
        "memcached" => launch(dir, vec![]),
        _ => None,
    }
}

impl Found {
    fn find_category(&self) -> Category {
        let brew = matches!(self.origin, Origin::Brew { .. });
        // Something like PHP is there to be used, even if Composer brought it.
        let known_server = self.server && !self.kind.is_empty();
        if self.dependency && !self.started && !known_server {
            return Category::Dependencies;
        }
        // There are never many on Windows.
        if self.server && !brew && cfg!(windows) {
            return Category::Services;
        }
        match self.kind.as_str() {
            "" => {
                let name = short_name(&self.name);
                let base = name.split('@').next().unwrap_or(name);
                Category::of_formula(base, &self.about, self.server)
            }
            "nginx" | "apache" => Category::Web,
            "php" if self.server => Category::Web,
            "mysql" | "mariadb" | "postgresql" | "redis" | "mongodb" | "memcached" => Category::Data,
            _ => Category::Languages,
        }
    }

    pub fn can_start(&self) -> bool {
        self.origin != Origin::Plain || self.launch.is_some()
    }

    /// The program with links resolved, but for Homebrew's.
    pub fn real_exe(&self) -> &Path {
        match self.origin {
            Origin::Plain => Path::new(self.id.trim_start_matches(PREFIX)),
            _ => &self.exe,
        }
    }

    /// Where a Node has its commands.
    pub fn node_folder(&self) -> PathBuf {
        // fnm gives every terminal a link of its own, which goes away with it.
        let passing = self.exe.components().any(|c| c.as_os_str() == "fnm_multishells");
        let dir = self.real_exe().parent().filter(|_| passing);
        dir.unwrap_or(self.folder()).into()
    }

    pub fn folder(&self) -> &Path {
        if self.exe.is_dir() {
            &self.exe
        } else {
            self.exe.parent().unwrap_or(&self.exe)
        }
    }

    /// Whether this entry is the same Homebrew formula behind `app`.
    pub fn matches_app(&self, paths: &Paths, app: &crate::catalog::App) -> bool {
        let Origin::Brew { formula, cask: false } = &self.origin else {
            return false;
        };
        let crate::catalog::Source::Brew(f) = &app.source else {
            return false;
        };
        let dir = opt_dir(formula);
        short_name(f) == short_name(formula) || sys::same_path(&app.install_dir(paths), &dir)
    }

    /// Whether MServer's own list of services already has it.
    pub fn is_ours(&self, paths: &Paths) -> bool {
        crate::catalog::all()
            .iter()
            .any(|a| self.matches_app(paths, a) && a.installed(paths))
    }

    /// The main configuration file, where it can be told.
    pub fn conf(&self) -> Option<PathBuf> {
        let file = match &self.origin {
            Origin::Brew { formula, .. } => {
                let root = sys::brew_prefix();
                match self.kind.as_str() {
                    "nginx" => root.join("etc/nginx/nginx.conf"),
                    "redis" => root.join("etc/redis.conf"),
                    "mysql" | "mariadb" => root.join("etc/my.cnf"),
                    "apache" => root.join("etc/httpd/httpd.conf"),
                    "mongodb" => root.join("etc/mongod.conf"),
                    "postgresql" => root.join("var").join(formula).join("postgresql.conf"),
                    _ => return None,
                }
            }
            _ => {
                let l = self.launch.as_ref();
                let empty = vec![];
                let args = l.map_or(&empty, |l| &l.args);
                let after = |names: &[&str]| {
                    args.iter().enumerate().find_map(|(i, a)| {
                        names.iter().find_map(|n| match a.strip_prefix(n)? {
                            "" => args.get(i + 1).cloned(),
                            rest => rest.strip_prefix('=').map(|r| r.trim_matches('"').to_string()),
                        })
                    })
                };
                let cwd = l.map_or(self.folder(), |l| &l.cwd);
                match self.kind.as_str() {
                    "nginx" => {
                        let prefix = after(&["-p"]).map_or(self.folder().to_path_buf(), |p| cwd.join(p));
                        prefix.join(after(&["-c"]).unwrap_or("conf/nginx.conf".into()))
                    }
                    "redis" => cwd.join(args.first().filter(|a| !a.starts_with('-'))?),
                    "mysql" | "mariadb" => cwd.join(after(&["--defaults-file"])?),
                    "postgresql" => cwd.join(after(&["-D"])?).join("postgresql.conf"),
                    "mongodb" => cwd.join(after(&["--config", "-f"])?),
                    "apache" => self.exe.parent()?.parent()?.join("conf/httpd.conf"),
                    _ => return None,
                }
            }
        };
        let file: PathBuf = file.components().collect();
        file.is_file().then_some(file)
    }

    fn service(&self) -> Service {
        let l = self.launch.clone().unwrap_or_default();
        let conf = self.conf();
        let mut s = Service {
            name: self.id.clone(),
            label: self.name.clone(),
            dir: self.folder().into(),
            cwd: if l.cwd.is_dir() { l.cwd } else { self.folder().into() },
            exe: self.exe.clone(),
            port: match (self.kind.as_str(), &conf) {
                ("redis", Some(c)) => Some(crate::redis::port(c)),
                _ => None,
            },
            keeps_data: KEEPS_DATA.contains(&self.kind.as_str()),
            files: conf.into_iter().map(|c| (String::new(), c)).collect(),
            start_args: l.args,
            ..Default::default()
        };
        if self.kind == "postgresql" {
            // Its own control program knows how to end it properly.
            let data = s
                .start_args
                .iter()
                .position(|a| a == "-D")
                .and_then(|i| s.start_args.get(i + 1));
            let control = program(self.folder(), "pg_ctl");
            if let Some(data) = data.filter(|_| control.is_file()).cloned() {
                s.control = Some(control);
                s.stop_args = ["stop", "-m", "fast", "-D", &data].map(String::from).to_vec();
                s.start_args = ["start", "-D", &data].map(String::from).to_vec();
            }
        }
        s
    }
}

// ---- state and control ----------------------------------------------------------------------

/// Whether each one runs, and its lowest port.
pub fn states(list: &[Found]) -> Vec<State> {
    if !list.iter().any(|f| f.server) {
        return vec![State::default(); list.len()];
    }
    let names: Vec<String> = list
        .iter()
        .filter(|f| f.server)
        .filter_map(|f| Some(f.exe.file_name()?.to_string_lossy().into_owned()))
        .collect();
    // Homebrew's programs are told by their folder, so any name will do there.
    let procs = sys::processes(&|n| {
        cfg!(not(windows)) || n.eq_ignore_ascii_case("pg_ctl.exe") || names.iter().any(|x| x.eq_ignore_ascii_case(n))
    });
    let ports = sys::listeners();
    list.iter()
        .map(|f| {
            if !f.server {
                return State::default();
            }
            let pids: Vec<u32> = match &f.origin {
                #[cfg(windows)]
                Origin::WinService(name) => match sys::service_pid(name) {
                    Some(pid) => sys::tree(&procs, pid),
                    None => vec![],
                },
                Origin::Brew { formula, .. } => {
                    let keg = keg(formula);
                    procs
                        .iter()
                        .filter(|p| p.path.starts_with(&keg))
                        .map(|p| p.pid)
                        .collect()
                }
                _ => procs
                    .iter()
                    .filter(|p| sys::same_path(&p.path, &f.exe))
                    .map(|p| p.pid)
                    .collect(),
            };
            State {
                // Unknown software may run inside another program, such as Java.
                running: !pids.is_empty() || (f.kind.is_empty() && f.started),
                port: ports.iter().filter(|l| pids.contains(&l.pid)).map(|l| l.port).min(),
            }
        })
        .collect()
}

/// A formula without the tap it comes from.
fn short_name(formula: &str) -> &str {
    formula.rsplit('/').next().unwrap_or(formula)
}

pub(crate) fn opt_dir(formula: &str) -> PathBuf {
    sys::brew_prefix().join("opt").join(short_name(formula))
}

/// Where Homebrew really keeps a formula; `opt` only links there.
fn keg(formula: &str) -> PathBuf {
    let root = sys::brew_prefix().join("Cellar").join(short_name(formula));
    root.canonicalize().unwrap_or(root)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Start,
    Stop,
    Restart,
}

impl Action {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "start" => Self::Start,
            "stop" => Self::Stop,
            "restart" => Self::Restart,
            _ => return None,
        })
    }

    fn word(self) -> &'static str {
        match self {
            Self::Start => "start",
            Self::Stop => "stop",
            Self::Restart => "restart",
        }
    }
}

pub fn control(paths: &Paths, f: &Found, action: Action) -> Result<()> {
    match &f.origin {
        Origin::WinService(name) => control_windows(name, action),
        Origin::Brew { formula, .. } => {
            brew_run(&["services", action.word(), formula])?;
            if action == Action::Stop {
                // One that was started by hand is none of `brew services`' business.
                return end_keg(formula);
            }
            // Homebrew is content once the system was told to start it.
            let up = || f.kind.is_empty() || states(std::slice::from_ref(f))[0].running;
            if !crate::service::wait_until(Duration::from_secs(10), up) {
                bail!(msg!(
                    "{} 启动后又退出了，请检查它的配置和日志",
                    "{} was started but ended again; check its configuration and log",
                    "{} s'est arrêté aussitôt démarré ; vérifiez sa configuration et son journal",
                    f.name
                ));
            }
            Ok(())
        }
        Origin::Plain => {
            let s = f.service();
            if action != Action::Start {
                crate::service::stop(&s)?;
            }
            if action != Action::Stop {
                if !f.can_start() {
                    bail!(msg!(
                        "不知道 {} 的启动参数。先用原来的方式启动一次并重新扫描，MServer 就会记住。",
                        "MServer does not know how {} is started. Start it the usual way once and scan again; MServer then remembers.",
                        "MServer ignore comment démarrer {}. Démarrez-le une fois comme d'habitude puis relancez l'analyse ; MServer s'en souviendra.",
                        f.name
                    ));
                }
                crate::service::start(paths, &s)?;
            }
            Ok(())
        }
    }
}

#[cfg(windows)]
fn control_windows(name: &str, action: Action) -> Result<()> {
    let r = control_service(name, action);
    match r {
        // Most services may only be controlled by administrators.
        Err(e) if e.raw_os_error() == Some(5) => sys::run_elevated(&["--control-service", action.word(), name]),
        r => r.with_context(|| name.to_string()),
    }
}

/// Also what the elevated copy of MServer runs.
#[cfg(windows)]
pub fn control_service(name: &str, action: Action) -> std::io::Result<()> {
    if action != Action::Start {
        sys::control_service(name, false)?;
    }
    if action != Action::Stop {
        sys::control_service(name, true)?;
    }
    Ok(())
}

/// Stops a Windows service and removes it.
#[cfg(windows)]
pub(crate) fn remove_windows(name: &str) -> Result<()> {
    match sys::delete_service(name) {
        Err(e) if e.raw_os_error() == Some(5) => sys::run_elevated(&["--control-service", "remove", name]),
        r => r.with_context(|| name.to_string()),
    }
}

#[cfg(not(windows))]
fn control_windows(name: &str, _: Action) -> Result<()> {
    bail!("{name}")
}

fn end_keg(formula: &str) -> Result<()> {
    let keg = keg(formula);
    let left = || {
        sys::processes(&|_| true)
            .into_iter()
            .filter(|p| p.path.starts_with(&keg))
            .map(|p| p.pid)
            .collect::<Vec<_>>()
    };
    #[cfg(unix)]
    for pid in left() {
        sys::signal(pid, libc::SIGTERM);
    }
    if !crate::service::wait_until(Duration::from_secs(20), || left().is_empty()) {
        bail!(msg!(
            "{} 没有成功停止",
            "{} did not stop",
            "{} ne s'est pas arrêté",
            formula
        ));
    }
    Ok(())
}

/// Takes a program away from `brew services`, which would start it again as soon as it ends.
#[cfg(not(windows))]
pub fn release(exe: &Path) {
    let Ok(rest) = exe.strip_prefix(sys::brew_prefix().join("opt")) else {
        return;
    };
    let Some(formula) = rest
        .components()
        .next()
        .map(|c| c.as_os_str().to_string_lossy().into_owned())
    else {
        return;
    };
    // An alias such as `php@8.5` leads to the folder of the formula itself: `Cellar/php/8.5.1`.
    let real = opt_dir(&formula).canonicalize().ok();
    let real = real
        .as_deref()
        .and_then(|k| k.parent()?.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or(formula);
    let home = std::env::var_os("HOME").map(|h| Path::new(&h).join("Library/LaunchAgents"));
    // The second holds what `sudo brew services` started. Homebrew does not ask for a password
    // here: it only reports that it may not stop those.
    let folders: Vec<PathBuf> = home.into_iter().chain(["/Library/LaunchDaemons".into()]).collect();
    if has_service_file(&real, &folders) {
        let _ = brew_run(&["services", "stop", &real]);
    }
}

/// Whether `brew services` looks after a formula. Its files have had two names over time.
#[cfg(any(not(windows), test))]
fn has_service_file(formula: &str, folders: &[PathBuf]) -> bool {
    ["homebrew.mxcl", "sh.brew"].iter().any(|by| {
        let name = format!("{by}.{formula}.plist");
        folders.iter().any(|d| d.join(&name).exists())
    })
}

// ---- Homebrew -------------------------------------------------------------------------------

#[derive(Debug, Default)]
struct Cask {
    token: String,
    version: String,
    latest: String,
}

pub fn has_homebrew() -> bool {
    cfg!(not(windows)) && sys::brew_prefix().join("bin/brew").exists()
}

fn brew_run(args: &[&str]) -> Result<()> {
    install::brew(args, &AtomicBool::new(false), &|_| ())
}

/// What Homebrew installed: programs, and casks that may be a Java.
fn homebrew() -> (Vec<Found>, Vec<Cask>) {
    if !has_homebrew() {
        return Default::default();
    }
    let (info, services) = std::thread::scope(|s| {
        let services = s.spawn(|| install::brew_output(&["services", "list", "--json"]));
        let info = install::brew_output(&["info", "--json=v2", "--installed"]);
        (info, services.join().unwrap_or_else(|_| Ok(String::new())))
    });
    parse_brew(
        &info.unwrap_or_default(),
        &services.unwrap_or_default(),
        &sys::brew_prefix(),
    )
}

/// Updates what `brew services` says about one entry.
pub fn ask_homebrew(f: &mut Found) {
    let Origin::Brew { formula, cask: false } = &f.origin else {
        return;
    };
    let name = short_name(formula);
    if let Ok(list) = install::brew_output(&["services", "list", "--json"]) {
        let list: serde_json::Value = serde_json::from_str(&list).unwrap_or_default();
        f.started = is_started(&list, name);
    }
}

fn is_started(services: &serde_json::Value, name: &str) -> bool {
    let list = services.as_array().map(Vec::as_slice).unwrap_or_default();
    list.iter().any(|s| s["name"] == name && s["status"] == "started")
}

fn parse_brew(info: &str, services: &str, prefix: &Path) -> (Vec<Found>, Vec<Cask>) {
    let info: serde_json::Value = serde_json::from_str(info).unwrap_or_default();
    let services: serde_json::Value = serde_json::from_str(services).unwrap_or_default();
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let empty = vec![];
    let formulae = info["formulae"].as_array().unwrap_or(&empty);
    let found = formulae
        .iter()
        .filter_map(|f| {
            let name = text(&f["name"]);
            let have = f["installed"].as_array()?.last()?;
            let base = name.split('@').next().unwrap_or(&name);
            let spec = SPECS.iter().find(|s| s.brew.contains(&base));
            let server = !f["service"].is_null();
            // What only came along with something else is of no interest by itself.
            if spec.is_none() && !server && have["installed_on_request"] != true {
                return None;
            }
            let opt = prefix.join("opt").join(&name);
            let exe = spec.and_then(|s| {
                ["bin", "sbin"]
                    .iter()
                    .flat_map(|d| {
                        let dir = opt.join(d);
                        s.exes.iter().map(move |e| dir.join(e))
                    })
                    .find(|p| p.exists())
            });
            let full = text(&f["full_name"]);
            let latest = match f["revision"].as_u64() {
                Some(r @ 1..) => format!("{}_{r}", text(&f["versions"]["stable"])),
                _ => text(&f["versions"]["stable"]),
            };
            Some(Found {
                id: format!("{PREFIX}brew:{full}"),
                kind: spec.map(|s| s.kind).unwrap_or_default().into(),
                version: text(&have["version"]),
                exe: exe.unwrap_or(opt),
                origin: Origin::Brew {
                    formula: full,
                    cask: false,
                },
                server,
                latest: if f["outdated"] == true && f["pinned"] != true {
                    latest
                } else {
                    String::new()
                },
                launch: None,
                started: is_started(&services, &name),
                about: text(&f["desc"]),
                dependency: have["installed_on_request"] != true,
                category: Category::default(),
                name,
            })
        })
        .collect();
    let casks = info["casks"]
        .as_array()
        .unwrap_or(&empty)
        .iter()
        .map(|c| Cask {
            token: text(&c["token"]),
            version: text(&c["installed"]),
            latest: if c["outdated"] == true {
                text(&c["version"])
            } else {
                String::new()
            },
        })
        .collect();
    (found, casks)
}

/// Asks Homebrew for the newest versions; a scan then shows what can be upgraded.
pub fn check_updates() -> Result<()> {
    let _turn = install::brew_turn(&AtomicBool::new(false), &|_| ())?;
    brew_run(&["update"])
}

/// MServer-managed services (catalog or custom) backed by this Homebrew formula.
pub(crate) fn matching_services(paths: &Paths, formula: &str) -> Vec<crate::Service> {
    let opt = opt_dir(formula);
    let cellar = keg(formula);
    crate::service::all(paths)
        .into_iter()
        .filter(|s| {
            sys::same_path(&s.dir, &opt) || s.exe.starts_with(&opt) || crate::service::real(&s.exe).starts_with(&cellar)
        })
        .collect()
}

pub fn upgrade(paths: &Paths, f: &Found, cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<()> {
    let Origin::Brew { formula, cask } = &f.origin else {
        bail!("{}", f.name)
    };
    // Before anything is stopped: this can take as long as somebody else's installation.
    let _turn = install::brew_turn(cancel, log)?;
    let mut now = f.clone();
    ask_homebrew(&mut now);
    if *cask {
        return install::brew(&["upgrade", "--cask", formula], cancel, log);
    }
    // Services MServer started itself run from the old Cellar directory; stopping them first
    // lets `service::stop` find the exact binary and cleanly restart them on the upgraded build.
    let running: Vec<crate::Service> = if now.started {
        vec![]
    } else {
        matching_services(paths, formula)
            .into_iter()
            .filter(|s| crate::service::pid(s).is_some())
            .collect()
    };
    for s in &running {
        crate::service::stop(s)?;
    }
    let r = install::brew(&["upgrade", "--formula", formula], cancel, log);
    // The old version would otherwise keep running, from a folder that is about to go.
    if r.is_ok() && now.started {
        brew_run(&["services", "restart", formula])?;
    }
    for s in &running {
        let started = crate::service::start(paths, s);
        if r.is_ok() {
            started?;
        }
    }
    r
}

// ---- the last result, so the list is there at once ------------------------------------------

fn file(paths: &Paths) -> PathBuf {
    paths.root().join("local.json")
}

/// The Node versions in a scan, but for those of nvm: that has its own way to switch between them.
pub fn nodes(list: &[Found]) -> Vec<&Found> {
    list.iter()
        .filter(|f| f.kind == "node" && !of_nvm(f.real_exe()) && program(&f.node_folder(), "node").is_file())
        .collect()
}

/// Whether nvm installed a program. Needs the path with links resolved: on Windows, nvm puts a link
/// to the version in use where others install Node.
pub fn of_nvm(exe: &Path) -> bool {
    exe.ancestors().skip(1).any(|dir| {
        let name = dir.file_name().unwrap_or_default();
        [".nvm", "nvm"].iter().any(|n| name.eq_ignore_ascii_case(n))
            // In a folder with a name of the user's own.
            || ["nvm.exe", "nvm.sh"].iter().any(|n| dir.join(n).is_file())
    })
}

/// `None` if nothing was ever scanned.
pub fn load(paths: &Paths) -> Option<Vec<Found>> {
    let mut list: Vec<Found> = serde_json::from_str(&std::fs::read_to_string(file(paths)).ok()?).ok()?;
    sort(&mut list);
    Some(list)
}

pub fn save(paths: &Paths, list: &[Found]) -> Result<()> {
    write_atomic(&file(paths), serde_json::to_string_pretty(list)?.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn versions_from_real_output() {
        for (kind, text, want) in [
            ("node", "v22.24.0\n", "22.24.0"),
            ("python", "Python 3.12.1\n", "3.12.1"),
            ("go", "go version go1.27.4 windows/amd64", "1.27.4"),
            ("rust", "rustc 1.101.0 (abc 2026-11-01)", "1.101.0"),
            ("java", "openjdk version \"21\" 2023-09-19\nOpenJDK Runtime", "21"),
            ("java", "java version \"1.8.0_392\"", "1.8.0_392"),
            (
                "mysql",
                "C:\\mysql-5.6\\bin\\mysqld.exe  Ver 5.7.44 for Win64 on x86_64",
                "5.7.44",
            ),
            ("mysql", "mysqld  Ver 11.4.2-MariaDB for osx", "11.4.2"),
            ("postgresql", "postgres (PostgreSQL) 16.2\n", "16.2"),
            ("redis", "Redis server v=7.2.4 sha=00000000:0", "7.2.4"),
            ("nginx", "nginx version: nginx/1.30.9\n", "1.30.9"),
            ("apache", "Server version: Apache/2.4.58 (Win64)", "2.4.58"),
            ("mongodb", "db version v7.0.4\nBuild Info", "7.0.4"),
            ("bun", "1.1.0\n", "1.1.0"),
        ] {
            assert_eq!(
                parse_version(text, spec(kind).unwrap().mark).as_deref(),
                Some(want),
                "{text}"
            );
        }
        assert_eq!(
            parse_version("Python was not found; run without arguments", "Python "),
            None
        );
    }

    #[test]
    #[cfg(windows)]
    fn servers_behind_services() {
        let kind = |c: &str| served_by(c).map(|(s, e)| (s.kind, e.display().to_string()));
        assert_eq!(
            kind(r#""C:\Program Files\MySQL\MySQL Server 8.0\bin\mysqld.exe" --defaults-file="C:\x\my.ini" MySQL80"#),
            Some((
                "mysql",
                r"C:\Program Files\MySQL\MySQL Server 8.0\bin\mysqld.exe".into()
            ))
        );
        assert_eq!(
            kind(r#""C:\Program Files\PostgreSQL\16\bin\pg_ctl.exe" runservice -N "pg" -D "C:\d" -w"#),
            Some(("postgresql", r"C:\Program Files\PostgreSQL\16\bin\postgres.exe".into()))
        );
        assert_eq!(
            kind(r"C:\Program Files\Redis\redis-server.exe --service-run redis.conf"),
            Some(("redis", r"C:\Program Files\Redis\redis-server.exe".into()))
        );
        assert_eq!(kind(r"C:\Windows\system32\svchost.exe -k netsvcs"), None);
        assert_eq!(kind("driver.sys"), None);
    }

    #[test]
    fn configuration_from_arguments() {
        let dir = std::env::temp_dir().join(format!("mserver-local-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("etc")).unwrap();
        std::fs::write(dir.join("etc/redis.conf"), "port 16380\n").unwrap();
        std::fs::write(dir.join("etc/my.ini"), "").unwrap();
        let found = |kind: &str, args: &[&str]| Found {
            id: String::new(),
            kind: kind.into(),
            name: String::new(),
            version: String::new(),
            exe: dir.join("bin/x"),
            origin: Origin::Plain,
            server: true,
            latest: String::new(),
            launch: Some(Launch {
                args: args.iter().map(|a| a.to_string()).collect(),
                cwd: dir.clone(),
                seen: true,
            }),
            started: false,
            about: String::new(),
            dependency: false,
            category: Category::default(),
        };
        let redis = found("redis", &["etc/redis.conf", "--save", ""]);
        assert_eq!(redis.conf(), Some(dir.join("etc").join("redis.conf")));
        assert_eq!(redis.service().port, Some(16380));
        assert!(redis.service().keeps_data);
        let mysql = found("mysql", &["--defaults-file=etc/my.ini"]);
        assert_eq!(mysql.conf(), Some(dir.join("etc").join("my.ini")));
        assert_eq!(found("redis", &["--port", "1"]).conf(), None);
        assert_eq!(found("nginx", &["-p", "."]).conf(), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Something like BusyBox: answers by starting a server of its own, and leaves it behind.
    #[test]
    fn services_have_short_names() {
        for (name, service, label) in [
            ("MySQL", "MySQL80", "MySQL80"),
            ("MongoDB", "MongoDB", "MongoDB"),
            ("Redis", "redis", "Redis"),
            ("Apache", "Apache2.4", "Apache2.4"),
            ("MariaDB", "MySQL", "MariaDB (MySQL)"),
            ("PostgreSQL", "postgresql-x64-17", "PostgreSQL (postgresql-x64-17)"),
        ] {
            assert_eq!(service_label(name, service), label);
        }
    }

    #[test]
    fn asking_for_a_version_leaves_nothing_running() {
        let begun = Instant::now();
        #[cfg(windows)]
        let (exe, args, name) = (
            "C:\\Windows\\System32\\cmd.exe",
            ["/c", "echo hello 1.2 & start /b ping -n 47 127.0.0.1"],
            "PING.EXE",
        );
        #[cfg(unix)]
        let (exe, args, name) = ("/bin/sh", ["-c", "echo hello 1.2; sleep 47 &"], "sleep");
        let mine = || -> Vec<sys::Proc> {
            let of_mine = |p: &sys::Proc| sys::started_with(p.pid).is_some_and(|(a, _)| a.iter().any(|a| a == "47"));
            sys::processes(&|n| n.eq_ignore_ascii_case(name))
                .into_iter()
                .filter(of_mine)
                .collect()
        };
        let text = output_of(Path::new(exe), &args).unwrap();
        assert!(text.contains("hello 1.2"));
        assert!(begun.elapsed() < Duration::from_secs(20), "waited for the server");
        assert!(
            crate::service::wait_until(Duration::from_secs(3), || mine().is_empty()),
            "left behind"
        );
    }

    #[test]
    fn a_namesake_is_not_run() {
        let dir = std::env::temp_dir().join(format!("mserver-names-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("bin")).unwrap();
        let exe = program(&dir.join("bin"), "httpd");
        assert!(!plausible(spec("apache").unwrap(), &exe));
        std::fs::write(dir.join("bin/libhttpd.dll"), "").unwrap();
        std::fs::create_dir_all(dir.join("modules")).unwrap();
        assert!(plausible(spec("apache").unwrap(), &exe));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn patterns() {
        let dir = std::env::temp_dir().join(format!("mserver-glob-{}", std::process::id()));
        for d in ["v18/bin", "v20/bin", "other/bin", "v22"] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
        }
        let mut got = glob(&dir.join("v*").join("bin"));
        got.sort();
        assert_eq!(got, [dir.join("v18").join("bin"), dir.join("v20").join("bin")]);
        assert!(glob(&dir.join("none*")).is_empty());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nodes_of_vite_plus() {
        let home = std::env::temp_dir().join(format!("mserver-vite-plus-{}", std::process::id()));
        // Its folder of old, and on a Mac the one it has now.
        let roots: &[&str] = if cfg!(windows) {
            &[".vite-plus"]
        } else {
            &[".vite-plus", ".local/share/vite-plus"]
        };
        let mut want = vec![];
        for root in roots {
            for version in ["22.24.0", "26.15.1"] {
                let dir = home.join(root).join("js_runtime/node").join(version);
                want.push(if cfg!(windows) { dir } else { dir.join("bin") });
            }
        }
        want.iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
        // It keeps this one next to the versions.
        std::fs::write(home.join(roots[0]).join("js_runtime/node/22.24.0.lock"), "").unwrap();
        let got = places(&home.to_string_lossy());
        let mut got: Vec<_> = got.into_iter().filter(|p| p.starts_with(&home)).collect();
        got.sort();
        want.sort();
        std::fs::remove_dir_all(&home).unwrap();
        let clean = |v: Vec<PathBuf>| -> Vec<PathBuf> { v.iter().map(|p| p.components().collect()).collect() };
        assert_eq!(clean(got), clean(want));
    }

    #[test]
    fn homebrew_service_files() {
        let dir = std::env::temp_dir().join(format!("mserver-plist-{}", std::process::id()));
        let folders = [dir.join("agents"), dir.join("daemons")];
        folders.iter().for_each(|d| std::fs::create_dir_all(d).unwrap());
        std::fs::write(folders[0].join("homebrew.mxcl.php@8.4.plist"), "").unwrap();
        std::fs::write(folders[0].join("sh.brew.mongodb-community.plist"), "").unwrap();
        std::fs::write(folders[1].join("sh.brew.redis.plist"), "").unwrap();
        for (formula, there) in [
            ("php@8.4", true),
            ("mongodb-community", true),
            ("redis", true),
            ("php", false),
            ("nginx", false),
        ] {
            assert_eq!(has_service_file(formula, &folders), there, "{formula}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(short_name("shivammathur/php/php@8.4"), short_name("php@8.4"));
    }

    #[test]
    fn homebrew_lists() {
        let info = r#"{"formulae":[
            {"name":"redis","full_name":"redis","versions":{"stable":"8.4.0"},"revision":0,"service":{"run":["x"]},
             "installed":[{"version":"8.2.1","installed_on_request":true}],"outdated":true,"pinned":false},
            {"name":"node@22","full_name":"node@22","versions":{"stable":"22.24.0"},"revision":1,"service":null,
             "installed":[{"version":"22.24.0","installed_on_request":false}],"outdated":true,"pinned":false},
            {"name":"libuv","full_name":"libuv","versions":{"stable":"1.5"},"revision":0,"service":null,
             "installed":[{"version":"1.5","installed_on_request":false}],"outdated":false,"pinned":false},
            {"name":"jq","full_name":"jq","versions":{"stable":"1.8"},"revision":0,"service":null,
             "installed":[{"version":"1.7","installed_on_request":true}],"outdated":true,"pinned":true}],
            "casks":[{"token":"temurin@21","version":"21.0.9,10","installed":"21.0.5,11","outdated":true}]}"#;
        let services = r#"[{"name":"redis","status":"started"},{"name":"x","status":"none"}]"#;
        let (f, c) = parse_brew(info, services, Path::new("/none"));
        let names: Vec<_> = f.iter().map(|f| (f.name.as_str(), f.kind.as_str(), f.server)).collect();
        assert_eq!(
            names,
            [("redis", "redis", true), ("node@22", "node", false), ("jq", "", false)]
        );
        assert_eq!((f[0].started, f[0].latest.as_str()), (true, "8.4.0"));
        assert_eq!(f[1].latest, "22.24.0_1");
        assert_eq!(f[2].latest, "", "pinned software is not offered");
        assert_eq!((c[0].token.as_str(), c[0].latest.as_str()), ("temurin@21", "21.0.9,10"));
        assert!(parse_brew("", "", Path::new("/")).0.is_empty());
    }

    #[test]
    fn homebrew_software_in_groups() {
        let formula = |name: &str, about: &str, service: bool, asked: bool, version: &str| {
            serde_json::json!({
                "name": name, "full_name": name, "desc": about, "versions": {"stable": version}, "revision": 0,
                "service": if service { serde_json::json!({"run": ["x"]}) } else { serde_json::Value::Null },
                "installed": [{"version": version, "installed_on_request": asked}], "outdated": false,
            })
        };
        let info = serde_json::json!({"casks": [], "formulae": [
            formula("wget", "Internet file retriever", false, true, "1.25"),
            formula("aria2", "Download with resuming", false, true, "0.9"),
            formula("some-tool", "Kubernetes helper", false, true, "3.0"),
            formula("rabbitmq", "Messaging and streaming broker", true, true, "4.2"),
            formula("mysql@8.4", "Relational database", true, true, "8.4.7"),
            formula("mysql", "Relational database", true, true, "9.5.0"),
            // Composer brings PHP, GnuTLS brings Unbound, and Dnsmasq was started nevertheless.
            formula("php", "Scripting language", true, false, "8.5.1"),
            formula("unbound", "DNS resolver", true, false, "1.24"),
            formula("dnsmasq", "Lightweight DNS forwarder", true, false, "2.91"),
            formula("python@3.14", "Programming language", false, false, "3.14.2"),
            formula("python@3.13", "Programming language", false, true, "3.13.9"),
        ]});
        let services = r#"[{"name":"dnsmasq","status":"started"}]"#;
        let (mut list, _) = parse_brew(&info.to_string(), services, Path::new("/none"));
        sort(&mut list);
        let group = |c: Category| -> Vec<&str> {
            let mine = list.iter().filter(|f| f.category == c);
            mine.map(|f| f.name.as_str()).collect()
        };
        assert_eq!(group(Category::Web), ["php"]);
        assert_eq!(group(Category::Data), ["mysql", "mysql@8.4"], "the newest first");
        assert_eq!(group(Category::Services), ["dnsmasq", "rabbitmq"]);
        assert_eq!(group(Category::Languages), ["python@3.13"]);
        assert_eq!(group(Category::Network), ["aria2", "wget"], "by name, not by version");
        assert_eq!(group(Category::Operations), ["some-tool"]);
        assert_eq!(group(Category::Dependencies), ["python@3.14", "unbound"]);
        assert!(list.iter().any(|f| f.about == "Internet file retriever"));

        // What an earlier version wrote down is still read, and sorted.
        let dir = std::env::temp_dir().join(format!("mserver-groups-{}", std::process::id()));
        let paths = Paths::new(dir.clone());
        std::fs::create_dir_all(&dir).unwrap();
        let mut old = serde_json::to_value(&list).unwrap();
        for f in old.as_array_mut().unwrap() {
            for key in ["about", "dependency"] {
                f.as_object_mut().unwrap().remove(key).unwrap();
            }
        }
        std::fs::write(file(&paths), old.to_string()).unwrap();
        let again = load(&paths).unwrap();
        assert_eq!(again.len(), list.len());
        assert!(again
            .iter()
            .any(|f| f.name == "wget" && f.category == Category::Network));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn nodes_without_those_of_nvm() {
        let top = std::env::temp_dir().join(format!("mserver-nvm-{}", std::process::id()));
        let node = |dir: &str| {
            let exe = program(&top.join(dir), "node");
            std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
            std::fs::write(&exe, "").unwrap();
            exe
        };
        let found = |kind: &str, exe: &Path| Found {
            id: format!("{PREFIX}{}", crate::service::real(exe).display()),
            kind: kind.into(),
            name: "Node.js".into(),
            version: "22.1.0".into(),
            exe: exe.into(),
            origin: Origin::Plain,
            server: false,
            latest: String::new(),
            launch: None,
            started: false,
            about: String::new(),
            dependency: false,
            category: Category::default(),
        };
        let mut list = vec![
            found("node", &node("nodejs")),
            found("node", &node("fnm/node-versions/v20.1.0/installation")),
            found("node", &node(".nvm/versions/node/v18.1.0/bin")),
            found("node", &node("Roaming/NVM/v16.1.0")),
            found("node", &node("my versions/v14.1.0")),
            found("bun", &node("bun")),
        ];
        std::fs::write(top.join("my versions/nvm.exe"), "").unwrap();
        list.push(Found {
            id: format!("{PREFIX}brew:node@22"),
            ..found("node", &node("opt/node@22/bin"))
        });
        // Uninstalled since.
        list.push(found("node", &program(&top.join("gone"), "node")));
        // The link nvm makes for the version in use.
        let link = top.join("link");
        #[cfg(unix)]
        std::os::unix::fs::symlink(top.join(".nvm/versions/node/v18.1.0/bin"), &link).unwrap();
        #[cfg(windows)]
        {
            let mut make = sys::command(Path::new("cmd.exe"));
            make.args(["/c", "mklink", "/J"]).arg(&link);
            let made = make
                .arg(top.join("Roaming").join("NVM").join("v16.1.0"))
                .output()
                .unwrap();
            assert!(made.status.success());
        }
        list.push(found("node", &program(&link, "node")));
        assert!(list.last().unwrap().exe.is_file());

        let shown: Vec<_> = nodes(&list).iter().map(|f| f.id.clone()).collect();
        let want = [&list[0], &list[1], &list[6]].map(|f| f.id.clone());
        assert_eq!(shown, want);
        let mut fnm = list[1].clone();
        fnm.exe = program(&top.join("fnm_multishells/12_34"), "node");
        assert_eq!(fnm.node_folder(), crate::service::real(&list[1].exe).parent().unwrap());
        assert_eq!(list[0].node_folder(), top.join("nodejs"));
        std::fs::remove_dir_all(&top).unwrap();
    }

    #[test]
    fn homebrew_matches_catalog_app() {
        let paths = Paths::new(std::env::temp_dir().join("mserver-match-app"));
        let brew = |formula: &str| Found {
            id: format!("{PREFIX}brew:{formula}"),
            name: short_name(formula).into(),
            kind: String::new(),
            version: "8.4.5".into(),
            exe: PathBuf::new(),
            origin: Origin::Brew {
                formula: formula.into(),
                cask: false,
            },
            server: true,
            latest: "8.4.6".into(),
            launch: None,
            started: false,
            about: String::new(),
            dependency: false,
            category: Category::default(),
        };
        let mac = crate::catalog::macos(true, 15);
        let php84 = mac.iter().find(|a| a.name == "PHP-8.4").unwrap();
        let mysql84 = mac.iter().find(|a| a.name == "MySQL-8.4").unwrap();
        // Matches both shivammathur tap and homebrew-core php@8.4, preserving the user's formula.
        assert!(brew("shivammathur/php/php@8.4").matches_app(&paths, php84));
        assert!(brew("php@8.4").matches_app(&paths, php84));
        assert!(!brew("php@8.3").matches_app(&paths, php84));
        // Official-archive apps (MySQL on macOS) are never matched to Homebrew formulas.
        assert!(!brew("mysql@8.4").matches_app(&paths, mysql84));
    }
}
