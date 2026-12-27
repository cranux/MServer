//! The Node page: versions, and which project uses which.

use crate::app::{self, fail, lock, on_ui, toast, work, Ctx};
use crate::store::{describe, Job};
use crate::{Api, Dialog, MainWindow, NodeRow, OtherNodeRow, ProjectRow, ReleaseRow};
use mserver_core::local::{self, Found, Origin};
use mserver_core::node::{self, choose};
use mserver_core::{envvar, msg, sys};
use slint::{ComponentHandle, Model};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

pub const PAGE: i32 = 7;

/// Installations share the job list with the software page.
fn job_name(version: &str) -> String {
    format!("node {version}")
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_releases_open(move || releases(&c));
    let c = ctx.clone();
    api.on_releases_filter(move || filter(&c));
    let c = ctx.clone();
    api.on_node_install(move |v| install(&c, v.to_string()));
    let c = ctx.clone();
    api.on_node_cancel(move |v| {
        if let Some(j) = lock(&c.jobs).get(&job_name(&v)) {
            j.cancel.store(true, Ordering::Relaxed);
        }
    });
    let c = ctx.clone();
    api.on_node_uninstall(move |v| ask_uninstall(&c, v.to_string()));
    let c = ctx.clone();
    api.on_node_global(move |choice| {
        remember(&c);
        if let Err(e) = node::set_global(&c.paths, &choice) {
            fail(&c, &e);
        }
        show(&c);
    });
    let c = ctx.clone();
    api.on_node_folder(move |v| work(&c, move |ctx| sys::open(node::home(&ctx.paths, &v))));
    let c = ctx.clone();
    api.on_node_terminal(move || {
        let mut new = c.settings();
        new.enable_env = true;
        crate::prefs::set_env(&c, new);
    });
    let c = ctx.clone();
    api.on_node_first(move || {
        app::dialog_work(&c, |ctx| {
            let r = if cfg!(windows) {
                let bin = ctx.paths.bin().display().to_string();
                sys::run_elevated(&["--system-path", "add", &bin])
            } else {
                // Writes MServer's line again, after what others have added since.
                envvar::apply(&ctx.paths, &ctx.settings())
            };
            on_ui(ctx, |ctx, _, _| show(ctx));
            r
        })
    });
    let c = ctx.clone();
    api.on_project_add(move || {
        let ctx = c.clone();
        crate::pick_folder(&c, move |_, dir| {
            let dir = PathBuf::from(dir);
            remember(&ctx);
            if let Some(v) = node::suggest(&ctx.paths, &dir) {
                if let Err(e) = node::set_project(&ctx.paths, &dir, &v) {
                    fail(&ctx, &e);
                }
            }
            show(&ctx);
        })
    });
    let c = ctx.clone();
    api.on_project_version(move |dir, choice| {
        remember(&c);
        if let Err(e) = node::set_project(&c.paths, Path::new(dir.as_str()), &choice) {
            fail(&c, &e);
        }
        show(&c);
    });
    let c = ctx.clone();
    api.on_project_folder(move |dir| work(&c, move |_| sys::open(dir.as_str())));
    let c = ctx.clone();
    api.on_project_remove(move |dir| {
        if let Err(e) = node::remove_project(&c.paths, Path::new(dir.as_str())) {
            fail(&c, &e);
        }
        show(&c);
    });
}

/// "Jod" for 22.x, or nothing for a version without long-term support.
fn name_of_line(version: &str) -> String {
    let name = choose::code_name(version).unwrap_or_default();
    let mut rest = name.chars();
    rest.next()
        .map_or(String::new(), |c| c.to_uppercase().chain(rest).collect())
}

/// A Node found earlier may not be written down yet, if this is the first time one is chosen.
fn remember(ctx: &Ctx) {
    let found = lock(&ctx.local).clone();
    if let Err(e) = node::remember(&ctx.paths, &found, false) {
        fail(ctx, &e);
    }
}

/// What can be chosen for a project: what is written down for it, and what is shown.
fn choices(installed: &[String], others: &[&Found]) -> Vec<(String, String)> {
    let names: Vec<String> = others
        .iter()
        .map(|f| {
            let version = node::plain_version(&f.version);
            match f.origin {
                Origin::Brew { .. } => msg!("{}（Homebrew）", "{} (Homebrew)", "{} (Homebrew)", version),
                _ => msg!("{}（本机）", "{} (this computer)", "{} (cet ordinateur)", version),
            }
        })
        .collect();
    let own = installed.iter().map(|v| (v.clone(), v.clone()));
    let others = others.iter().zip(&names).map(|(f, name)| {
        let dir = f.node_folder().display().to_string();
        // Two of the same version differ in where they are.
        let same = names.iter().filter(|n| *n == name).count() > 1;
        let shown = if same {
            format!("{} ({dir})", node::plain_version(&f.version))
        } else {
            name.clone()
        };
        (dir, shown)
    });
    own.chain(others).collect()
}

