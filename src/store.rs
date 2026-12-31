//! The software page and the PHP extension manager.

use crate::app::{self, fail, lock, on_ui, toast, work, Ctx};
use crate::{Api, AppRow, Dialog, ExtRow, MainWindow};
use anyhow::{Context, Result};
use mserver_core::install::{self, Step};
use mserver_core::{catalog, custom, local, msg, nginx, php, service, sys, App, Kind};
use slint::ComponentHandle;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// An installation or removal under way.
#[derive(Clone, Default)]
pub struct Job {
    pub status: String,
    pub progress: f32,
    pub can_cancel: bool,
    pub cancel: Arc<AtomicBool>,
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_app_install(move |name| {
        if let Some(app) = catalog::find(&name) {
            start_install(&c, app);
        }
    });
    let c = ctx.clone();
    api.on_app_upgrade(move |name| {
        if let Some(app) = catalog::find(&name) {
            start_upgrade(&c, app);
        }
    });
    let c = ctx.clone();
    api.on_app_cancel(move |name| {
        if let Some(j) = lock(&c.jobs).get(name.as_str()) {
            j.cancel.store(true, Ordering::Relaxed);
        }
    });
    let c = ctx.clone();
    api.on_app_uninstall(move |name| {
        if let Some(app) = catalog::find(&name) {
            ask_uninstall(&c, app);
        }
    });
    let c = ctx.clone();
    api.on_app_folder(move |name| {
        work(&c, move |ctx| {
            sys::open(catalog::find(&name).context("app")?.install_dir(&ctx.paths))
        })
    });
    let c = ctx.clone();
    api.on_app_run(move |name| {
        work(&c, move |ctx| {
            let exe = catalog::find(&name).and_then(|a| a.open_path(&ctx.paths));
            sys::open(exe.context("app")?)
        })
    });
    let c = ctx.clone();
    api.on_install_file(move || {
        let ctx = c.clone();
        let kinds: &[&str] = if cfg!(windows) {
            &["zip", "phar"]
        } else {
            &["gz", "tgz", "tar", "zip", "phar"]
        };
        crate::pick_file(&c, kinds, move |_, path| install_file(&ctx, PathBuf::from(path)))
    });
    connect_extensions(ctx, &api);
}

pub fn reload(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let jobs = lock(&ctx.jobs).clone();
    let local_list = lock(&ctx.local).clone();
    let all = catalog::all();
    let rows = |kind: Kind| -> Vec<AppRow> {
        let of_kind = all.iter().filter(|a| a.kind == kind).cloned();
        let row = |a: App| {
            let installed = a.installed(&ctx.paths);
            let job = jobs.get(&a.name);
            let brew = installed
                .then(|| local_list.iter().find(|f| f.matches_app(&ctx.paths, &a)))
                .flatten();
            let version = if !a.version.is_empty() {
                a.version.clone()
            } else {
                brew.map(|f| f.version.clone()).unwrap_or_default()
            };
            let latest = brew.map(|f| f.latest.clone()).unwrap_or_default();
            AppRow {
                has_program: a.open_path(&ctx.paths).is_some(),
                brand: brand_of(&a).into(),
                name: a.name.into(),
                version: version.into(),
                latest: latest.into(),
                installed,
                busy: job.is_some(),
                can_cancel: job.is_some_and(|j| j.can_cancel),
                status: job.map(|j| j.status.as_str()).unwrap_or_default().into(),
                progress: job.map_or(0.0, |j| j.progress),
            }
        };
        of_kind.map(row).collect()
    };
    app::sync(api.get_apps_servers(), rows(Kind::Server), |m| api.set_apps_servers(m));
    app::sync(api.get_apps_tools(), rows(Kind::Tool), |m| api.set_apps_tools(m));
    // The newest PHP is the one most people want.
    let mut php = rows(Kind::Php);
    php.reverse();
    app::sync(api.get_apps_php(), php, |m| api.set_apps_php(m));
}

