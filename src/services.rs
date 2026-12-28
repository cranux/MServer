//! The services page and everything that starts or stops servers.

use crate::app::{self, fail, lock, on_ui, work, Ctx};
use crate::{winservice, Api, MainWindow, ServiceRow};
use anyhow::{Context, Result};
use mserver_core::{local, msg, nginx, service, sys, taskboard, Service};
use slint::{ComponentHandle, Model};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::time::Duration;

#[derive(Clone, PartialEq)]
struct Row {
    name: String,
    label: String,
    subtitle: String,
    brand: String,
    port: String,
    running: bool,
    busy: bool,
    has_page: bool,
    mcp_url: String,
    files: Vec<String>,
}

pub fn brand_of(name: &str) -> &'static str {
    let low = name.to_ascii_lowercase();
    if low.starts_with("nginx") {
        "nginx"
    } else if low.starts_with("php") {
        "php"
    } else if low.starts_with("mysql") || low.starts_with("mariadb") {
        "mysql"
    } else if low.starts_with("redis") {
        "redis"
    } else if low.starts_with("mongodb") {
        "mongodb"
    } else if low.starts_with("memcached") {
        "memcached"
    } else if low.starts_with("postgres") {
        "postgres"
    } else if low == "taskboard" {
        "taskboard"
    } else {
        "other"
    }
}

fn subtitle_of(s: &Service) -> String {
    if s.custom {
        return msg!("自定义服务", "Custom service", "Service personnalisé");
    }
    match brand_of(&s.name) {
        "nginx" => {
            if cfg!(windows) {
                "HTTP / HTTPS".into()
            } else {
                "Homebrew · HTTP / HTTPS".into()
            }
        }
        "php" => msg!(
            "FastCGI · 网站运行环境",
            "FastCGI · PHP runtime",
            "FastCGI · Moteur PHP"
        ),
        "mysql" => msg!("关系型数据库 · InnoDB", "Database · InnoDB", "Base de données · InnoDB"),
        "redis" | "memcached" => msg!("内存缓存", "In-memory cache", "Cache en mémoire"),
        "mongodb" => msg!("文档数据库", "Document database", "Base de données de documents"),
        "taskboard" => msg!(
            "AI 任务看板 · 浏览器打开",
            "Tasks for AI · in the browser",
            "Tâches pour l'IA · navigateur"
        ),
        _ => String::new(),
    }
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_one_click(move |start| one_click(&c, start));
    let c = ctx.clone();
    api.on_service(move |name, action| act(&c, &name, &action));
    let c = ctx.clone();
    api.on_service_file(move |name, i| {
        let name = name.to_string();
        work(&c, move |ctx| {
            if name.starts_with(local::PREFIX) {
                return crate::local::open_file(ctx, &name, i);
            }
            let s = service::find(&ctx.paths, &name).context(name)?;
            match s.files.get((i as usize).wrapping_sub(1)) {
                None => sys::open(&s.dir),
                Some((_, file)) => app::open_text(ctx, file),
            }
        });
    });
    let c = ctx.clone();
    api.on_open_data_dir(move || {
        work(&c, |ctx| {
            ctx.paths.prepare()?;
            sys::open(ctx.paths.root())
        })
    });
    let c = ctx.clone();
    api.on_open_localhost(move || {
        work(&c, |ctx| match nginx::default_port(&ctx.paths) {
            80 => sys::open("http://localhost/"),
            port => sys::open(format!("http://localhost:{port}/")),
        })
    });
    let c = ctx.clone();
    // TaskBoard is the only one with a page of its own.
    api.on_service_page(move |_| work(&c, |ctx| sys::open(taskboard::page(&ctx.paths)?)));
    let c = ctx.clone();
    api.on_service_mcp(move |_| {
        work(&c, |ctx| {
            let text = taskboard::mcp_config(&ctx.paths)?;
            sys::set_clipboard(&text)?;
            app::toast(
                ctx,
                msg!(
                    "已复制。粘贴到 AI 助手的 MCP 设置里，或者直接发给 AI 助手，让它自己添加",
                    "Copied. Paste it into the agent's MCP settings, or send it to the agent to add itself",
                    "Copié. Collez-le dans les réglages MCP de l'agent, ou envoyez-le à l'agent pour qu'il l'ajoute lui-même"
                ),
            );
            Ok(())
        });
    });
    let c = ctx.clone();
    api.on_winservice_stop(move || {
        work(&c, |ctx| {
            let r = sys::run_elevated(&["--stop-service"]);
            ctx.wake();
            r
        })
    });
}