pub fn show(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let config = node::config(&ctx.paths).unwrap_or_else(|e| {
        fail(ctx, &e);
        Default::default()
    });
    let installed = node::installed(&ctx.paths);
    let jobs = lock(&ctx.jobs).clone();
    let mut versions = installed.clone();
    versions.extend(jobs.keys().filter_map(|k| k.strip_prefix("node ").map(String::from)));
    versions.sort_by_key(|v| std::cmp::Reverse(choose::parse_version(v)));
    versions.dedup();
    let rows = versions
        .iter()
        .map(|v| {
            let job = jobs.get(&job_name(v));
            NodeRow {
                version: v.into(),
                lts: name_of_line(v).into(),
                global: *v == config.global,
                busy: job.is_some(),
                can_cancel: job.is_some_and(|j| j.can_cancel),
                status: job.map(|j| j.status.as_str()).unwrap_or_default().into(),
                progress: job.map_or(0.0, |j| j.progress),
            }
        })
        .collect();
    app::sync(api.get_nodes(), rows, |m| api.set_nodes(m));

    let found = lock(&ctx.local).clone();
    let others = local::nodes(&found);
    let is = |choice: &str, dir: &Path| choose::is_folder(choice) && choose::same_dir(Path::new(choice), dir);
    let rows = others
        .iter()
        .map(|f| {
            let dir = f.node_folder();
            OtherNodeRow {
                id: f.id.as_str().into(),
                version: f.version.as_str().into(),
                lts: name_of_line(node::plain_version(&f.version)).into(),
                origin: if matches!(f.origin, Origin::Brew { .. }) {
                    "Homebrew".into()
                } else {
                    "".into()
                },
                global: is(&config.global, &dir),
                busy: lock(&ctx.busy).contains(&f.id),
                dir: dir.display().to_string().into(),
            }
        })
        .collect();
    app::sync(api.get_other_nodes(), rows, |m| api.set_other_nodes(m));

    let old = api.get_projects();
    let all = choices(&installed, &others);
    let rows = config
        .projects
        .iter()
        .enumerate()
        .map(|(i, (dir, choice))| {
            let (mut values, mut choices): (Vec<_>, Vec<_>) = all.iter().cloned().unzip();
            let index = values.iter().position(|v| v == choice || is(choice, Path::new(v)));
            let index = index.unwrap_or_else(|| {
                values.push(choice.clone());
                choices.push(msg!("{}（未安装）", "{} (not installed)", "{} (non installé)", choice));
                choices.len() - 1
            });
            ProjectRow {
                name: dir
                    .file_name()
                    .unwrap_or(dir.as_os_str())
                    .to_string_lossy()
                    .as_ref()
                    .into(),
                dir: dir.display().to_string().into(),
                choices: app::keep_strings(old.row_data(i).map(|o| o.choices), choices),
                values: app::keep_strings(old.row_data(i).map(|o| o.values), values),
                index: index as i32,
            }
        })
        .collect();
    app::sync(old, rows, |m| api.set_projects(m));
    let installing = jobs.keys().any(|k| k.starts_with("node "));
    let used = node::in_use(&ctx.paths);
    api.set_node_used(used);
    // Finding the only one there is to use is as good as finding MServer's launcher.
    let only = (installed.is_empty() && config.projects.is_empty()).then_some(config.global);
    look_in_front(ctx, &api, used, installing, only);
}

/// Shows whether terminals find another Node first.
fn look_in_front(ctx: &Ctx, api: &Api, used: bool, installing: bool, only: Option<String>) {
    let look = move |ctx: &Ctx| {
        let fine = |d: &PathBuf| only.as_ref().is_some_and(|o| choose::same_dir(Path::new(o), d));
        let front = envvar::node_in_front(&ctx.paths).filter(|d| !fine(d));
        front.map(|d| d.display().to_string()).unwrap_or_default()
    };
    if cfg!(windows) {
        let front = if used { look(ctx) } else { String::new() };
        return api.set_node_in_front(front.into());
    }
    static LATEST: AtomicUsize = AtomicUsize::new(0);
    if !used || !ctx.settings().enable_env {
        // Also for a shell that is still being asked.
        LATEST.fetch_add(1, Ordering::Relaxed);
        return api.set_node_in_front("".into());
    }
    // This starts a shell, so not on this thread, and not for every step of a download.
    if installing {
        return;
    }
    let mine = LATEST.fetch_add(1, Ordering::Relaxed) + 1;
    work(ctx, move |ctx| {
        let front = look(ctx);
        on_ui(ctx, move |_, _, api| {
            if LATEST.load(Ordering::Relaxed) == mine {
                api.set_node_in_front(front.into());
            }
        });
        Ok(())
    });
}

