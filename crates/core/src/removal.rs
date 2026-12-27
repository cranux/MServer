//! Uninstalling software that was on this computer already.
//!
//! What has an uninstaller is left to that: Homebrew, the one Windows has on record, Scoop or
//! rustup. Anything else goes to the Recycle Bin (the Trash on a Mac) as the folder it came in, but
//! only if there is no doubt that the folder is its own.

use crate::local::{self, glob, inside, Action, Found, Origin};
use crate::node::{self, choose};
use crate::python::{self, Uv};
use crate::{conda, install, java, service, sys, Paths, Service};
use anyhow::{bail, Context, Result};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

#[derive(Clone, Debug, PartialEq)]
pub enum Way {
    Brew {
        formula: String,
        cask: bool,
    },
    /// What Windows shows among the installed apps, which can be more than the program itself.
    Registered {
        name: String,
        program: PathBuf,
        args: String,
    },
    Scoop {
        program: PathBuf,
        app: String,
    },
    Rustup(PathBuf),
    /// A Python, by uv's name for it.
    Uv {
        uv: Uv,
        key: String,
    },
    /// One version of nvm's, which removes them like this too.
    Nvm(PathBuf),
    Folder(PathBuf),
}

/// What is about to happen, for the user to agree to.
#[derive(Debug)]
pub struct Plan {
    pub found: Found,
    pub way: Way,
    /// Everything else that was found and goes with it.
    pub with: Vec<Found>,
    /// What MServer runs from there.
    services: Vec<Service>,
}

/// Finds out how something can be uninstalled. Changes nothing. `list` is the whole last scan.
pub fn plan(paths: &Paths, f: &Found, list: &[Found]) -> Result<Plan> {
    let exe = f.real_exe();
    let mut folder = None;
    let way = match &f.origin {
        Origin::Brew { .. } if f.is_ours(paths) => bail!(msg!(
            "{} 由 MServer 的「软件」页管理，请在那里卸载。",
            "{} is managed on MServer's Software page; uninstall it there.",
            "{} est géré par la page Logiciels de MServer ; désinstallez-le là.",
            f.name
        )),
        Origin::Brew { formula, cask } => Way::Brew {
            formula: formula.clone(),
            cask: *cask,
        },
        _ => match python::of_uv(exe).and_then(|(dir, key)| Some((python::find_uv(paths)?, dir, key))) {
            Some((uv, dir, key)) => {
                folder = Some(dir.join(&key));
                Way::Uv {
                    uv: Uv { dir, ..uv },
                    key,
                }
            }
            None => outside_homebrew(f, exe, &mut folder)?,
        },
    };
    if let Way::Folder(d) | Way::Nvm(d) = &way {
        folder = Some(d.clone());
        let here = std::env::current_exe().unwrap_or_default();
        if inside(paths.root(), d) || inside(&here, d) {
            return Err(unsure(f));
        }
    }
    let near = |p: &Path| folder.as_deref().is_some_and(|d| inside(p, d)) || sys::same_path(p, exe);
    let brew = matches!(way, Way::Brew { .. });
    let with: Vec<Found> = list
        .iter()
        .filter(|x| x.id != f.id && !brew && near(x.real_exe()))
        .cloned()
        .collect();
    if let (Way::Folder(d), Some(x)) = (&way, with.iter().find(|x| x.kind != f.kind)) {
        bail!(msg!(
            "{} 和 {} 在同一个目录里，MServer 不能只卸载其中一个。请手动处理：\n{}",
            "{} and {} share a folder, so MServer cannot uninstall only one of them. Please do it yourself:\n{}",
            "{} et {} partagent un dossier ; MServer ne peut pas n'en désinstaller qu'un. Faites-le vous-même :\n{}",
            f.name,
            x.name,
            d.display()
        ));
    }
    let services = match &way {
        Way::Brew { formula, .. } => local::matching_services(paths, formula),
        _ => service::all(paths)
            .into_iter()
            .filter(|s| near(&service::real(&s.exe)))
            .collect(),
    };
    Ok(Plan {
        found: f.clone(),
        way,
        with,
        services,
    })
}

/// `folder` receives where an uninstaller's product is, as other software may be in there.
#[cfg_attr(not(windows), allow(unused_variables))]
fn outside_homebrew(f: &Found, exe: &Path, folder: &mut Option<PathBuf>) -> Result<Way> {
    // Before nvm's own uninstaller is found, which would take everything.
    if let Some(dir) = nvm_version(exe) {
        return Ok(Way::Nvm(dir));
    }
    if exe.ancestors().skip(1).any(|d| d.join("MServer.exe").is_file()) {
        bail!(msg!(
            "{} 属于另一个 MServer，请在那个 MServer 里卸载：\n{}",
            "{} belongs to another MServer; uninstall it there:\n{}",
            "{} appartient à un autre MServer ; désinstallez-le depuis celui-ci :\n{}",
            f.name,
            exe.display()
        ));
    }
    if let Some((root, app)) = after(exe, &["scoop", "apps"]) {
        let program = root.join("shims").join("scoop.cmd");
        if program.is_file() {
            return Ok(Way::Scoop { program, app });
        }
    }
    if let Some((_, package)) = after(exe, &["chocolatey", "lib"]) {
        bail!(msg!(
            "{} 是用 Chocolatey 安装的。请在管理员终端里运行：choco uninstall {}",
            "Chocolatey installed {}. Run this in an administrator's terminal: choco uninstall {}",
            "Chocolatey a installé {}. Exécutez dans un terminal administrateur : choco uninstall {}",
            f.name,
            package
        ));
    }
    if f.kind == "rust" {
        let rustup = local::program(exe.parent().unwrap_or(exe), "rustup");
        if rustup.is_file() {
            return Ok(Way::Rustup(rustup));
        }
    }
    #[cfg(windows)]
    if let Some((entry, dir)) = windows::entry_for(f, exe)? {
        *folder = dir;
        return Ok(entry.way());
    }
    own_folder(&f.kind, exe).map(Way::Folder).ok_or_else(|| unsure(f))
}