fn brand_of(a: &App) -> &'static str {
    match a.name.as_str() {
        catalog::UV => "python",
        catalog::MICROMAMBA => "conda",
        _ if a.kind == Kind::Tool => "tool",
        name => crate::services::brand_of(name),
    }
}

fn set_job(ctx: &Ctx, name: &str, f: impl FnOnce(&mut Job)) {
    f(lock(&ctx.jobs).entry(name.into()).or_default());
    let uv = name == catalog::UV;
    let conda = name == catalog::MICROMAMBA;
    on_ui(ctx, move |ctx, _, _| {
        reload(ctx);
        // Other pages show these too.
        if uv {
            crate::python::show(ctx);
        }
        if conda {
            crate::conda::show(ctx);
        }
    });
}

fn end_job(ctx: &Ctx, name: &str) {
    lock(&ctx.jobs).remove(name);
    ctx.wake();
    on_ui(ctx, |ctx, _, _| {
        reload(ctx);
        crate::prefs::show(ctx);
        crate::python::show(ctx);
    });
}

pub fn describe(step: Step) -> (String, f32, bool) {
    let mb = |b: u64| b as f64 / 1048576.0;
    match step {
        Step::Downloading(t) => {
            let speed = mb(t.per_second);
            let text = if t.total > 0 {
                format!("{:.1} / {:.1} MB · {speed:.1} MB/s", mb(t.done), mb(t.total))
            } else {
                format!("{:.1} MB · {speed:.1} MB/s", mb(t.done))
            };
            let part = if t.total > 0 {
                t.done as f32 / t.total as f32
            } else {
                -1.0
            };
            (text, part, true)
        }
        Step::Extracting => (msg!("正在解压…", "Unpacking…", "Décompression…"), -1.0, false),
        Step::Configuring => (msg!("正在配置…", "Setting up…", "Configuration…"), -1.0, false),
        Step::Output(line) => (line, -1.0, true),
    }
}

pub fn start_install(ctx: &Ctx, app: App) {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = lock(&ctx.jobs);
        if jobs.contains_key(&app.name) {
            return;
        }
        let job = Job {
            status: msg!("正在连接…", "Connecting…", "Connexion…"),
            progress: -1.0,
            can_cancel: true,
            cancel: cancel.clone(),
        };
        jobs.insert(app.name.clone(), job);
    }
    reload(ctx);
    crate::python::show(ctx);
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = install::install(&ctx.paths, &app, &cancel, &|step| {
            let (status, progress, can_cancel) = describe(step);
            set_job(&ctx, &app.name, |j| {
                j.status = status;
                j.progress = progress;
                j.can_cancel = can_cancel;
            });
        });
        end_job(&ctx, &app.name);
        if r.is_ok() {
            installed(&ctx, &app);
        }
        let quiet = crate::agent::done(&app.name, &r);
        match r {
            Ok(()) => {}
            Err(_) if quiet || cancel.load(Ordering::Relaxed) => {}
            Err(e) => fail(&ctx, &e.context(app.name)),
        }
    });
}

fn start_upgrade(ctx: &Ctx, app: App) {
    let found = {
        let list = lock(&ctx.local);
        list.iter().find(|f| f.matches_app(&ctx.paths, &app)).cloned()
    };
    let Some(found) = found else { return };
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = lock(&ctx.jobs);
        if jobs.contains_key(&app.name) {
            return;
        }
        jobs.insert(
            app.name.clone(),
            Job {
                status: msg!("处理中…", "Working…", "En cours…"),
                progress: -1.0,
                can_cancel: true,
                cancel: cancel.clone(),
            },
        );
    }
    let busy_names = [app.name.clone(), found.id.clone()];
    lock(&ctx.busy).extend(busy_names.iter().cloned());
    reload(ctx);
    ctx.wake();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = local::upgrade(&ctx.paths, &found, &cancel, &|line| {
            set_job(&ctx, &app.name, |j| {
                j.status = line.to_string();
                j.progress = -1.0;
                j.can_cancel = true;
            });
        });
        lock(&ctx.busy).retain(|n| !busy_names.contains(n));
        end_job(&ctx, &app.name);
        crate::local::scan(&ctx);
        match r {
            Ok(()) => toast(&ctx, msg!("{} 已升级", "{} is upgraded", "{} est à jour", app.name)),
            Err(_) if cancel.load(Ordering::Relaxed) => {}
            Err(e) => fail(&ctx, &e.context(app.name)),
        }
    });
}