// ---- installing ----------------------------------------------------------------------------

fn releases(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    api.set_release_search("".into());
    api.set_dialog(Dialog::Releases);
    let known = !lock(&ctx.releases).is_empty();
    api.set_working(!known);
    filter(ctx);
    if known {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = node::releases();
        on_ui(&ctx, move |ctx, _, api| {
            api.set_working(false);
            match r {
                Ok(list) => *lock(&ctx.releases) = list,
                Err(e) => {
                    api.set_dialog(Dialog::None);
                    fail(ctx, &e);
                }
            }
            filter(ctx);
        });
    });
}

/// The newest of each major version, or whatever matches the search.
fn filter(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let search = api.get_release_search().trim().trim_start_matches('v').to_lowercase();
    let installed = node::installed(&ctx.paths);
    let jobs = lock(&ctx.jobs).clone();
    let mut last = 0;
    let rows = lock(&ctx.releases)
        .iter()
        .filter(|r| {
            if !search.is_empty() {
                return r.version.starts_with(&search) || r.lts.to_lowercase().starts_with(&search);
            }
            let major = choose::parse_version(&r.version).map_or(0, |v| v[0]);
            std::mem::replace(&mut last, major) != major
        })
        .map(|r| ReleaseRow {
            version: r.version.as_str().into(),
            lts: r.lts.as_str().into(),
            date: r.date.as_str().into(),
            state: if installed.contains(&r.version) {
                2
            } else if jobs.contains_key(&job_name(&r.version)) {
                1
            } else {
                0
            },
        })
        .collect();
    app::sync(api.get_releases(), rows, |m| api.set_releases(m));
}

fn install(ctx: &Ctx, version: String) {
    let name = job_name(&version);
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = lock(&ctx.jobs);
        if jobs.contains_key(&name) {
            return;
        }
        let job = Job {
            status: msg!("正在连接…", "Connecting…", "Connexion…"),
            progress: -1.0,
            can_cancel: true,
            cancel: cancel.clone(),
        };
        jobs.insert(name.clone(), job);
    }
    let changed = |ctx: &Ctx| {
        on_ui(ctx, |ctx, _, _| {
            show(ctx);
            filter(ctx);
        })
    };
    changed(ctx);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = node::install(&ctx.paths, &version, &cancel, &|step| {
            let (status, progress, can_cancel) = describe(step);
            if let Some(j) = lock(&ctx.jobs).get_mut(&name) {
                j.status = status;
                j.progress = progress;
                j.can_cancel = can_cancel;
            }
            on_ui(&ctx, |ctx, _, _| show(ctx));
        });
        lock(&ctx.jobs).remove(&name);
        changed(&ctx);
        match r {
            Ok(()) => toast(
                &ctx,
                msg!(
                    "Node {} 已安装",
                    "Node {} is installed",
                    "Node {} est installé",
                    version
                ),
            ),
            Err(_) if cancel.load(Ordering::Relaxed) => {}
            Err(e) => fail(&ctx, &e.context(format!("Node {version}"))),
        }
    });
}

fn ask_uninstall(ctx: &Ctx, version: String) {
    let used: Vec<String> = node::projects(&ctx.paths)
        .unwrap_or_default()
        .iter()
        .filter(|p| p.choice == version)
        .map(|p| p.dir.display().to_string())
        .collect();
    let mut text = msg!(
        "卸载 Node {}？用它全局安装的 npm 包会一起删除。",
        "Uninstall Node {}? The npm packages installed globally with it go too.",
        "Désinstaller Node {} ? Les paquets npm installés globalement avec lui disparaissent aussi.",
        version
    );
    if !used.is_empty() {
        text += "\n\n";
        text += &msg!(
            "这些项目正在使用它：",
            "These projects use it:",
            "Ces projets l'utilisent :"
        );
        text += "\n";
        text += &used.join("\n");
    }
    let ok = msg!("卸载", "Uninstall", "Désinstaller");
    app::confirm(ctx, ok.clone(), text, ok, move |ctx| {
        work(ctx, move |ctx| {
            let r = node::uninstall(&ctx.paths, &version);
            on_ui(ctx, |ctx, _, _| show(ctx));
            r
        });
    });
}

/// Brings the launchers up to date after MServer itself was.
pub fn start(ctx: &Ctx) {
    work(ctx, |ctx| node::refresh_commands(&ctx.paths));
}

pub fn language_changed(ctx: &Ctx) {
    if let Err(e) = node::save_language(&ctx.paths) {
        fail(ctx, &e);
    }
}

pub fn terminal_enabled(ctx: &Ctx) {
    toast(
        ctx,
        msg!(
            "新打开的终端会使用这些设置",
            "New terminals use these settings",
            "Les nouveaux terminaux utilisent ces réglages"
        ),
    );
}