fn unsure(f: &Found) -> anyhow::Error {
    anyhow::anyhow!(msg!(
        "没有找到 {} 的卸载程序，MServer 也分不清哪些文件属于它，所以没有动它。请用当初安装它的方式卸载，或者手动删除：\n{}",
        "MServer found no uninstaller for {} and cannot tell which files belong to it, so it left everything alone. Uninstall it the way it was installed, or delete it yourself:\n{}",
        "MServer n'a trouvé aucun programme de désinstallation pour {} et ne sait pas quels fichiers lui appartiennent ; rien n'a été touché. Désinstallez-le comme il a été installé, ou supprimez-le vous-même :\n{}",
        f.name,
        f.folder().display()
    ))
}

// ---- folders --------------------------------------------------------------------------------

/// The folder up to some names in a path, and the name that follows.
fn after(path: &Path, names: &[&str]) -> Option<(PathBuf, String)> {
    let parts: Vec<_> = path.components().collect();
    let at = parts.windows(names.len()).position(|w| {
        w.iter()
            .zip(names)
            .all(|(part, name)| part.as_os_str().eq_ignore_ascii_case(name))
    })?;
    let next = parts.get(at + names.len())?.as_os_str().to_string_lossy().into_owned();
    // The last of the names is a folder inside the one that is wanted.
    Some((parts[..at + names.len() - 1].iter().collect(), next))
}

/// The folder a program lies in, or the one above its `bin`.
fn home_of(exe: &Path) -> Option<&Path> {
    let dir = exe.parent()?;
    let name = dir.file_name()?;
    if ["bin", "sbin"].iter().any(|n| name.eq_ignore_ascii_case(n)) {
        dir.parent()
    } else {
        Some(dir)
    }
}

fn nvm_version(exe: &Path) -> Option<PathBuf> {
    let dir = home_of(exe).filter(|_| local::of_nvm(exe))?;
    let name = dir.file_name()?.to_string_lossy().into_owned();
    let version = name.strip_prefix('v')?;
    version.starts_with(|c: char| c.is_ascii_digit()).then(|| dir.into())
}

/// The folder that is a program's own, if there is no doubt.
fn own_folder(kind: &str, exe: &Path) -> Option<PathBuf> {
    let home = home_of(exe)?;
    if shared(home) || !is_home_of(kind, home) {
        return None;
    }
    let extension = |d: &Path, e: &str| d.extension().is_some_and(|x| x.eq_ignore_ascii_case(e));
    if let Some(app) = home.ancestors().find(|d| extension(d, "app")) {
        // Postgres.app is the server. Others may bring a program for themselves.
        return (kind == "postgresql").then(|| app.into());
    }
    let name = |d: &Path| d.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let above = home.parent()?;
    Some(match name(home).as_str() {
        // `node-versions/v22.1.0/installation` of fnm.
        "installation" => above.into(),
        // `temurin-21.jdk/Contents/Home` on a Mac.
        "Home" if name(above) == "Contents" => above.parent().filter(|d| extension(d, "jdk"))?.into(),
        _ => home.into(),
    })
}

/// Whether a folder has what only the root of this software has. Programs without such files need
/// a folder with their name.
fn is_home_of(kind: &str, dir: &Path) -> bool {
    let any = |names: &[&str]| names.iter().any(|n| dir.join(n).exists());
    let named = |word: &str| {
        let names = dir.ancestors().take(2).filter_map(Path::file_name);
        names
            .into_iter()
            .any(|n| n.to_string_lossy().to_lowercase().contains(word))
    };
    match kind {
        "nginx" => any(&["conf/nginx.conf"]),
        "apache" => any(&["conf/httpd.conf"]) && any(&["modules"]),
        "mysql" | "mariadb" => any(&["share/english", "share/mysql", "share/mariadb", "share/errmsg-utf8.txt"]),
        "postgresql" => any(&[
            "share/postgresql.conf.sample",
            "share/postgresql/postgresql.conf.sample",
        ]),
        "redis" | "memcached" | "deno" | "bun" => named(kind),
        "mongodb" => named("mongo"),
        "node" => any(&["node_modules/npm", "lib/node_modules", "include/node"]),
        "python" => any(&["Lib/site-packages", "conda-meta"]) || !glob(&dir.join("lib").join("python3*")).is_empty(),
        "go" => any(&["src/runtime"]),
        "java" => any(&["lib/modules", "lib/rt.jar", "jre/lib/rt.jar"]),
        "php" => any(&["ext", "php.ini-development", "lib/php"]),
        "ruby" => any(&["lib/ruby"]),
        _ => false,
    }
}

/// Whether a folder is, or contains, one that holds all kinds of things.
fn shared(dir: &Path) -> bool {
    let var = |n: &str| std::env::var_os(n).map(PathBuf::from).filter(|p| p.is_absolute());
    let home = var(if cfg!(windows) { "USERPROFILE" } else { "HOME" });
    let mut all: Vec<PathBuf> = home
        .iter()
        .flat_map(|h| ["", ".local", "Desktop", "Documents", "Downloads"].map(|n| h.join(n)))
        .collect();
    if cfg!(windows) {
        let names = [
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramW6432",
            "ProgramData",
            "APPDATA",
            "LOCALAPPDATA",
            "PUBLIC",
        ];
        all.extend(names.iter().filter_map(|n| var(n)));
        all.extend(var("LOCALAPPDATA").map(|d| d.join("Programs")));
        let system = var("SystemRoot").unwrap_or_else(|| "C:\\Windows".into());
        if inside(dir, &system) {
            return true;
        }
        all.push(system);
    } else {
        let names = [
            "/usr/local",
            "/opt/local",
            "/opt/homebrew",
            "/Applications",
            "/Library",
            "/System",
            "/private",
        ];
        all.extend(names.map(PathBuf::from));
    }
    // Joining nothing leaves a separator at the end, which `components` drops.
    dir.parent().is_none() || all.iter().any(|x| inside(&x.components().collect::<PathBuf>(), dir))
}

