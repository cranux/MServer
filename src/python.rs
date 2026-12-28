//! The Python page. uv does the work and knows what is installed and chosen; this shows it, and the
//! environments of conda.

use crate::app::{self, fail, lock, on_ui, toast, work, Ctx};
use crate::node::look_in_front;
use crate::store::{describe, Job};
use crate::{Api, Dialog, EnvRow, MainWindow, ProjectRow, ReleaseRow, VersionRow};
use anyhow::{Context, Result};
use mserver_core::conda::Env;
use mserver_core::node::choose::same_dir;
use mserver_core::python::choose::{self, Python};
use mserver_core::python::{self, Pick, Uv};
use mserver_core::{catalog, msg, sys};
use slint::{ComponentHandle, Model};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

pub const PAGE: i32 = 9;

#[derive(Default)]
pub struct State {
    pub uv: Option<Uv>,
    /// Whether uv was looked for, so that it is known to be missing.
    pub looked: bool,
    /// Every version there is, once it was asked for.
    pub releases: Vec<Python>,
    /// What uv takes for the projects without a choice, as of when it was last asked.
    pub picks: Vec<Pick>,
}

/// Installations share the job list with the software page.
fn job_name(key: &str) -> String {
    format!("python {key}")
}

fn uv(ctx: &Ctx) -> Result<Uv> {
    lock(&ctx.python).uv.clone().context("uv")
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_python_releases_open(move || releases(&c));
    let c = ctx.clone();
    api.on_python_releases_filter(move || filter(&c));
    let c = ctx.clone();
    api.on_python_install(move |key| {
        install(&c, key.to_string());
        choose_row(&c, key.into());
    });
    let c = ctx.clone();
    api.on_python_cancel(move |key| {
        if let Some(j) = lock(&c.jobs).get(&job_name(&key)) {
            j.cancel.store(true, Ordering::Relaxed);
        }
    });
    let c = ctx.clone();
    api.on_python_uninstall(move |key| ask_uninstall(&c, key.to_string()));
    let c = ctx.clone();
    api.on_python_global(move |key| change(&c, move |ctx, uv| python::set_global(&ctx.paths, uv, &key)));
    let c = ctx.clone();
    api.on_python_folder(move |key| {
        let dir = folder(&c);
        work(&c, move |_| sys::open(dir.context("uv")?.join(key.as_str())))
    });
    let c = ctx.clone();
    api.on_python_terminal(move || {
        work(&c, |ctx| {
            // Without uv, an environment was chosen.
            if let Ok(uv) = uv(ctx) {
                python::take_over(&ctx.paths, &uv)?;
            }
            on_ui(ctx, |ctx, _, _| {
                let mut new = ctx.settings();
                if !new.enable_env {
                    new.enable_env = true;
                    crate::prefs::set_env(ctx, new);
                }
            });
            Ok(())
        })
    });
    let c = ctx.clone();
    api.on_python_project_add(move || {
        let ctx = c.clone();
        crate::pick_folder(&c, move |_, dir| {
            work(&ctx, move |ctx| {
                let r = python::add_project(&ctx.paths, uv(ctx).ok().as_ref(), Path::new(&dir));
                show_again(ctx);
                r
            })
        })
    });
    let c = ctx.clone();
    api.on_python_project_version(move |dir, value| {
        work(&c, move |ctx| {
            let dir = Path::new(dir.as_str());
            let r = match (value.strip_prefix('='), value.strip_prefix('@')) {
                (Some(""), _) => python::reset_project(&ctx.paths, dir),
                (Some(key), _) => uv(ctx).and_then(|uv| python::set_project(&ctx.paths, &uv, dir, key)),
                (_, env) => python::set_project_env(&ctx.paths, dir, env.map(Path::new)),
            };
            show_again(ctx);
            r
        })
    });
    let c = ctx.clone();
    api.on_python_project_remove(move |dir| {
        let dir = PathBuf::from(dir.as_str());
        let file = dir.join(choose::FILE).is_file();
        if let Err(e) = python::remove_project(&c.paths, &dir) {
            fail(&c, &e);
        } else if file {
            toast(
                &c,
                msg!(
                    "只是从列表移除，目录里的 .python-version 仍然有效",
                    "Only taken off the list; the folder's .python-version still applies",
                    "Seulement retiré de la liste ; le .python-version du dossier reste valable"
                ),
            );
        }
        show(&c);
    });
    let c = ctx.clone();
    api.on_uv_command_copy(move |command| match sys::set_clipboard(&command) {
        Ok(()) => toast(&c, msg!("已复制：{}", "Copied: {}", "Copié : {}", command)),
        Err(e) => fail(&c, &e),
    });
}