/// Shows the services as busy while `f` runs, then reports its error.
pub fn with_busy(ctx: &Ctx, names: Vec<String>, f: impl FnOnce(&Ctx) -> Result<()> + Send + 'static) {
    lock(&ctx.busy).extend(names.iter().cloned());
    ctx.wake();
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let r = f(&ctx);
        lock(&ctx.busy).retain(|n| !names.contains(n));
        ctx.wake();
        if let Err(e) = r {
            fail(&ctx, &e);
        }
    });
}

fn act(ctx: &Ctx, name: &str, action: &str) {
    if lock(&ctx.busy).contains(name) {
        return;
    }
    if name.starts_with(local::PREFIX) {
        return crate::local::act(ctx, name, action);
    }
    let (name, action) = (name.to_string(), action.to_string());
    with_busy(ctx, vec![name.clone()], move |ctx| {
        let s = service::find(&ctx.paths, &name).context(name)?;
        if action != "start" {
            service::stop(&s)?;
        }
        if action != "stop" {
            if let Err(e) = service::start(&ctx.paths, &s) {
                app::report_start_errors(ctx, vec![(s, e)]);
            }
        }
        Ok(())
    });
}

/// Runs something on all of these at once; returns when it is done.
pub fn each(ctx: &Ctx, list: &[Service], f: impl Fn(&Service) -> Result<()> + Sync) {
    lock(&ctx.busy).extend(list.iter().map(|s| s.name.clone()));
    ctx.wake();
    let errors = service::each(list, f);
    lock(&ctx.busy).retain(|n| !list.iter().any(|s| s.name == *n));
    ctx.wake();
    app::report_start_errors(ctx, errors);
}

pub fn one_click(ctx: &Ctx, start: bool) {
    if ctx.one_click_busy.swap(true, Ordering::Relaxed) {
        return;
    }
    ctx.wake();
    work(ctx, move |ctx| {
        let list = service::one_click(&ctx.paths, &ctx.settings());
        if list.is_empty() {
            app::alert(
                ctx,
                app::Alert {
                    title: msg!("没有可启动的服务", "Nothing to start", "Rien à démarrer"),
                    text: msg!(
                        "请在设置里选择一键启动的服务。",
                        "Choose the services for this button in the settings.",
                        "Choisissez les services de ce bouton dans les réglages."
                    ),
                    ..Default::default()
                },
            );
        }
        each(ctx, &list, |s| {
            if start {
                service::start(&ctx.paths, s)
            } else {
                service::stop(s)
            }
        });
        ctx.one_click_busy.store(false, Ordering::Relaxed);
        ctx.wake();
        Ok(())
    });
}

/// Keeps the services page current. Sleeps while nobody can see it.
pub fn refresher(ctx: Ctx, wake: Receiver<()>) {
    let mut shown = None;
    let mut seen = None;
    let (mut running, mut by_windows, mut states) = (vec![], false, vec![]);
    loop {
        // Keep the sidebar health pill current on every page while the window is visible.
        let watching = app::is_visible(&ctx);
        if shown.is_some() {
            if watching {
                let _ = wake.recv_timeout(Duration::from_secs(4));
            } else if wake.recv().is_err() {
                return;
            }
            while wake.try_recv().is_ok() {}
        }
        let list = service::all(&ctx.paths);
        let found = lock(&ctx.local).clone();
        // Looking up every process costs most; needless while none started or ended.
        let now = (
            sys::process_ids(),
            sys::listeners(),
            list.iter().map(|s| (s.exe.clone(), s.port)).collect::<Vec<_>>(),
            found.clone(),
        );
        if seen.as_ref() != Some(&now) {
            // Another account runs these; only their ports can be seen from here.
            by_windows = winservice::state() == winservice::State::Running;
            running = if by_windows {
                list.iter()
                    .map(|s| now.1.iter().any(|l| Some(l.port) == s.port))
                    .collect()
            } else {
                service::pids(&list).iter().map(Option::is_some).collect()
            };
            states = local::states(&found);
            seen = Some(now);
        }
        let busy = lock(&ctx.busy).clone();
        let rows: Vec<Row> = list
            .iter()
            .zip(&running)
            .map(|(s, on)| Row {
                name: s.name.clone(),
                label: s.label.clone(),
                subtitle: subtitle_of(s),
                brand: brand_of(&s.name).into(),
                port: s.port.map(|p| p.to_string()).unwrap_or_default(),
                running: *on,
                busy: busy.contains(&s.name),
                has_page: taskboard::is(s),
                mcp_url: taskboard::is(s)
                    .then(|| taskboard::mcp_url(&ctx.paths))
                    .unwrap_or_default(),
                files: std::iter::once(msg!("打开目录", "Open folder", "Ouvrir le dossier"))
                    .chain(s.files.iter().map(|f| f.0.clone()))
                    .collect(),
            })
            .collect();
        let localhost = nginx::localhost(&ctx.paths).is_some();
        let found = crate::local::rows(&ctx, &found, &states, &busy);
        let one_click_busy = ctx.one_click_busy.load(Ordering::Relaxed);
        let now = (rows, one_click_busy, localhost, by_windows, found);
        if shown.as_ref() == Some(&now) {
            continue;
        }
        shown = Some(now.clone());
        on_ui(&ctx, move |ctx, _, api| {
            let settings = ctx.settings();
            let one_click = service::one_click(&ctx.paths, &settings);
            let (rows, busy, localhost, by_windows, found) = now;
            let before = listed(&api);
            crate::local::show(&api, &found, &settings.local_folds);
            let running_count = rows.iter().filter(|r| r.running).count() as i32;
            let total_count = rows.len() as i32;
            api.set_running_count(running_count);
            api.set_total_count(total_count);
            let any = |running| {
                rows.iter()
                    .any(|r| r.running == running && one_click.iter().any(|s| s.name == r.name))
            };
            api.set_any_running(any(true));
            api.set_any_stopped(any(false));
            show(&api, rows);
            api.set_service_at(app::follow(&before, api.get_service_at(), &listed(&api)));
            api.set_one_click_busy(busy);
            api.set_has_localhost(localhost);
            api.set_by_windows(by_windows);
            api.set_loaded(true);
        });
    }
}