// ---- telling --------------------------------------------------------------------------------

fn bin_name() -> String {
    if cfg!(windows) {
        msg!("回收站", "Recycle Bin", "Corbeille")
    } else {
        msg!("废纸篓", "Trash", "corbeille")
    }
}

impl Plan {
    /// Whether something in it runs. That is stopped first.
    fn running(&self) -> Vec<&Found> {
        let all: Vec<Found> = std::iter::once(&self.found).chain(&self.with).cloned().collect();
        let states = local::states(&all);
        std::iter::once(&self.found)
            .chain(&self.with)
            .zip(states)
            .filter(|(_, s)| s.running)
            .map(|(f, _)| f)
            .collect()
    }

    /// The Windows services that run from there.
    fn windows_services(&self) -> Vec<&str> {
        std::iter::once(&self.found)
            .chain(&self.with)
            .filter_map(|f| match &f.origin {
                Origin::WinService(name) => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    pub fn text(&self, paths: &Paths) -> String {
        let f = &self.found;
        let what = format!("{} {}", f.name, f.version).trim().to_string();
        let mut text = match &self.way {
            Way::Brew { .. } => msg!(
                "用 Homebrew 卸载 {}？它的配置和数据会保留，只有它需要的依赖可能一起清理。",
                "Uninstall {} with Homebrew? Its configuration and data stay. What only it needed may be removed too.",
                "Désinstaller {} avec Homebrew ? Sa configuration et ses données restent. Ce dont lui seul avait besoin peut aussi être supprimé.",
                what
            ),
            Way::Registered { name, .. } if name.to_lowercase().contains(&f.name.to_lowercase()) => msg!(
                "卸载 {}？会运行它自己的卸载程序。",
                "Uninstall {}? This runs its own uninstaller.",
                "Désinstaller {} ? Son propre programme de désinstallation sera lancé.",
                if name.contains(&f.version) { name.clone() } else { format!("{name} {}", f.version) }
            ),
            Way::Registered { name, .. } => msg!(
                "{} 是「{}」的一部分，会卸载整个「{}」。要继续吗？",
                "{} is a part of “{}”. This uninstalls all of “{}”. Continue?",
                "{} fait partie de « {} ». « {} » sera entièrement désinstallé. Continuer ?",
                what,
                name,
                name
            ),
            Way::Scoop { .. } => msg!(
                "用 Scoop 卸载 {}？",
                "Uninstall {} with Scoop?",
                "Désinstaller {} avec Scoop ?",
                what
            ),
            Way::Rustup(_) => msg!(
                "卸载 Rust？rustup、所有工具链和用 cargo 安装的程序会一起删除。",
                "Uninstall Rust? rustup, all toolchains and the programs installed with cargo go too.",
                "Désinstaller Rust ? rustup, toutes les chaînes d'outils et les programmes installés avec cargo disparaissent aussi."
            ),
            Way::Uv { uv, key } => python::removal_text(paths, uv, key),
            Way::Nvm(dir) => msg!(
                "卸载 nvm 安装的 Node {}？用它全局安装的 npm 包也在里面，整个目录会移到{}：\n{}",
                "Uninstall Node {}, installed by nvm? Its folder goes to the {}, with the npm packages installed globally:\n{}",
                "Désinstaller Node {}, installé par nvm ? Son dossier va dans la {}, avec les paquets npm installés globalement :\n{}",
                f.version,
                bin_name(),
                dir.display()
            ),
            Way::Folder(dir) => msg!(
                "卸载 {}？整个目录会移到{}，包括里面的配置和数据：\n{}",
                "Uninstall {}? The whole folder goes to the {}, with the configuration and data in it:\n{}",
                "Désinstaller {} ? Tout le dossier va dans la {}, avec la configuration et les données qu'il contient :\n{}",
                what,
                bin_name(),
                dir.display()
            ),
        };
        let mut add = |title: String, lines: Vec<String>| {
            if !lines.is_empty() {
                text += &format!("\n\n{title}\n{}", lines.join("\n"));
            }
        };
        let labels = |list: Vec<&Found>| -> Vec<String> {
            list.iter()
                .map(|f| format!("{} {}", f.name, f.version).trim().to_string())
                .collect()
        };
        add(
            msg!(
                "这些正在运行，会先停止：",
                "These are running and will be stopped first:",
                "En cours d'exécution, à arrêter d'abord :"
            ),
            labels(self.running()),
        );
        add(
            msg!(
                "这些会一起卸载：",
                "These are uninstalled with it:",
                "Désinstallés en même temps :"
            ),
            labels(self.with.iter().collect()),
        );
        if matches!(self.way, Way::Folder(_)) {
            add(
                msg!(
                    "这些 Windows 服务也会删除：",
                    "These Windows services are removed too:",
                    "Ces services Windows sont aussi supprimés :"
                ),
                self.windows_services().into_iter().map(String::from).collect(),
            );
        }
        add(
            msg!(
                "MServer 里这些服务正在使用它，之后不能再运行：",
                "These services in MServer use it and will not run any more:",
                "Ces services de MServer l'utilisent et ne fonctionneront plus :"
            ),
            self.services.iter().map(|s| s.label.clone()).collect(),
        );
        let chosen = |c: &str| choose::is_folder(c) && choose::same_dir(Path::new(c), &f.node_folder());
        if f.kind == "node" {
            let projects = node::projects(paths).unwrap_or_default();
            let mut used: Vec<String> = projects
                .iter()
                .filter(|p| chosen(&p.choice))
                .map(|p| p.dir.display().to_string())
                .collect();
            if node::config(paths).is_ok_and(|c| chosen(&c.global)) {
                used.insert(0, msg!("全局版本", "the global version", "version globale"));
            }
            add(
                msg!(
                    "在 MServer 里，它用于：",
                    "MServer uses it for:",
                    "MServer l'utilise pour :"
                ),
                used,
            );
        }
        if let Some(home) = java::home_of(f) {
            add(
                msg!(
                    "在 MServer 里，它用于：",
                    "MServer uses it for:",
                    "MServer l'utilise pour :"
                ),
                java::used_for(paths, &home),
            );
        }
        if let Some(root) = home_of(f.real_exe()).filter(|d| conda::choose::is_env(d)) {
            add(
                msg!(
                    "它属于 conda，这些 conda 环境会一起删除：",
                    "It belongs to conda. These environments of conda's go with it:",
                    "Il appartient à conda. Ces environnements conda disparaissent avec lui :"
                ),
                conda::envs_below(root),
            );
        }
        // Found through the link nvm makes on Windows for the version in use.
        if matches!(self.way, Way::Nvm(_)) && !local::of_nvm(&f.exe) {
            text += "\n\n";
            text += &msg!(
                "nvm 正在使用这个版本，之后要用 nvm use 换一个。",
                "nvm uses this version now; choose another one with nvm use afterwards.",
                "nvm utilise cette version ; choisissez-en ensuite une autre avec nvm use."
            );
        }
        text
    }

    // ---- doing ------------------------------------------------------------------------------

    /// Carries it out. Tells whether the program is gone; the user may stop an uninstaller.
    pub fn run(&self, paths: &Paths, log: &dyn Fn(&str)) -> Result<bool> {
        let f = &self.found;
        let _turn = match &self.way {
            Way::Brew { formula, cask } => {
                let turn = install::brew_turn(&AtomicBool::new(false), log)?;
                // Homebrew would refuse as well, but only after its service was stopped.
                if !cask {
                    needed_by(formula)?;
                }
                Some(turn)
            }
            _ => None,
        };
        // It cannot be told any more once it is gone.
        let java = java::home_of(f);
        log(&msg!("正在停止…", "Stopping…", "Arrêt…"));
        let mut running: Vec<&Found> = self.running();
        if f.started && !running.iter().any(|r| r.id == f.id) {
            running.push(f);
        }
        for r in &running {
            local::control(paths, r, Action::Stop)?;
        }
        let mine: Vec<&Service> = self.services.iter().filter(|s| service::pid(s).is_some()).collect();
        for s in &mine {
            service::stop(s)?;
        }
        log(&msg!("正在卸载…", "Uninstalling…", "Désinstallation…"));
        let r = self.remove(paths);
        if !matches!(r, Ok(true)) {
            // As it was before. The reason it is still here says more than a failure to start.
            for r in &running {
                let _ = local::control(paths, r, Action::Start);
            }
            for s in &mine {
                let _ = service::start(paths, s);
            }
            return r;
        }
        if f.kind == "node" {
            node::forget(paths, &f.node_folder())?;
        }
        if let Some(home) = java {
            java::forget(paths, &home)?;
        }
        Ok(true)
    }

    fn remove(&self, paths: &Paths) -> Result<bool> {
        let exe = self.found.real_exe();
        match &self.way {
            Way::Brew { formula, cask } => {
                let kind = if *cask { "--cask" } else { "--formula" };
                install::brew(&["uninstall", kind, formula], &AtomicBool::new(false), &|_| ())?;
                return Ok(true);
            }
            #[cfg(windows)]
            Way::Registered { program, args, .. } => {
                let code = sys::run_program(program, args)?;
                // Some uninstallers go on in a copy of themselves.
                let gone = service::wait_until(Duration::from_secs(10), || !exe.exists());
                let asked = [0, 1602, 1641, 3010].contains(&code.unwrap_or(1602));
                if !gone && !asked && program.file_stem().is_some_and(|n| n.eq_ignore_ascii_case("msiexec")) {
                    bail!(msg!(
                        "Windows Installer 没能卸载它（代码 {}）",
                        "Windows Installer could not uninstall it (code {})",
                        "Windows Installer n'a pas pu le désinstaller (code {})",
                        code.unwrap_or_default()
                    ));
                }
                if gone {
                    // Not every uninstaller takes its service along.
                    let left: Vec<String> = sys::services().into_iter().map(|s| s.name).collect();
                    for name in self.windows_services() {
                        if left.iter().any(|l| l.eq_ignore_ascii_case(name)) {
                            local::remove_windows(name)?;
                        }
                    }
                }
            }
            #[cfg(not(windows))]
            Way::Registered { name, .. } => bail!("{name}"),
            Way::Scoop { program, app } => run_quietly(program, &["uninstall", app], exe)?,
            Way::Rustup(program) => run_quietly(program, &["self", "uninstall", "-y"], exe)?,
            Way::Uv { uv, key } => python::uninstall(paths, uv, key)?,
            Way::Nvm(dir) => {
                move_away(dir)?;
                forget_aliases(dir);
            }
            Way::Folder(dir) => {
                #[cfg(windows)]
                for name in self.windows_services() {
                    local::remove_windows(name)?;
                }
                move_away(dir)?;
            }
        }
        Ok(!exe.exists())
    }
}

fn needed_by(formula: &str) -> Result<()> {
    let users = install::brew_output(&["uses", "--installed", formula]).unwrap_or_default();
    let users: Vec<&str> = users.split_whitespace().collect();
    if !users.is_empty() {
        bail!(msg!(
            "没有卸载 {}，因为这些软件需要它：{}",
            "{} was not uninstalled, because these need it: {}",
            "{} n'a pas été désinstallé, car d'autres en ont besoin : {}",
            formula,
            users.join(", ")
        ));
    }
    Ok(())
}

/// Runs a program that asks nothing, and shows what it said if `exe` is still there after it.
fn run_quietly(program: &Path, args: &[&str], exe: &Path) -> Result<()> {
    let out = sys::command(program)
        .args(args)
        .current_dir(std::env::temp_dir())
        .stdin(std::process::Stdio::null())
        .output()
        .with_context(|| program.display().to_string())?;
    // rustup deletes itself a moment after it has ended.
    if service::wait_until(Duration::from_secs(5), || !exe.exists()) {
        return Ok(());
    }
    let text = [out.stdout, out.stderr].concat();
    let text = String::from_utf8_lossy(&text).trim().to_string();
    bail!("{} {}\n{text}", program.display(), args.join(" "))
}

fn move_away(dir: &Path) -> Result<()> {
    let r = sys::trash(dir);
    if dir.exists() || r.is_err() {
        let e = r.err().unwrap_or_else(|| anyhow::anyhow!("{}", dir.display()));
        return Err(e.context(msg!(
            "没能把 {} 移到{}，请关闭正在使用它的程序后重试",
            "Cannot move {} to the {}; close the programs using it and try again",
            "Impossible de mettre {} dans la {} ; fermez les programmes qui l'utilisent et réessayez",
            dir.display(),
            bin_name()
        )));
    }
    Ok(())
}

/// As nvm does it: names for a version that is gone would make every new terminal complain.
fn forget_aliases(dir: &Path) {
    let version = dir.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let folder = dir
        .ancestors()
        .skip(1)
        .take(3)
        .map(|d| d.join("alias"))
        .find(|d| d.is_dir());
    for e in folder.iter().flat_map(std::fs::read_dir).flatten().flatten() {
        let text = std::fs::read_to_string(e.path()).unwrap_or_default();
        if text.trim().trim_start_matches('v') == version.trim_start_matches('v') {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

// ---- what Windows has on record -------------------------------------------------------------

/// A line in the list of installed apps.
#[cfg(windows)]
#[derive(Clone, Debug, Default, PartialEq)]
struct Entry {
    key: String,
    name: String,
    location: String,
    command: String,
    /// A part of something else, which Windows does not show.
    hidden: bool,
}

#[cfg(windows)]
impl Entry {
    /// The program that uninstalls it, and its arguments.
    fn uninstaller(&self) -> (PathBuf, String) {
        let c = self.command.trim();
        if self.key.starts_with('{') && c.to_lowercase().starts_with("msiexec") {
            // On record is often the command that repairs it. This shows progress, but no question.
            return ("msiexec.exe".into(), format!("/x {} /qb", self.key));
        }
        let (program, args) = match c.strip_prefix('"').and_then(|r| r.split_once('"')) {
            Some(parts) => parts,
            // Paths with spaces are not always quoted.
            None => match c.to_lowercase().find(".exe") {
                Some(i) if Path::new(c).is_absolute() => c.split_at(i + 4),
                _ => c.split_once(' ').unwrap_or((c, "")),
            },
        };
        (program.into(), args.trim().into())
    }

    fn way(&self) -> Way {
        let (program, args) = self.uninstaller();
        Way::Registered {
            name: self.name.clone(),
            program,
            args,
        }
    }

    /// Where it is, as far as that is on record.
    fn folder(&self) -> Option<PathBuf> {
        let location = self.location.trim().trim_matches('"');
        let dir = if location.is_empty() {
            self.uninstaller().0.parent()?.to_path_buf()
        } else {
            location.into()
        };
        // Without the separator at the end.
        let dir: PathBuf = dir.components().collect();
        (dir.is_absolute() && !shared(&dir)).then_some(dir)
    }
}

/// The app a program belongs to, and its folder if that is on record. `owners` finds the products
/// that Windows Installer copied the program for, which takes a moment.
#[cfg(windows)]
fn pick(
    f: &Found,
    exe: &Path,
    entries: &[Entry],
    owners: impl FnOnce() -> Vec<String>,
) -> Result<Option<(Entry, Option<PathBuf>)>> {
    let shown = || entries.iter().filter(|e| !e.hidden && !e.command.is_empty());
    let by_folder = shown()
        .filter_map(|e| Some((e, e.folder()?)))
        .filter(|(_, d)| inside(exe, d))
        .max_by_key(|(_, d)| d.components().count());
    if let Some((e, dir)) = by_folder {
        return Ok(Some((e.clone(), Some(dir))));
    }
    if f.kind == "python" {
        // Its installer consists of many hidden parts, and does not say where it put them.
        let name = format!("Python {} (", f.version);
        let mut mine = shown().filter(|e| e.name.starts_with(&name));
        if let (Some(e), None) = (mine.next(), mine.next()) {
            return Ok(Some((e.clone(), None)));
        }
    }
    let owners = owners();
    if let Some(e) = shown().find(|e| owners.iter().any(|o| o.eq_ignore_ascii_case(&e.key))) {
        return Ok(Some((e.clone(), None)));
    }
    if !owners.is_empty() {
        bail!(msg!(
            "{} 是另一个软件的一部分，请在 Windows 的「设置 → 应用」里卸载那个软件。",
            "{} is a part of something else; uninstall that in Windows' Settings, under Apps.",
            "{} fait partie d'un autre logiciel ; désinstallez celui-ci dans les Paramètres de Windows, sous Applications.",
            f.name
        ));
    }
    Ok(None)
}

/// `{7989E57E-…}` for the form Windows Installer keeps product codes in.
#[cfg(any(windows, test))]
fn unpacked(code: &str) -> Option<String> {
    if code.len() != 32 || !code.is_ascii() {
        return None;
    }
    let part = |from: usize, len: usize| -> String { code[from..from + len].chars().rev().collect() };
    let pairs = |from: usize, n: usize| -> String { (0..n).map(|i| part(from + i * 2, 2)).collect() };
    Some(format!(
        "{{{}-{}-{}-{}-{}}}",
        part(0, 8),
        part(8, 4),
        part(12, 4),
        pairs(16, 2),
        pairs(20, 6)
    ))
}

#[cfg(windows)]
mod windows {
    use super::*;
    use winreg::enums::*;
    use winreg::{RegKey, HKEY};

    /// MServer itself, whose folder also holds what it installed.
    const OURS: &str = "{6F1B7C52-3C0B-4E0C-9A55-8E0D6B1F7A21}";

    pub(super) fn entry_for(f: &Found, exe: &Path) -> Result<Option<(Entry, Option<PathBuf>)>> {
        pick(f, exe, &entries(), || owners(exe))
    }

    fn entries() -> Vec<Entry> {
        let places: [(HKEY, u32); 3] = [
            (HKEY_LOCAL_MACHINE, KEY_WOW64_64KEY),
            (HKEY_LOCAL_MACHINE, KEY_WOW64_32KEY),
            (HKEY_CURRENT_USER, 0),
        ];
        let mut all = vec![];
        for (root, view) in places {
            let path = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Uninstall";
            let Ok(list) = RegKey::predef(root).open_subkey_with_flags(path, KEY_READ | view) else {
                continue;
            };
            for key in list.enum_keys().flatten().filter(|k| !k.starts_with(OURS)) {
                let Ok(k) = list.open_subkey(&key) else { continue };
                let text = |n: &str| k.get_value::<String, _>(n).unwrap_or_default();
                let expanded = |n: &str| sys::expand(&text(n)).to_string_lossy().into_owned();
                all.push(Entry {
                    name: text("DisplayName"),
                    location: expanded("InstallLocation"),
                    command: expanded("UninstallString"),
                    hidden: k.get_value::<u32, _>("SystemComponent").is_ok_and(|v| v == 1)
                        || !text("ParentKeyName").is_empty()
                        || text("DisplayName").is_empty(),
                    key,
                });
            }
        }
        all
    }

    /// The products Windows Installer has on record for this very file. There can be tens of
    /// thousands of files, so several threads look through them.
    fn owners(exe: &Path) -> Vec<String> {
        let path = "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\Installer\\UserData";
        let open =
            |path: &str| RegKey::predef(HKEY_LOCAL_MACHINE).open_subkey_with_flags(path, KEY_READ | KEY_WOW64_64KEY);
        let names = |path: &str| -> Vec<String> { open(path).iter().flat_map(|k| k.enum_keys().flatten()).collect() };
        let mut found = vec![];
        for user in names(path) {
            let path = format!("{path}\\{user}\\Components");
            let all = names(&path);
            std::thread::scope(|s| {
                let jobs: Vec<_> = all
                    .chunks(all.len() / 8 + 1)
                    .map(|part| {
                        s.spawn(|| match open(&path) {
                            Ok(parts) => part.iter().flat_map(|p| products_of(&parts, p, exe)).collect(),
                            Err(_) => vec![],
                        })
                    })
                    .collect();
                found.extend(jobs.into_iter().flat_map(|j| j.join().unwrap_or_default()));
            });
        }
        found
    }

    /// The products that installed a component, if that is this file.
    fn products_of(parts: &RegKey, component: &str, exe: &Path) -> Vec<String> {
        let Ok(k) = parts.open_subkey(component) else {
            return vec![];
        };
        let products = k.enum_values().flatten().map(|(product, _)| product);
        products
            .filter(|p| {
                // `C?\` marks a file that several products share.
                let file = k.get_value::<String, _>(p).unwrap_or_default().replacen('?', ":", 1);
                sys::same_path(Path::new(&file), exe)
            })
            .filter_map(|p| unpacked(&p))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::category::Category;

    fn found(kind: &str, name: &str, version: &str, exe: &Path) -> Found {
        Found {
            id: format!("{}{}", local::PREFIX, exe.display()),
            kind: kind.into(),
            name: name.into(),
            version: version.into(),
            exe: exe.into(),
            origin: Origin::Plain,
            server: false,
            latest: String::new(),
            launch: None,
            started: false,
            about: String::new(),
            dependency: false,
            category: Category::default(),
        }
    }

    /// A new folder that is not below the user's `AppData`, whose real path is known.
    struct Top(PathBuf);

    impl Top {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("mserver-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            Self(service::real(&dir))
        }

        fn file(&self, path: &str) -> PathBuf {
            let file: PathBuf = self.0.join(path).components().collect();
            std::fs::create_dir_all(file.parent().unwrap()).unwrap();
            std::fs::write(&file, "x").unwrap();
            file
        }

        fn program(&self, path: &str) -> PathBuf {
            self.file(&format!("{path}{}", std::env::consts::EXE_SUFFIX))
        }
    }

    impl Drop for Top {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn folders_of_their_own() {
        let top = Top::new("own");
        let own = |kind: &str, exe: &Path| {
            let dir = own_folder(kind, exe)?;
            Some(dir.strip_prefix(&top.0).unwrap().to_string_lossy().replace('\\', "/"))
        };
        for (kind, exe, mark, want) in [
            (
                "nginx",
                "nginx-1.28/nginx",
                "nginx-1.28/conf/nginx.conf",
                Some("nginx-1.28"),
            ),
            (
                "nginx",
                "local/nginx/sbin/nginx",
                "local/nginx/conf/nginx.conf",
                Some("local/nginx"),
            ),
            ("mysql", "my/bin/mysqld", "my/share/english/errmsg.sys", Some("my")),
            (
                "node",
                "fnm/v22.1.0/installation/bin/node",
                "fnm/v22.1.0/installation/include/node/x",
                Some("fnm/v22.1.0"),
            ),
            (
                "java",
                "a.jdk/Contents/Home/bin/java",
                "a.jdk/Contents/Home/lib/modules",
                Some("a.jdk"),
            ),
            ("java", "jdk-21/bin/java", "jdk-21/lib/modules", Some("jdk-21")),
            (
                "python",
                "py/3.12/bin/python3",
                "py/3.12/lib/python3.12/os.py",
                Some("py/3.12"),
            ),
            ("redis", "Redis-8/redis-server", "Redis-8/x", Some("Redis-8")),
            ("deno", ".deno/bin/deno", ".deno/x", Some(".deno")),
            (
                "postgresql",
                "P.app/Contents/Versions/17/bin/postgres",
                "P.app/Contents/Versions/17/share/postgresql/postgresql.conf.sample",
                Some("P.app"),
            ),
            // Nothing says that these folders are theirs.
            ("node", "tools/node", "tools/readme.txt", None),
            ("redis", "server/tools/redis-server", "server/tools/x", None),
            ("nginx", "all/nginx", "all/nginx.conf", None),
            (
                "node",
                "Other.app/Contents/node/bin/node",
                "Other.app/Contents/node/include/node/x",
                None,
            ),
        ] {
            top.file(mark);
            assert_eq!(own(kind, &top.program(exe)).as_deref(), want, "{exe}");
        }
    }

    #[test]
    fn folders_of_everything() {
        let home = PathBuf::from(std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap());
        let mut dirs = vec![
            home.clone(),
            home.parent().unwrap().into(),
            home.join(".local"),
            home.join("Downloads"),
        ];
        if cfg!(windows) {
            dirs.extend(
                [
                    "C:\\",
                    "C:\\Program Files",
                    "C:\\ProgramData",
                    "C:\\Windows",
                    "C:\\Windows\\System32",
                ]
                .map(PathBuf::from),
            );
            dirs.push(home.join("AppData\\Local\\Programs"));
        } else {
            dirs.extend(["/", "/usr", "/usr/local", "/opt", "/opt/homebrew", "/Applications"].map(PathBuf::from));
        }
        for d in dirs {
            assert!(shared(&d), "{}", d.display());
        }
        assert!(!shared(&home.join(".deno")));
        assert!(!shared(Path::new(if cfg!(windows) {
            "C:\\nginx"
        } else {
            "/usr/local/nginx"
        })));
    }

    #[test]
    fn versions_of_nvm() {
        let top = Top::new("nvm-remove");
        let list = [
            found(
                "node",
                "Node.js",
                "18.1.0",
                &top.program(".nvm/versions/node/v18.1.0/bin/node"),
            ),
            found(
                "node",
                "Node.js",
                "20.1.0",
                &top.program(".nvm/versions/node/v20.1.0/bin/node"),
            ),
            found("node", "Node.js", "16.1.0", &top.program("Roaming/nvm/v16.1.0/node")),
        ];
        let paths = Paths::new(top.0.join("data"));
        let way = |f: &Found| plan(&paths, f, &list).unwrap().way;
        let dir = |p: &str| -> PathBuf { top.0.join(p).components().collect() };
        assert_eq!(way(&list[0]), Way::Nvm(dir(".nvm/versions/node/v18.1.0")));
        assert_eq!(way(&list[2]), Way::Nvm(dir("Roaming/nvm/v16.1.0")));
        let p = plan(&paths, &list[0], &list).unwrap();
        assert!(p.with.is_empty() && p.text(&paths).contains("v18.1.0"));

        for (name, text) in [
            ("default", "v18.1.0\n"),
            ("old", "18.1.0"),
            ("new", "20"),
            ("other", "v18.1.01"),
        ] {
            top.file(&format!(".nvm/alias/{name}"));
            std::fs::write(top.0.join(".nvm/alias").join(name), text).unwrap();
        }
        forget_aliases(&dir(".nvm/versions/node/v18.1.0"));
        let mut left: Vec<_> = std::fs::read_dir(top.0.join(".nvm/alias"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        assert_eq!(left, ["new", "other"]);
    }

    #[test]
    fn what_is_left_alone() {
        let top = Top::new("alone");
        let paths = Paths::new(top.0.join("data"));
        let why = |f: &Found, list: &[Found]| plan(&paths, f, list).map(|p| p.way).unwrap_err().to_string();
        // Two different programs in one folder.
        top.file("both/conf/nginx.conf");
        let nginx = found("nginx", "Nginx", "1.28", &top.program("both/nginx"));
        let php = found("php", "PHP", "8.4", &top.program("both/php/php"));
        let list = [nginx.clone(), php];
        assert!(why(&nginx, &list).contains("PHP"));
        assert_eq!(
            plan(&paths, &nginx, &list[..1]).unwrap().way,
            Way::Folder(top.0.join("both"))
        );
        // The folder MServer keeps its own data in.
        top.file("data/redis/x");
        let own = found("redis", "Redis", "8", &top.program("data/redis/redis-server"));
        assert!(plan(&Paths::new(top.0.join("data/redis/deeper")), &own, &[]).is_err());
        // Another MServer's.
        top.file("Second/MServer.exe");
        top.file("Second/data/nginx/conf/nginx.conf");
        let theirs = found("nginx", "Nginx", "1", &top.program("Second/data/nginx/nginx"));
        assert!(why(&theirs, &[]).contains("MServer"));
        // Without anything that says whose the folder is.
        let loose = found("node", "Node.js", "22.1.0", &top.program("tools/node"));
        assert!(plan(&paths, &loose, &[]).is_err());
    }

    #[test]
    fn other_package_managers() {
        let top = Top::new("managers");
        let paths = Paths::new(top.0.join("data"));
        let exe = top.program("Scoop/apps/nodejs/22.1.0/node");
        let scoop = top.file("Scoop/shims/scoop.cmd");
        let f = found("node", "Node.js", "22.1.0", &exe);
        assert_eq!(
            plan(&paths, &f, &[]).unwrap().way,
            Way::Scoop {
                program: scoop,
                app: "nodejs".into()
            }
        );
        let f = found("nginx", "Nginx", "1", &top.program("chocolatey/lib/nginx/tools/nginx"));
        assert!(plan(&paths, &f, &[])
            .unwrap_err()
            .to_string()
            .contains("choco uninstall nginx"));
        let f = found("rust", "Rust", "1.90.0", &top.program(".cargo/bin/rustc"));
        let rustup = top.program(".cargo/bin/rustup");
        assert_eq!(plan(&paths, &f, &[]).unwrap().way, Way::Rustup(rustup));
    }

    #[test]
    fn product_codes() {
        // Those of Node.js 26.13.1 and Go 1.27.4, as Windows has them in both forms.
        for (packed, code) in [
            (
                "E75E98977F25EB54D9780E4C3C2757D2",
                "{7989E57E-52F7-45BE-9D87-E0C4C372752D}",
            ),
            (
                "373BBEF9F3C739642A69EBBB38DE4F4A",
                "{9FEBB373-7C3F-4693-A296-BEBB83EDF4A4}",
            ),
        ] {
            assert_eq!(unpacked(packed).as_deref(), Some(code));
        }
        assert_eq!(unpacked("short"), None);
    }

    #[test]
    #[cfg(windows)]
    fn installed_apps() {
        let entry = |key: &str, name: &str, location: &str, command: &str| Entry {
            key: key.into(),
            name: name.into(),
            location: location.into(),
            command: command.into(),
            hidden: false,
        };
        let node = "{7989E57E-52F7-45BE-9D87-E0C4C372752D}";
        let core = "{11111111-52F7-45BE-9D87-E0C4C372752D}";
        let mut all = vec![
            entry(
                "Bad",
                "Installed into everything",
                r"C:\Program Files\",
                r"C:\Program Files\x.exe",
            ),
            entry("xampp", "XAMPP", "", r#""C:\xampp\uninstall.exe""#),
            entry(
                "PG",
                "PostgreSQL 17",
                r"C:\Program Files\PostgreSQL\17",
                r"C:\Program Files\PostgreSQL\17\uninstall-postgresql.exe --mode x",
            ),
            entry(
                node,
                "Node.js",
                "",
                "MsiExec.exe /I{7989E57E-52F7-45BE-9D87-E0C4C372752D}",
            ),
            entry(
                "{py}",
                "Python 3.12.1 (64-bit)",
                "",
                r#""C:\Cache\{py}\python-3.12.1-amd64.exe"  /uninstall"#,
            ),
            entry(core, "Python 3.12.1 Core Interpreter (64-bit)", "", "MsiExec.exe /I{1}"),
            entry("uv", "uv", "", "winget uninstall --product-code uv"),
        ];
        all[5].hidden = true;
        let ask = |kind: &str, version: &str, exe: &str, owners: &[&str]| {
            let f = found(kind, kind, version, Path::new(exe));
            let owners: Vec<String> = owners.iter().map(|o| o.to_string()).collect();
            pick(&f, Path::new(exe), &all, || owners).map(|e| {
                e.map(|e| match e.0.way() {
                    Way::Registered { name, program, args } => (name, program.display().to_string(), args),
                    _ => unreachable!(),
                })
            })
        };
        let is = |name: &str, program: &str, args: &str| Some((name.into(), program.into(), args.into()));
        assert_eq!(
            ask("mysql", "8", r"C:\xampp\mysql\bin\mysqld.exe", &[]).unwrap(),
            is("XAMPP", r"C:\xampp\uninstall.exe", "")
        );
        assert_eq!(
            ask(
                "postgresql",
                "17",
                r"c:\program files\postgresql\17\bin\postgres.exe",
                &[]
            )
            .unwrap(),
            is(
                "PostgreSQL 17",
                r"C:\Program Files\PostgreSQL\17\uninstall-postgresql.exe",
                "--mode x"
            )
        );
        assert_eq!(
            ask("node", "26.13.1", r"C:\Program Files\nodejs\node.exe", &[node]).unwrap(),
            is("Node.js", "msiexec.exe", &format!("/x {node} /qb"))
        );
        assert_eq!(
            ask("python", "3.12.1", r"C:\Python312\python.exe", &[core]).unwrap(),
            is(
                "Python 3.12.1 (64-bit)",
                r"C:\Cache\{py}\python-3.12.1-amd64.exe",
                "/uninstall"
            )
        );
        assert!(
            ask("python", "3.11.0", r"C:\Python311\python.exe", &[core]).is_err(),
            "only a hidden part"
        );
        assert_eq!(
            ask("nginx", "1", r"C:\Program Files\nginx\nginx.exe", &[]).unwrap(),
            None
        );
        assert_eq!(
            all[6].uninstaller(),
            ("winget".into(), "uninstall --product-code uv".into())
        );
    }
}