/// Has uv do something small, and shows what came of it.
fn change(ctx: &Ctx, f: impl FnOnce(&Ctx, &Uv) -> Result<()> + Send + 'static) {
    work(ctx, move |ctx| {
        let r = uv(ctx).and_then(|uv| f(ctx, &uv));
        show_again(ctx);
        r
    });
}

/// [`show`] after something changed that uv goes by. Takes a moment, so not for the interface's
/// own thread.
pub fn show_again(ctx: &Ctx) {
    let picks = uv(ctx).map(|uv| python::picks(&ctx.paths, &uv)).unwrap_or_default();
    lock(&ctx.python).picks = picks;
    on_ui(ctx, |ctx, _, _| show(ctx));
}

/// Where the versions are. They work without uv too.
pub fn folder(ctx: &Ctx) -> Option<PathBuf> {
    let known = lock(&ctx.python).uv.as_ref().map(|u| u.dir.clone());
    known.or_else(|| Some(python::config(&ctx.paths).ok()??.dir))
}

/// "PyPy", or whatever else keeps it from being the usual one.
fn tag_of(p: &Python) -> String {
    let mut words = vec![];
    match p.implementation.as_str() {
        "cpython" => {}
        "pypy" => words.push("PyPy".to_string()),
        "graalpy" => words.push("GraalPy".into()),
        other => words.push(other.into()),
    }
    match p.variant.as_str() {
        "" => {}
        "freethreaded" => words.push(msg!("无 GIL", "no GIL", "sans GIL")),
        other => words.push(other.into()),
    }
    if !p.native() {
        words.push(p.arch.clone());
    }
    if p.preview() {
        words.push(msg!("预览版", "preview", "préversion"));
    }
    words.join(" ")
}

/// How to tell one from the others in a menu.
pub fn name_of(p: &Python) -> String {
    format!("{} {}", p.version, tag_of(p)).trim().into()
}

/// Every version and environment in the list of the page.
pub fn listed(api: &Api) -> app::Listed {
    let (versions, envs) = (api.get_pythons(), api.get_envs());
    let versions = versions.iter().map(|v| (v.id, v.global));
    // It has no folder before it is made.
    let name = |e: EnvRow| (if e.dir.is_empty() { e.name } else { e.dir }, e.global);
    versions.chain(envs.iter().map(name)).collect()
}

/// Shows this version or environment beside the list.
pub fn choose_row(ctx: &Ctx, name: String) {
    on_ui(ctx, move |_, _, api| {
        if let Some(i) = app::place(&listed(&api), &name) {
            api.set_python_at(i);
        }
    });
}