fn install_file(ctx: &Ctx, file: PathBuf) {
    let ctx = ctx.clone();
    on_ui(&ctx, |_, _, api| api.set_working(true));
    toast(&ctx, msg!("正在安装…", "Installing…", "Installation…"));
    std::thread::spawn(move || {
        let r = install::install_file(&ctx.paths, &file, &|_| ());
        on_ui(&ctx, |ctx, _, api| {
            api.set_working(false);
            reload(ctx);
            crate::prefs::show(ctx);
        });
        ctx.wake();
        match r {
            Ok(app) => installed(&ctx, &app),
            Err(e) => fail(&ctx, &e),
        }
    });
}

fn installed(ctx: &Ctx, app: &App) {
    toast(ctx, msg!("{} 已安装", "{} is installed", "{} est installé", app.name));
    if matches!(app.source, catalog::Source::Brew(_)) {
        crate::local::scan(ctx);
    }
    if app.name == catalog::UV {
        crate::python::look(ctx);
    }
    if app.name == catalog::MICROMAMBA {
        crate::conda::look(ctx);
    }
    if app.kind != Kind::Server {
        return;
    }
    // "Start all" should include a new server, unless another version of it is already there.
    let family = |n: &str| n.split('-').next().unwrap_or(n).to_string();
    let present: Vec<String> = service::all(&ctx.paths).into_iter().map(|s| s.name).collect();
    app::change_settings(ctx, |s| {
        let covered = s
            .one_click
            .iter()
            .any(|n| family(n) == family(&app.name) && present.contains(n));
        if !covered {
            s.one_click.push(app.name.clone());
        }
    });
    on_ui(ctx, |ctx, _, _| crate::prefs::show(ctx));
}

/// What uninstalling it means, to be agreed to first.
pub fn uninstall_text(ctx: &Ctx, app: &App) -> String {
    let mut text = if app.kind == Kind::Tool {
        msg!("卸载 {}？", "Uninstall {}?", "Désinstaller {} ?", app.name)
    } else {
        msg!(
            "卸载 {}？它会先停止运行，配置和数据库会保留。",
            "Uninstall {}? It is stopped first. Its configuration and databases stay.",
            "Désinstaller {} ? Il sera d'abord arrêté. Sa configuration et ses bases sont conservées.",
            app.name
        )
    };
    if app.name == catalog::UV {
        text += "\n\n";
        text += &msg!(
            "用它安装的 Python 会保留，但没有 uv 就不能再安装、卸载或选择版本。",
            "The Pythons it installed stay, but without uv no version can be installed, uninstalled or chosen.",
            "Les Python qu'il a installés restent, mais sans uv aucune version ne peut être installée, désinstallée ou choisie."
        );
    }
    if app.name == catalog::MICROMAMBA {
        text += "\n\n";
        text += &msg!(
            "用它安装的 Java 和环境会保留，但没有 conda 就不能再新增或删除。",
            "The Javas and environments it made stay, but without conda none can be added or deleted.",
            "Les Java et les environnements qu'il a créés restent, mais sans conda on ne peut plus en ajouter ni en supprimer."
        );
    }
    if install::keeps_program(&ctx.paths, app) {
        text += "\n\n";
        text += &msg!(
            "它不是由 MServer 安装的，Homebrew 里的程序会保留。",
            "MServer did not install it, so the program itself stays in Homebrew.",
            "MServer ne l'a pas installé : le programme lui-même reste dans Homebrew."
        );
    }
    let used = nginx::sites(&ctx.paths)
        .iter()
        .filter(|s| app.is_php() && s.php == app.series)
        .count();
    if used > 0 {
        text += "\n\n";
        text += &msg!(
            "有 {} 个网站正在使用这个版本。",
            "{} websites use this version.",
            "{} sites utilisent cette version.",
            used
        );
    }
    text
}