/// Everything in the list of the services page. None of them counts more than others.
fn listed(api: &Api) -> app::Listed {
    let (own, others) = (api.get_services(), api.get_local_services());
    own.iter().chain(others.iter()).map(|s| (s.name, false)).collect()
}

fn show(api: &Api, rows: Vec<Row>) {
    let old = api.get_services();
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(i, r)| ServiceRow {
            name: r.name.into(),
            label: r.label.into(),
            subtitle: r.subtitle.into(),
            brand: r.brand.into(),
            port: r.port.into(),
            running: r.running,
            busy: r.busy,
            can_start: true,
            has_page: r.has_page,
            mcp_url: r.mcp_url.into(),
            files: app::keep_strings(old.row_data(i).map(|o| o.files), r.files),
        })
        .collect();
    app::sync(old, rows, |m| api.set_services(m));
}

/// Restarts the chosen services at a fixed interval.
pub fn timer(ctx: Ctx, changed: Receiver<()>) {
    use std::sync::mpsc::RecvTimeoutError::*;
    loop {
        let s = ctx.settings();
        if !s.timer_enabled || s.timer_services.is_empty() {
            if changed.recv().is_err() {
                return;
            }
            continue;
        }
        match changed.recv_timeout(Duration::from_secs(s.timer_seconds.max(60))) {
            Ok(()) => {}
            Err(Disconnected) => return,
            Err(Timeout) => {
                let list: Vec<Service> = service::all(&ctx.paths)
                    .into_iter()
                    .filter(|x| s.timer_services.contains(&x.name) && service::pid(x).is_some())
                    .collect();
                each(&ctx, &list, |x| service::restart(&ctx.paths, x));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::frame::tests::{click, press, window};
    use crate::{Api, ServiceRow};
    use slint::platform::Key;
    use slint::{ComponentHandle, ModelRc, VecModel};
    use std::cell::RefCell;
    use std::rc::Rc;

    /// The keys belong to the list after a click too, but nobody has seen that yet.
    #[test]
    fn a_key_after_a_click_does_not_stop_a_service() {
        let (win, ui) = window();
        let api = ui.global::<Api>();
        let row = |name: &str| ServiceRow {
            name: name.into(),
            label: name.into(),
            brand: name.into(),
            running: true,
            ..Default::default()
        };
        api.set_services(ModelRc::new(VecModel::from(vec![
            row("nginx"),
            row("mysql"),
            row("redis"),
        ])));
        api.set_loaded(true);
        api.set_service_at(0);
        let done = Rc::new(RefCell::new(vec![]));
        let list = done.clone();
        api.on_service(move |name, action| list.borrow_mut().push(format!("{action} {name}")));

        click(&win, 300.0, 132.0);
        assert_eq!(api.get_service_at(), 1);
        press(&win, " ");
        assert_eq!(*done.borrow(), Vec::<String>::new());
        // It only showed where the keyboard is.
        press(&win, " ");
        assert_eq!(*done.borrow(), ["stop mysql"]);
        press(&win, Key::DownArrow);
        press(&win, Key::Return);
        assert_eq!(*done.borrow(), ["stop mysql", "stop redis"]);
    }
}