pub fn show(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let (before, at) = (listed(&api), api.get_python_at());
    crate::conda::show(ctx);
    let jobs = lock(&ctx.jobs).clone();
    let (uv, looked) = {
        let state = lock(&ctx.python);
        (state.uv.clone(), state.looked)
    };
    let job = jobs.get(catalog::UV);
    api.set_uv_missing(looked && uv.is_none());
    api.set_uv_busy(job.is_some());
    api.set_uv_status(job.map(|j| j.status.as_str()).unwrap_or_default().into());
    api.set_uv_progress(job.map_or(0.0, |j| j.progress));
    api.set_uv_own(uv.as_ref().is_some_and(|u| u.own));
    api.set_uv_version(uv.as_ref().map(|u| u.version.as_str()).unwrap_or_default().into());
    let path = uv.as_ref().map(|u| u.exe.display().to_string());
    api.set_uv_path(path.unwrap_or_default().into());

    let installed = folder(ctx).map(|d| choose::installed(&d)).unwrap_or_default();
    let spec = python::global_spec().filter(|_| python::global_env(&ctx.paths).is_none());
    let global = spec.and_then(|s| choose::matching(&s, &installed).map(|p| p.key.clone()));
    let mut versions = installed.clone();
    let coming = jobs.keys().filter_map(|k| Python::parse(k.strip_prefix("python ")?));
    versions.extend(coming.filter(|p| !installed.contains(p)));
    choose::sort(&mut versions);
    let rows = versions
        .iter()
        .map(|p| {
            let job = jobs.get(&job_name(&p.key));
            VersionRow {
                id: p.key.as_str().into(),
                version: p.version.as_str().into(),
                tag: tag_of(p).into(),
                global: global.as_ref() == Some(&p.key),
                busy: job.is_some(),
                can_cancel: job.is_some_and(|j| j.can_cancel),
                status: job.map(|j| j.status.as_str()).unwrap_or_default().into(),
                progress: job.map_or(0.0, |j| j.progress),
            }
        })
        .collect();
    app::sync(api.get_pythons(), rows, |m| api.set_pythons(m));
    api.set_python_at(app::follow(&before, at, &listed(&api)));

    let projects = python::projects(&ctx.paths).unwrap_or_else(|e| {
        fail(ctx, &e);
        vec![]
    });
    let envs = crate::conda::with_python(ctx);
    let picks = lock(&ctx.python).picks.clone();
    let old = api.get_python_projects();
    let rows = projects
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let pick = picks.iter().find(|x| x.dir == p.dir).map(|x| x.version.as_str());
            let by_itself = p.requires.as_deref().map(|r| pick.unwrap_or(r));
            let (index, choices, values) = choices(by_itself, p.spec.as_deref(), p.env.as_deref(), &installed, &envs);
            ProjectRow {
                name: p
                    .dir
                    .file_name()
                    .unwrap_or(p.dir.as_os_str())
                    .to_string_lossy()
                    .as_ref()
                    .into(),
                dir: p.dir.display().to_string().into(),
                choices: app::keep_strings(old.row_data(i).map(|o| o.choices), choices),
                values: app::keep_strings(old.row_data(i).map(|o| o.values), values),
                index: index as i32,
            }
        })
        .collect();
    app::sync(old, rows, |m| api.set_python_projects(m));

    let used = choose::commands(ctx.paths.root()).contains(&"python");
    api.set_python_used(used);
    if ctx.page.load(Ordering::Relaxed) != PAGE {
        return;
    }
    static LATEST: AtomicUsize = AtomicUsize::new(0);
    let installing = jobs.keys().any(|k| k.starts_with("python "));
    let names: &[&str] = if cfg!(windows) {
        &["python"]
    } else {
        &["python3", "python"]
    };
    look_in_front(
        ctx,
        &api,
        names,
        &LATEST,
        (used, installing),
        |_| false,
        |api, dir| api.set_python_in_front(dir),
    );
}