fn ask_uninstall(ctx: &Ctx, app: App) {
    let text = uninstall_text(ctx, &app);
    let ok = msg!("卸载", "Uninstall", "Désinstaller");
    app::confirm(ctx, ok.clone(), text, ok, move |ctx| uninstall(ctx, app));
}

pub fn uninstall(ctx: &Ctx, app: App) {
    if lock(&ctx.jobs).contains_key(&app.name) {
        return;
    }
    set_job(ctx, &app.name, |j| {
        j.status = msg!("正在卸载…", "Removing…", "Suppression…");
        j.progress = -1.0;
    });
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = install::uninstall(&ctx.paths, &app, &|line| {
            set_job(&ctx, &app.name, |j| j.status = line.into());
        });
        end_job(&ctx, &app.name);
        if app.name == catalog::UV {
            crate::python::look(&ctx);
        }
        if app.name == catalog::MICROMAMBA {
            crate::conda::look(&ctx);
        }
        let quiet = crate::agent::done(&app.name, &r);
        if let (Err(e), false) = (r, quiet) {
            fail(&ctx, &e);
        }
    });
}

// ---- PHP extensions ------------------------------------------------------------------------

fn connect_extensions(ctx: &Ctx, api: &Api) {
    let c = ctx.clone();
    api.on_ext_open(move |name| {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        api.set_ext_php(name);
        api.set_ext_log("".into());
        api.set_working(false);
        show_extensions(&c, &api);
        api.set_dialog(Dialog::Extensions);
    });
    let c = ctx.clone();
    api.on_ext_close(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        if api.get_working() {
            c.cancel.store(true, Ordering::Relaxed);
        } else {
            api.set_dialog(Dialog::None);
        }
    });
    let c = ctx.clone();
    api.on_ext_folder(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let name = ui.global::<Api>().get_ext_php().to_string();
        work(&c, move |ctx| {
            sys::open(php::ext_dir(&ctx.paths, &custom::php_version(&name).context("PHP")?)?)
        });
    });
    let c = ctx.clone();
    api.on_ext_install(move |ext| {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        let php = api.get_ext_php().to_string();
        api.set_working(true);
        api.set_ext_log("".into());
        c.cancel.store(false, Ordering::Relaxed);
        let (ctx, ext) = (c.clone(), ext.to_string());
        std::thread::spawn(move || {
            let r = install_extension(&ctx, &php, &ext, &ctx.cancel, &|l| log(&ctx, l));
            let cancelled = ctx.cancel.load(Ordering::Relaxed);
            on_ui(&ctx, |ctx, _, api| {
                api.set_working(false);
                show_extensions(ctx, &api);
            });
            match r {
                Ok(()) => log(&ctx, &msg!("完成", "Done", "Terminé")),
                Err(_) if cancelled => log(&ctx, &msg!("已取消", "Cancelled", "Annulé")),
                Err(e) => log(&ctx, &format!("{e:#}")),
            }
        });
    });
}

fn log(ctx: &Ctx, line: &str) {
    let line = line.to_string();
    on_ui(ctx, move |_, _, api| {
        let mut text = api.get_ext_log().to_string();
        if !text.is_empty() {
            text.push('\n');
        }
        api.set_ext_log((text + &line).into());
    });
}

fn install_extension(ctx: &Ctx, php: &str, name: &str, cancel: &AtomicBool, log: &dyn Fn(&str)) -> Result<()> {
    let series = custom::php_version(php).context("PHP")?;
    let ext = php::extensions().iter().find(|e| e.name == name).context("extension")?;
    php::install_ext(&ctx.paths, &series, ext, cancel, log)?;
    if ctx.settings().auto_restart {
        if let Some(s) = service::find(&ctx.paths, php).filter(|s| service::pid(s).is_some()) {
            log(&msg!("正在重启 {}…", "Restarting {}…", "Redémarrage de {}…", s.label));
            service::restart(&ctx.paths, &s)?;
            ctx.wake();
        }
    }
    Ok(())
}

