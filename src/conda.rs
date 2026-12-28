//! conda, for the pages that need it: Java versions, and the environments on the Python page.

use crate::app::{self, fail, lock, on_ui, toast, work, Ctx};
use crate::store::{describe, Job};
use crate::{Api, Dialog, EnvRow, MainWindow};
use anyhow::{Context, Result};
use mserver_core::conda::{self, Conda, Env};
use mserver_core::install::Step;
use mserver_core::node::choose::same_dir;
use mserver_core::{catalog, msg, python};
use slint::ComponentHandle;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[derive(Default)]
pub struct State {
    pub conda: Option<Conda>,
    /// Whether it was looked for, so that it is known to be missing.
    pub looked: bool,
    pub envs: Vec<Env>,
    /// The Python versions for a new environment, once they were asked for.
    versions: Vec<String>,
}

/// Work on an environment shares the job list with the software page.
fn job_name(env: &str) -> String {
    format!("conda {env}")
}

pub fn conda(ctx: &Ctx) -> Result<Conda> {
    lock(&ctx.conda).conda.clone().context("conda")
}

/// Those on the Python page.
pub fn with_python(ctx: &Ctx) -> Vec<Env> {
    let envs = lock(&ctx.conda).envs.clone().into_iter();
    envs.filter(|e| e.python.is_some()).collect()
}

fn env(ctx: &Ctx, dir: &str) -> Result<Env> {
    let state = lock(&ctx.conda);
    let mut envs = state.envs.iter();
    envs.find(|e| e.dir == Path::new(dir)).cloned().context(dir.to_string())
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_env_new(move || new(&c));
    let c = ctx.clone();
    api.on_env_create(move || create(&c));
    let c = ctx.clone();
    api.on_env_cancel(move |name| cancel(&c, &job_name(&name)));
    let c = ctx.clone();
    api.on_env_global(move |dir| {
        work(&c, move |ctx| {
            let r = python::set_global_env(&ctx.paths, Path::new(dir.as_str()));
            on_ui(ctx, |ctx, _, _| crate::python::show(ctx));
            r
        })
    });
    let c = ctx.clone();
    api.on_env_remove(move |dir| ask_remove(&c, dir.to_string()));
}

pub fn cancel(ctx: &Ctx, job: &str) {
    if let Some(j) = lock(&ctx.jobs).get(job) {
        j.cancel.store(true, Ordering::Relaxed);
    }
}

/// What both pages show about conda, and the environments with a Python.
pub fn show(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let jobs = lock(&ctx.jobs).clone();
    let (conda, looked) = {
        let state = lock(&ctx.conda);
        (state.conda.clone(), state.looked)
    };
    let job = jobs.get(catalog::MICROMAMBA);
    api.set_conda_missing(looked && conda.is_none());
    api.set_conda_busy(job.is_some());
    api.set_conda_status(job.map(|j| j.status.as_str()).unwrap_or_default().into());
    api.set_conda_progress(job.map_or(0.0, |j| j.progress));
    api.set_conda_own(conda.as_ref().is_some_and(|c| c.own));
    api.set_conda_version(conda.as_ref().map(Conda::label).unwrap_or_default().into());
    let path = conda.as_ref().map(|c| c.exe.display().to_string());
    api.set_conda_path(path.unwrap_or_default().into());

    let global = python::global_env(&ctx.paths);
    let known = with_python(ctx);
    let coming = jobs.keys().filter_map(|k| k.strip_prefix("conda "));
    let coming = coming.filter(|n| !known.iter().any(|e| e.name == *n));
    let coming = coming.map(|n| Env {
        name: n.into(),
        dir: PathBuf::new(),
        base: false,
        python: None,
        java: None,
    });
    let mut envs: Vec<Env> = coming.chain(known.iter().cloned()).collect();
    envs.sort_by_key(|e| (!e.base, e.name.to_lowercase()));
    let rows = envs
        .iter()
        .map(|e| {
            let job = jobs.get(&job_name(&e.name));
            EnvRow {
                name: e.name.as_str().into(),
                version: e.python.clone().unwrap_or_default().into(),
                dir: e.dir.display().to_string().into(),
                global: global.as_ref().is_some_and(|g| same_dir(g, &e.dir)),
                can_remove: !e.base,
                busy: job.is_some(),
                can_cancel: job.is_some_and(|j| j.can_cancel),
                status: job.map(|j| j.status.as_str()).unwrap_or_default().into(),
                progress: job.map_or(0.0, |j| j.progress),
            }
        })
        .collect();
    let (before, at) = (crate::python::listed(&api), api.get_python_at());
    app::sync(api.get_envs(), rows, |m| api.set_envs(m));
    // The versions come first; they may not be known yet.
    if at >= 0 || lock(&ctx.python).looked {
        api.set_python_at(app::follow(&before, at, &crate::python::listed(&api)));
    }
}