/// The menu of a project: what is chosen, the texts, and what each stands for: `=` and uv's name
/// for a version, `@` and the folder of an environment, only `=` for none of its own, or nothing for
/// what the file says now. `by_itself` is what a `pyproject.toml` leads to without a choice.
fn choices(
    by_itself: Option<&str>,
    spec: Option<&str>,
    env: Option<&Path>,
    installed: &[Python],
    envs: &[Env],
) -> (usize, Vec<String>, Vec<String>) {
    let mut texts = vec![match by_itself {
        Some(version) => format!("{version} ({})", choose::PROJECT),
        None => msg!("跟随全局版本", "Same as everywhere", "Comme partout ailleurs"),
    }];
    let mut values = vec!["=".to_string()];
    texts.extend(installed.iter().map(name_of));
    values.extend(installed.iter().map(|p| format!("={}", p.key)));
    let name = |e: &Env| format!("{} (conda, {})", e.name, e.python.as_deref().unwrap_or_default());
    texts.extend(envs.iter().map(name));
    values.extend(envs.iter().map(|e| format!("@{}", e.dir.display())));
    let of_uv = |spec: &str| installed.iter().position(|p| p.request() == spec || p.key == spec);
    if let Some(env) = env {
        let i = envs.iter().position(|e| same_dir(&e.dir, env));
        if i.is_none() {
            let name = env.file_name().unwrap_or(env.as_os_str()).to_string_lossy();
            texts.push(msg!(
                "{}（没有这个环境）",
                "{} (no such environment)",
                "{} (environnement absent)",
                name
            ));
            values.push(format!("@{}", env.display()));
        }
        let i = i.map_or(texts.len() - 1, |i| installed.len() + i + 1);
        if let Some(spec) = spec.filter(|s| of_uv(s).is_none()) {
            // What would count without the environment.
            texts.push(format!("{spec} (.python-version)"));
            values.push(String::new());
        }
        return (i, texts, values);
    }
    let Some(spec) = spec else {
        return (0, texts, values);
    };
    if let Some(i) = of_uv(spec) {
        return (i + 1, texts, values);
    }
    let plain = Python::parse(spec).is_some() || spec.split('.').all(|n| n.parse::<u32>().is_ok());
    texts.push(match choose::matching(spec, installed) {
        Some(p) => format!("{spec} ({})", p.version),
        None if plain => msg!(
            "{}（uv 未安装）",
            "{} (not installed by uv)",
            "{} (non installé par uv)",
            spec
        ),
        // uv has to find out.
        None => spec.into(),
    });
    values.push(String::new());
    (texts.len() - 1, texts, values)
}

/// Looks for uv, which may have been installed, updated or removed, and then shows everything.
pub fn look(ctx: &Ctx) {
    work(ctx, look_now);
}

/// [`look`], done before it returns.
pub fn look_now(ctx: &Ctx) -> Result<()> {
    let uv = python::find_uv(&ctx.paths);
    let r = ctx.paths.check().and_then(|_| python::refresh(&ctx.paths, uv.as_ref()));
    {
        let mut state = lock(&ctx.python);
        state.uv = uv;
        state.looked = true;
    }
    show_again(ctx);
    r
}

// ---- installing ----------------------------------------------------------------------------

fn releases(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    api.set_release_search("".into());
    api.set_dialog(Dialog::PythonReleases);
    // uv may be another one by now, and answers at once.
    api.set_working(lock(&ctx.python).releases.is_empty());
    filter(ctx);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = uv(&ctx).and_then(|uv| python::releases(&ctx.paths, &uv));
        on_ui(&ctx, move |ctx, _, api| {
            api.set_working(false);
            match r {
                Ok(list) => lock(&ctx.python).releases = list,
                Err(e) => {
                    api.set_dialog(Dialog::None);
                    fail(ctx, &e);
                }
            }
            filter(ctx);
        });
    });
}

/// The newest of each minor version, or whatever matches the search.
pub fn offered<'a>(all: &'a [Python], search: &str) -> Vec<&'a Python> {
    let search = search.trim().to_lowercase();
    if !search.is_empty() {
        let fits = |p: &&Python| {
            p.version.starts_with(&search) || p.key.starts_with(&search) || p.variant.starts_with(&search)
        };
        return all.iter().filter(fits).collect();
    }
    let minor = |p: &Python| p.version.splitn(3, '.').take(2).collect::<Vec<_>>().join(".");
    let mut v: Vec<&Python> = vec![];
    for p in all.iter().filter(|p| p.usual()) {
        match v.last_mut().filter(|l| minor(l) == minor(p)) {
            // Previews are for those who look for them, once there is a final one.
            Some(last) if last.preview() && !p.preview() => *last = p,
            Some(_) => {}
            None => v.push(p),
        }
    }
    v
}