/// Adds an extension as a job of its own, for an agent; the dialog has its own way.
pub fn start_extension(ctx: &Ctx, job: String, php: String, ext: String) {
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut jobs = lock(&ctx.jobs);
        if jobs.contains_key(&job) {
            return;
        }
        let j = Job {
            status: msg!("正在连接…", "Connecting…", "Connexion…"),
            progress: -1.0,
            can_cancel: true,
            cancel: cancel.clone(),
        };
        jobs.insert(job.clone(), j);
    }
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = install_extension(&ctx, &php, &ext, &cancel, &|line| {
            if let Some(j) = lock(&ctx.jobs).get_mut(&job) {
                j.status = line.to_string();
            }
        });
        lock(&ctx.jobs).remove(&job);
        on_ui(&ctx, |ctx, _, api| show_extensions(ctx, &api));
        if !crate::agent::done(&job, &r) {
            if let Err(e) = r {
                fail(&ctx, &e);
            }
        }
    });
}

fn show_extensions(ctx: &Ctx, api: &Api) {
    let series = custom::php_version(&api.get_ext_php()).unwrap_or_default();
    let rows: Vec<ExtRow> = php::extensions()
        .iter()
        .map(|e| ExtRow {
            name: e.name.into(),
            installed: php::ext_installed(&ctx.paths, &series, e),
        })
        .collect();
    app::sync(api.get_exts(), rows, |m| api.set_exts(m));
}

#[cfg(test)]
mod tests {
    use crate::frame::tests::{choose, press, ring, rows, tab, window, Said};
    use crate::{Api, AppRow};
    use slint::platform::Key;
    use slint::ComponentHandle;

    fn app(name: &str, installed: bool, latest: &str) -> AppRow {
        AppRow {
            name: name.into(),
            installed,
            latest: latest.into(),
            ..Default::default()
        }
    }

    #[test]
    fn a_card_installs_upgrades_or_opens_its_program() {
        let (win, ui) = window();
        let api = ui.global::<Api>();
        let busy = AppRow {
            busy: true,
            can_cancel: true,
            ..app("busy", false, "")
        };
        api.set_apps_servers(rows([
            app("new", false, ""),
            app("old", true, "2.0"),
            app("there", true, ""),
            busy,
        ]));
        api.set_apps_php(rows([app("PHP-8.3", true, "")]));
        api.set_apps_tools(rows([AppRow {
            has_program: true,
            ..app("editor", true, "")
        }]));
        api.set_page(2);
        let said = Said::default();
        macro_rules! hear {
            ($($on:ident $what:literal),*) => {$(
                let s = said.clone();
                api.$on(move |name| s.say(format!("{} {name}", $what)));
            )*};
        }
        hear!(on_app_install "install", on_app_upgrade "upgrade", on_app_run "run", on_app_cancel "cancel");
        hear!(on_app_folder "folder of", on_app_uninstall "uninstall", on_ext_open "extensions of");

        ring(&win);
        let mut told = vec![];
        for _ in 0..4 {
            press(&win, " ");
            told.push(said.take().concat());
            press(&win, Key::RightArrow);
        }
        assert_eq!(told, ["install new", "upgrade old", "", ""]);
        // On the one at work, whose only button is this one.
        tab(&win, 1);
        assert_eq!(said.take(), ["cancel busy"]);

        // The next group of cards.
        press(&win, Key::Tab);
        for (entry, what) in ["extensions of", "folder of", "uninstall"].iter().enumerate() {
            tab(&win, if entry == 0 { 1 } else { 0 });
            choose(&win, entry + 1);
            assert_eq!(said.take(), [format!("{what} PHP-8.3")]);
        }
        press(&win, Key::Tab);
        press(&win, " ");
        assert_eq!(said.take(), ["run editor"]);
    }
}