/// Looks for conda and its environments, which may have changed in a terminal, and then shows
/// everything that depends on them.
pub fn look(ctx: &Ctx) {
    work(ctx, |ctx| {
        let r = refresh(ctx);
        on_ui(ctx, |ctx, _, _| {
            crate::python::show(ctx);
            crate::java::show(ctx);
        });
        r
    });
}

pub fn refresh(ctx: &Ctx) -> Result<()> {
    let known = lock(&ctx.conda).conda.clone();
    let conda = conda::find(&ctx.paths, known.as_ref());
    let envs = conda::envs(&ctx.paths, conda.as_ref());
    {
        let mut state = lock(&ctx.conda);
        state.conda = conda;
        state.envs = envs;
        state.looked = true;
    }
    crate::java::refresh(ctx)
}

/// Starts something that is shown with its progress; there is nothing to do if it runs already.
/// `f` returns what to say at the end.
pub fn start_job(
    ctx: &Ctx,
    name: String,
    label: String,
    changed: fn(&Ctx),
    f: impl FnOnce(&Ctx, &AtomicBool, &dyn Fn(Step)) -> Result<String> + Send + 'static,
) {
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
    on_ui(ctx, move |ctx, _, _| changed(ctx));
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = f(&ctx, &cancel, &|step| {
            let (status, progress, can_cancel) = describe(step);
            if let Some(j) = lock(&ctx.jobs).get_mut(&name) {
                j.status = status;
                j.progress = progress;
                j.can_cancel = can_cancel;
            }
            on_ui(&ctx, move |ctx, _, _| changed(ctx));
        });
        // What there is now takes the place of the job.
        let looked = refresh(&ctx);
        lock(&ctx.jobs).remove(&name);
        on_ui(&ctx, |ctx, _, _| {
            crate::python::show(ctx);
            crate::java::show(ctx);
            crate::java::filter(ctx);
        });
        let r = r.and_then(|done| looked.map(|_| done));
        let quiet = crate::agent::done(&name, &r);
        match r {
            Ok(done) => toast(&ctx, done),
            Err(_) if quiet || cancel.load(Ordering::Relaxed) => {}
            Err(e) => fail(&ctx, &e.context(label)),
        }
    });
}

// ---- environments --------------------------------------------------------------------------

fn new(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    api.set_env_name("".into());
    api.set_env_version(0);
    let known = lock(&ctx.conda).versions.clone();
    let asked = known.is_empty();
    api.set_env_versions(app::strings(known));
    api.set_dialog(Dialog::Env);
    if !asked {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = conda(&ctx).and_then(|c| python::versions_of_conda(&ctx.paths, &c));
        on_ui(&ctx, move |ctx, _, api| match r {
            Ok(list) => {
                api.set_env_versions(app::strings(list.clone()));
                lock(&ctx.conda).versions = list;
            }
            Err(e) => {
                if api.get_dialog() == Dialog::Env {
                    api.set_dialog(Dialog::None);
                    fail(ctx, &e);
                }
            }
        });
    });
}

fn create(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let name = api.get_env_name().trim().to_string();
    let version = lock(&ctx.conda).versions.get(api.get_env_version() as usize).cloned();
    let Some(version) = version else { return };
    if let Err(e) = conda::check_name(&name, &lock(&ctx.conda).envs) {
        return fail(ctx, &e);
    }
    api.set_dialog(Dialog::None);
    create_env(ctx, name.clone(), version);
    crate::python::choose_row(ctx, name);
}

/// Makes an environment with this version of Python, and pip.
pub fn create_env(ctx: &Ctx, name: String, version: String) {
    let label = msg!("conda 环境 {}", "conda environment {}", "environnement conda {}", name);
    start_job(ctx, job_name(&name), label, show, move |ctx, cancel, on| {
        let packages = [format!("python=={version}"), "pip".into()];
        let packages = [packages[0].as_str(), &packages[1]];
        conda::create(&ctx.paths, &conda(ctx)?, &name, &packages, cancel, on)?;
        Ok(msg!(
            "conda 环境 {} 已建好",
            "The conda environment {} is ready",
            "L'environnement conda {} est prêt",
            name
        ))
    });
}

fn ask_remove(ctx: &Ctx, dir: String) {
    let env = match env(ctx, &dir) {
        Ok(e) => e,
        Err(e) => return fail(ctx, &e),
    };
    let text = python::env_removal_text(&ctx.paths, &env);
    let ok = msg!("删除", "Delete", "Supprimer");
    app::confirm(ctx, ok.clone(), text, ok, move |ctx| remove_env(ctx, env));
}

pub fn remove_env(ctx: &Ctx, env: Env) {
    let done = msg!(
        "conda 环境 {} 已删除",
        "The conda environment {} is deleted",
        "L'environnement conda {} est supprimé",
        env.name
    );
    let label = env.name.clone();
    start_job(ctx, job_name(&env.name), label, show, move |ctx, _, on| {
        // Not something to stop halfway.
        on(Step::Configuring);
        python::remove_env(&ctx.paths, &conda(ctx)?, &env).map(|_| done)
    });
}
