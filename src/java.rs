//! The Java page: versions that conda installs, others on this computer, and which project uses
//! which.

use crate::app::{self, fail, lock, on_ui, work, Ctx};
use crate::conda::{conda, start_job};
use crate::node::look_in_front;
use crate::{Api, Dialog, MainWindow, OtherRow, ProjectRow, ReleaseRow, VersionRow};
use anyhow::{Context, Result};
use mserver_core::install::Step;
use mserver_core::java::{self, choose, From, Java};
use mserver_core::local::Origin;
use mserver_core::msg;
use mserver_core::node::choose::same_dir;
use slint::{ComponentHandle, Model};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

pub const PAGE: i32 = 10;

#[derive(Default)]
pub struct State {
    /// Every Java there is.
    pub all: Vec<Java>,
    /// Every version conda can install, once it was asked for.
    pub releases: Vec<String>,
    /// Where `JAVA_HOME` points to, if not to the global version.
    other_home: Option<PathBuf>,
}

fn job_name(version: &str) -> String {
    format!("java {version}")
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_java_releases_open(move || releases(&c));
    let c = ctx.clone();
    api.on_java_releases_filter(move || filter(&c));
    let c = ctx.clone();
    api.on_java_install(move |v| {
        install(&c, v.to_string());
        on_ui(&c, move |_, _, api| {
            if let Some(i) = app::place(&listed(&api), &v) {
                api.set_java_at(i);
            }
        });
    });
    let c = ctx.clone();
    api.on_java_cancel(move |v| crate::conda::cancel(&c, &job_name(&v)));
    let c = ctx.clone();
    api.on_java_uninstall(move |home| ask_uninstall(&c, home.to_string()));
    let c = ctx.clone();
    api.on_java_global(move |home| change(&c, move |ctx| java::set_global(&ctx.paths, Path::new(home.as_str()))));
    let c = ctx.clone();
    api.on_java_terminal(move || {
        change(&c, |ctx| {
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
    api.on_java_project_add(move || {
        let ctx = c.clone();
        crate::pick_folder(&c, move |_, dir| {
            change(&ctx, move |ctx| java::add_project(&ctx.paths, Path::new(&dir)))
        })
    });
    let c = ctx.clone();
    api.on_java_project_version(move |dir, home| {
        change(&c, move |ctx| {
            let home = Some(Path::new(home.as_str())).filter(|h| h.is_absolute());
            java::set_project(&ctx.paths, Path::new(dir.as_str()), home)
        })
    });
    let c = ctx.clone();
    api.on_java_project_remove(move |dir| {
        change(&c, move |ctx| java::remove_project(&ctx.paths, Path::new(dir.as_str())))
    });
}

/// Does something small about Java, which the launchers hear of, and shows what came of it.
fn change(ctx: &Ctx, f: impl FnOnce(&Ctx) -> Result<()> + Send + 'static) {
    work(ctx, move |ctx| {
        let all = lock(&ctx.java).all.clone();
        let r = java::take_over(&ctx.paths, &all).and_then(|_| f(ctx));
        lock(&ctx.java).other_home = java::other_home(&ctx.paths);
        on_ui(ctx, |ctx, _, _| show(ctx));
        r
    });
}

/// Finds out again which Javas there are.
pub fn refresh(ctx: &Ctx) -> Result<()> {
    let envs = lock(&ctx.conda).envs.clone();
    let found = lock(&ctx.local).clone();
    let all = java::all(&envs, &found);
    // Until conda was looked for, those in its environments would seem to be gone.
    let sure = lock(&ctx.conda).looked && ctx.paths.check().is_ok();
    let r = if sure { java::refresh(&ctx.paths, &all) } else { Ok(()) };
    let other_home = java::other_home(&ctx.paths);
    let mut state = lock(&ctx.java);
    state.all = all;
    state.other_home = other_home;
    r
}

fn tag_of(version: &str) -> String {
    if java::long_term(version) {
        "LTS".into()
    } else {
        String::new()
    }
}

/// Where one is from, if MServer did not install it.
fn origin_of(j: &Java) -> String {
    match &j.from {
        From::Env(e) => format!("conda · {}", e.name),
        From::Found(_, Origin::Brew { .. }) => "Homebrew".into(),
        From::Found(..) => String::new(),
    }
}

/// How to tell them apart in a menu.
fn names(all: &[Java]) -> Vec<String> {
    let short: Vec<String> = all
        .iter()
        .map(|j| format!("{} {}", j.version, j.vendor).trim().into())
        .collect();
    let twice = |n: &String| short.iter().filter(|s| *s == n).count() > 1;
    let place = |j: &Java| match &j.from {
        From::Env(e) => e.name.clone(),
        From::Found(..) => j.home.display().to_string(),
    };
    let list = all.iter().zip(&short);
    list.map(|(j, n)| {
        if twice(n) {
            format!("{n} ({})", place(j))
        } else {
            n.clone()
        }
    })
    .collect()
}

/// Every version in the list of the page.
fn listed(api: &Api) -> app::Listed {
    let (own, others) = (api.get_javas(), api.get_other_javas());
    let own = own.iter().map(|v| (v.id, v.global));
    own.chain(others.iter().map(|o| (o.dir, o.global))).collect()
}

pub fn show(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    crate::conda::show(ctx);
    let config = java::config(&ctx.paths).unwrap_or_else(|e| {
        fail(ctx, &e);
        None
    });
    let config = config.unwrap_or_default();
    let (all, other_home) = {
        let state = lock(&ctx.java);
        (state.all.clone(), state.other_home.clone())
    };
    let jobs = lock(&ctx.jobs).clone();
    let is_global = |home: &Path| !config.global.as_os_str().is_empty() && same_dir(&config.global, home);

    let row = |version: &str, home: Option<&Path>| {
        let job = jobs.get(&job_name(version));
        VersionRow {
            // A folder can only be shown once it is there.
            id: home.map_or(version.into(), |h| h.display().to_string().into()),
            version: version.into(),
            tag: tag_of(version).into(),
            global: home.is_some_and(is_global),
            busy: job.is_some(),
            can_cancel: job.is_some_and(|j| j.can_cancel),
            status: job.map(|j| j.status.as_str()).unwrap_or_default().into(),
            progress: job.map_or(0.0, |j| j.progress),
        }
    };
    let own: Vec<&Java> = all.iter().filter(|j| j.own_env().is_some()).collect();
    let mut rows: Vec<VersionRow> = own.iter().map(|j| row(&j.version, Some(&j.home))).collect();
    let coming = jobs.keys().filter_map(|k| k.strip_prefix("java "));
    rows.extend(
        coming
            .filter(|v| !own.iter().any(|j| j.version == *v))
            .map(|v| row(v, None)),
    );
    rows.sort_by_key(|r| std::cmp::Reverse(choose::numbers(&r.version)));
    let before = listed(&api);
    app::sync(api.get_javas(), rows, |m| api.set_javas(m));

    let busy = lock(&ctx.busy).clone();
    let rows = all
        .iter()
        .filter(|j| j.own_env().is_none())
        .map(|j| {
            let id = match &j.from {
                From::Env(_) => "",
                From::Found(id, _) => id,
            };
            OtherRow {
                id: id.into(),
                version: j.version.as_str().into(),
                tag: j.vendor.as_str().into(),
                origin: origin_of(j).into(),
                global: is_global(&j.home),
                busy: busy.contains(id),
                can_remove: !id.is_empty(),
                dir: j.home.display().to_string().into(),
            }
        })
        .collect();
    app::sync(api.get_other_javas(), rows, |m| api.set_other_javas(m));
    api.set_java_at(app::follow(&before, api.get_java_at(), &listed(&api)));

    let old = api.get_java_projects();
    let rows = config
        .projects
        .iter()
        .enumerate()
        .map(|(i, (dir, home))| {
            let (index, choices, values) = choices(dir, home, &all);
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
    app::sync(old, rows, |m| api.set_java_projects(m));

    let used = choose::commands(ctx.paths.root()).contains(&"java");
    api.set_java_used(used);
    let other_home = other_home.map(|h| h.display().to_string());
    api.set_java_home(other_home.unwrap_or_default().into());
    if ctx.page.load(Ordering::Relaxed) != PAGE {
        return;
    }
    static LATEST: AtomicUsize = AtomicUsize::new(0);
    let installing = jobs.keys().any(|k| k.starts_with("java "));
    look_in_front(
        ctx,
        &api,
        &["java"],
        &LATEST,
        (used, installing),
        |_| false,
        |api, dir| api.set_java_in_front(dir),
    );
}

/// What to call a Java that is not there any more: its version if conda had it, or its folder.
fn name_of_missing(home: &Path) -> String {
    let parts: Vec<_> = home.iter().map(|p| p.to_string_lossy()).collect();
    let env = parts.iter().skip_while(|p| *p != "envs").nth(1);
    if let Some(env) = env {
        return env.strip_prefix(java::ENV).unwrap_or(env).into();
    }
    // On a Mac the program is some folders further down.
    let folder = parts.iter().rfind(|p| *p != "Home" && *p != "Contents");
    folder.map(|p| p.to_string()).unwrap_or_default()
}

/// The menu of a project: what is chosen, the texts, and the home each stands for; none for what
/// the project's own file says, or for the global version.
fn choices(dir: &Path, chosen: &Path, all: &[Java]) -> (usize, Vec<String>, Vec<String>) {
    let homes: Vec<PathBuf> = all.iter().map(|j| j.home.clone()).collect();
    let by_itself = match choose::from_file(dir) {
        None => msg!("跟随全局版本", "Same as everywhere", "Comme partout ailleurs"),
        Some((spec, _)) => match choose::matching(&spec, &homes).and_then(|h| choose::version(&h)) {
            Some(v) if v == spec => spec,
            Some(v) => format!("{spec} ({v})"),
            None => msg!("{}（未安装）", "{} (not installed)", "{} (non installé)", spec),
        },
    };
    let mut texts = vec![by_itself];
    let mut values = vec![String::new()];
    texts.extend(names(all));
    values.extend(homes.iter().map(|h| h.display().to_string()));
    if chosen.as_os_str().is_empty() {
        return (0, texts, values);
    }
    let index = homes.iter().position(|h| same_dir(h, chosen)).map(|i| i + 1);
    let index = index.unwrap_or_else(|| {
        let name = name_of_missing(chosen);
        texts.push(msg!("{}（未安装）", "{} (not installed)", "{} (non installé)", name));
        values.push(chosen.display().to_string());
        texts.len() - 1
    });
    (index, texts, values)
}

// ---- installing ----------------------------------------------------------------------------

fn releases(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    api.set_release_search("".into());
    api.set_dialog(Dialog::JavaReleases);
    let known = !lock(&ctx.java).releases.is_empty();
    api.set_working(!known);
    filter(ctx);
    if known {
        return;
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = conda(&ctx).and_then(|c| java::releases(&ctx.paths, &c));
        on_ui(&ctx, move |ctx, _, api| {
            api.set_working(false);
            match r {
                Ok(list) => lock(&ctx.java).releases = list,
                Err(e) if api.get_dialog() == Dialog::JavaReleases => {
                    api.set_dialog(Dialog::None);
                    fail(ctx, &e);
                }
                Err(_) => {}
            }
            filter(ctx);
        });
    });
}

/// The newest of each major version, or whatever matches the search.
pub fn offered<'a>(all: &'a [String], search: &str) -> Vec<&'a String> {
    let search = search.trim().to_lowercase();
    if search == "lts" {
        let list = offered(all, "").into_iter();
        return list.filter(|v| java::long_term(v)).collect();
    }
    if !search.is_empty() {
        let search = choose::plain(&search);
        return all.iter().filter(|v| v.starts_with(&search)).collect();
    }
    let major = |v: &&String| choose::numbers(v).first().copied();
    let mut v: Vec<&String> = all.iter().collect();
    v.dedup_by_key(|v| major(v));
    v
}

pub fn filter(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let jobs = lock(&ctx.jobs).clone();
    let state = lock(&ctx.java);
    let there = |v: &str| state.all.iter().any(|j| j.version == v && j.own_env().is_some());
    let rows = offered(&state.releases, &api.get_release_search())
        .into_iter()
        .map(|v| ReleaseRow {
            id: v.into(),
            version: v.into(),
            tag: tag_of(v).into(),
            date: "".into(),
            state: if jobs.contains_key(&job_name(v)) {
                1
            } else if there(v) {
                2
            } else {
                0
            },
        })
        .collect();
    app::sync(api.get_java_releases(), rows, |m| api.set_java_releases(m));
}

pub fn install(ctx: &Ctx, version: String) {
    let changed = |ctx: &Ctx| {
        show(ctx);
        filter(ctx);
    };
    let label = format!("Java {version}");
    start_job(
        ctx,
        job_name(&version),
        label.clone(),
        changed,
        move |ctx, cancel, on| {
            let home = java::install(&ctx.paths, &conda(ctx)?, &version, cancel, on)?;
            crate::conda::refresh(ctx)?;
            let all = lock(&ctx.java).all.clone();
            java::take_over(&ctx.paths, &all)?;
            // The only Java there is should be the one that `java` starts.
            let chosen = java::config(&ctx.paths)?.is_some_and(|c| !c.global.as_os_str().is_empty());
            if all.len() == 1 && !chosen {
                java::set_global(&ctx.paths, &home)?;
            }
            Ok(msg!("{} 已安装", "{} is installed", "{} est installé", label))
        },
    );
}

fn ask_uninstall(ctx: &Ctx, home: String) {
    let all = lock(&ctx.java).all.clone();
    let java = all.into_iter().find(|j| j.home == Path::new(&home)).context(home);
    let java = match java {
        Ok(j) => j,
        Err(e) => return fail(ctx, &e),
    };
    let text = java::removal_text(&ctx.paths, &java);
    let ok = msg!("卸载", "Uninstall", "Désinstaller");
    app::confirm(ctx, ok.clone(), text, ok, move |ctx| uninstall(ctx, java));
}

pub fn uninstall(ctx: &Ctx, java: Java) {
    let label = format!("Java {}", java.version);
    let done = msg!("{} 已卸载", "{} is uninstalled", "{} est désinstallé", label);
    start_job(ctx, job_name(&java.version), label, show, move |ctx, _, on| {
        // Not something to stop halfway.
        on(Step::Configuring);
        java::uninstall(&ctx.paths, &conda(ctx)?, &java).map(|_| done)
    });
}

pub fn language_changed(ctx: &Ctx) {
    if let Err(e) = java::save_language(&ctx.paths) {
        fail(ctx, &e);
    }
    show(ctx);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn java(version: &str, vendor: &str, dir: &str) -> Java {
        Java {
            home: PathBuf::from(dir),
            version: version.into(),
            vendor: vendor.into(),
            from: From::Found(dir.into(), Origin::Plain),
        }
    }

    #[test]
    fn versions_that_are_offered() {
        let all = [
            "27.0.1.1",
            "21.0.13.1",
            "21.0.10",
            "17.0.21.1",
            "11.0.33.1",
            "8.0.514",
            "7.0.161",
        ];
        let all = all.map(String::from).to_vec();
        assert_eq!(
            offered(&all, ""),
            ["27.0.1.1", "21.0.13.1", "17.0.21.1", "11.0.33.1", "8.0.514", "7.0.161"]
        );
        assert_eq!(offered(&all, " 21"), ["21.0.13.1", "21.0.10"]);
        assert_eq!(offered(&all, "1.8"), ["8.0.514"]);
        assert_eq!(offered(&all, "LTS"), ["21.0.13.1", "17.0.21.1", "11.0.33.1", "8.0.514"]);
        assert!(offered(&all, "x").is_empty());
    }

    #[test]
    fn what_a_project_can_choose() {
        mserver_core::i18n::set("en");
        let all = [
            java("21.0.13.1", "Zulu", "/a"),
            java("17.0.8", "Temurin", "/b"),
            java("17.0.8", "Temurin", "/c"),
        ];
        let nowhere = Path::new("/mserver/no such folder");
        let (i, texts, values) = choices(nowhere, Path::new(""), &all);
        assert_eq!(i, 0);
        assert_eq!(
            texts,
            [
                "Same as everywhere",
                "21.0.13.1 Zulu",
                "17.0.8 Temurin (/b)",
                "17.0.8 Temurin (/c)"
            ]
        );
        assert_eq!(values, ["", "/a", "/b", "/c"]);
        assert_eq!(choices(nowhere, Path::new("/c"), &all).0, 3);
        let (i, texts, values) = choices(nowhere, Path::new("/gone"), &all);
        assert_eq!(
            (texts[i].as_str(), values[i].as_str()),
            ("gone (not installed)", "/gone")
        );
    }
}