fn filter(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let installed = folder(ctx).map(|d| choose::installed(&d)).unwrap_or_default();
    let jobs = lock(&ctx.jobs).clone();
    let rows = offered(&lock(&ctx.python).releases, &api.get_release_search())
        .into_iter()
        .map(|p| ReleaseRow {
            id: p.key.as_str().into(),
            version: p.version.as_str().into(),
            tag: tag_of(p).into(),
            date: "".into(),
            state: if installed.contains(p) {
                2
            } else if jobs.contains_key(&job_name(&p.key)) {
                1
            } else {
                0
            },
        })
        .collect();
    app::sync(api.get_python_releases(), rows, |m| api.set_python_releases(m));
}

pub fn install(ctx: &Ctx, key: String) {
    let Some(what) = Python::parse(&key) else { return };
    let name = job_name(&key);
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
        let r = uv(&ctx).and_then(|uv| {
            python::install(&ctx.paths, &uv, &key, &cancel, &|step| {
                let (status, progress, can_cancel) = describe(step);
                if let Some(j) = lock(&ctx.jobs).get_mut(&name) {
                    j.status = status;
                    j.progress = progress;
                    j.can_cancel = can_cancel;
                }
                on_ui(&ctx, |ctx, _, _| show(ctx));
            })?;
            // The only Python there is should be the one that `python` starts.
            let other = uv.installed().len() > 1 || lock(&ctx.local).iter().any(|f| f.kind == "python");
            let chosen = python::global_spec().is_some() || python::global_env(&ctx.paths).is_some();
            if !chosen && !other {
                python::set_global(&ctx.paths, &uv, &key)?;
            }
            Ok(())
        });
        lock(&ctx.jobs).remove(&name);
        show_again(&ctx);
        changed(&ctx);
        let label = format!("Python {}", name_of(&what));
        let quiet = crate::agent::done(&name, &r);
        match r {
            Ok(()) => {
                toast(&ctx, msg!("{} 已安装", "{} is installed", "{} est installé", label));
                crate::local::scan(&ctx);
            }
            Err(_) if quiet || cancel.load(Ordering::Relaxed) => {}
            Err(e) => fail(&ctx, &e.context(label)),
        }
    });
}

fn ask_uninstall(ctx: &Ctx, key: String) {
    // uv is asked what depends on it.
    work(ctx, move |ctx| {
        let uv = uv(ctx)?;
        let text = python::removal_text(&ctx.paths, &uv, &key);
        let ok = msg!("卸载", "Uninstall", "Désinstaller");
        app::confirm(ctx, ok.clone(), text, ok, move |ctx| {
            work(ctx, move |ctx| {
                let r = python::uninstall(&ctx.paths, &uv, &key);
                show_again(ctx);
                crate::local::scan(ctx);
                r
            });
        });
        Ok(())
    });
}

/// The launchers have to know where uv is now. Without a choice made in MServer there are none.
pub fn start(ctx: &Ctx) {
    if python::config(&ctx.paths).is_ok_and(|c| c.is_some()) {
        look(ctx);
    }
}

pub fn language_changed(ctx: &Ctx) {
    if let Err(e) = python::save_language(&ctx.paths) {
        fail(ctx, &e);
    }
    show(ctx);
    filter(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pythons(list: &[&str]) -> Vec<Python> {
        let system = if cfg!(windows) { "windows" } else { "macos" };
        let key = |v: &&str| format!("{v}-{system}-{}-none", std::env::consts::ARCH);
        let mut v: Vec<Python> = list.iter().map(|v| Python::parse(&key(v)).unwrap()).collect();
        choose::sort(&mut v);
        v
    }

    #[test]
    fn the_newest_of_each_minor_version() {
        let all = pythons(&[
            "cpython-3.16.0a2",
            "cpython-3.16.0a3",
            "cpython-3.15.0rc1",
            "cpython-3.15.0b4",
            "cpython-3.14.2",
            "cpython-3.14.2+freethreaded",
            "cpython-3.14.10",
            "cpython-3.15.0",
            "pypy-3.11.15",
        ]);
        let found = |search: &str| -> Vec<String> { offered(&all, search).into_iter().map(name_of).collect() };
        mserver_core::i18n::set("en");
        assert_eq!(found(""), ["3.16.0a3 preview", "3.15.0", "3.14.10"]);
        assert_eq!(found("3.14"), ["3.14.10", "3.14.2", "3.14.2 no GIL"]);
        assert_eq!(found(" PyPy "), ["3.11.15 PyPy"]);
        assert_eq!(found("free"), ["3.14.2 no GIL"]);
        assert!(found("2.7").is_empty());
    }

    #[test]
    fn what_a_project_can_choose() {
        mserver_core::i18n::set("en");
        let have = pythons(&["cpython-3.14.10", "cpython-3.12.1", "cpython-3.12.1+freethreaded"]);
        let chosen = |spec: Option<&str>| {
            let (i, texts, values) = choices(None, spec, None, &have, &[]);
            assert_eq!(texts.len(), values.len());
            (texts[i].clone(), values[i].clone())
        };
        let free = &have[2].key;
        assert_eq!(chosen(None), ("Same as everywhere".into(), "=".into()));
        assert_eq!(chosen(Some("3.12.1")), ("3.12.1".into(), format!("={}", have[1].key)));
        assert_eq!(chosen(Some(free)), ("3.12.1 no GIL".into(), format!("={free}")));
        assert_eq!(chosen(Some("3.12")), ("3.12 (3.12.1)".into(), String::new()));
        assert_eq!(chosen(Some("3.9")).0, "3.9 (not installed by uv)");
        assert_eq!(chosen(Some(">=3.9")).0, ">=3.9");

        let envs = [Env {
            name: "data".into(),
            dir: "/envs/data".into(),
            base: false,
            python: Some("3.13.1".into()),
            java: None,
        }];
        let chosen = |spec: Option<&str>, env: &str| {
            let (i, texts, values) = choices(None, spec, Some(Path::new(env)), &have, &envs);
            assert_eq!(texts.len(), values.len());
            (texts[i].clone(), values[i].clone(), texts.len())
        };
        let data = ("data (conda, 3.13.1)".to_string(), "@/envs/data".to_string());
        assert_eq!(chosen(None, "/envs/data"), (data.0.clone(), data.1.clone(), 5));
        assert_eq!(
            chosen(Some("3.12.1"), "/envs/data"),
            (data.0.clone(), data.1.clone(), 5)
        );
        assert_eq!(chosen(Some("3.9"), "/envs/data"), (data.0, data.1, 6));
        assert_eq!(chosen(Some("3.9"), "/x/gone").0, "gone (no such environment)");

        // Without a choice, its pyproject.toml counts.
        let (i, texts, values) = choices(Some("3.12.1"), None, None, &have, &[]);
        assert_eq!(
            (texts[i].as_str(), values[i].as_str()),
            ("3.12.1 (pyproject.toml)", "=")
        );
        let (i, texts, values) = choices(Some(">=3.10"), Some("3.14.10"), None, &have, &[]);
        assert_eq!(
            (texts[i].as_str(), texts[0].as_str()),
            ("3.14.10", ">=3.10 (pyproject.toml)")
        );
        assert_eq!(values[0], "=");
    }
}
