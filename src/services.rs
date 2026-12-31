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
            crate::local::show(&api, &found, &settings.local_folds);
            let any = |running| {
                rows.iter()
                    .any(|r| r.running == running && one_click.iter().any(|s| s.name == r.name))
            };
            api.set_any_running(any(true));
            api.set_any_stopped(any(false));
            show(&api, rows);
            count(&api);
            api.set_one_click_busy(busy);
            api.set_has_localhost(localhost);
            api.set_by_windows(by_windows);
            api.set_loaded(true);
        });
    }
}

/// How many servers the page shows, and how many of them run. The sidebar says so too.
fn count(api: &Api) {
    let (own, others) = (api.get_services(), api.get_local_services());
    let all = || own.iter().chain(others.iter());
    api.set_total_count(all().count() as i32);
    api.set_running_count(all().filter(|s| s.running).count() as i32);
}

fn show(api: &Api, rows: Vec<Row>) {
    let old = api.get_services();
    let rows = rows
        .into_iter()
        .enumerate()
        .map(|(i, r)| ServiceRow {
            name: r.name.into(),
            label: r.label.into(),
            subtitle: Default::default(),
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
    use crate::frame::tests::{choose, click, press, rows, tab, window, Said};
    use crate::{Api, MainWindow, ServiceRow};
    use slint::platform::software_renderer::MinimalSoftwareWindow;
    use slint::platform::Key;
    use slint::ComponentHandle;
    use std::rc::Rc;

    fn row(name: &str, running: bool) -> ServiceRow {
        ServiceRow {
            name: name.into(),
            label: name.into(),
            brand: name.into(),
            port: "80".into(),
            running,
            can_start: true,
            ..Default::default()
        }
    }

    /// The services page, and what its buttons asked for. Three cards stand beside each other.
    fn page(own: Vec<ServiceRow>, found: Vec<ServiceRow>) -> (Rc<MinimalSoftwareWindow>, MainWindow, Said) {
        let (win, ui) = window();
        let api = ui.global::<Api>();
        api.set_services(rows(own));
        api.set_local_services(rows(found));
        super::count(&api);
        api.set_loaded(true);
        let said = Said::default();
        let s = said.clone();
        api.on_service(move |name, action| s.say(format!("{action} {name}")));
        let s = said.clone();
        api.on_one_click(move |start| s.say(format!("all {start}")));
        let s = said.clone();
        api.on_service_file(move |name, i| s.say(format!("file {i} of {name}")));
        let s = said.clone();
        api.on_service_mcp(move |name| s.say(format!("mcp of {name}")));
        (win, ui, said)
    }

    const FIRST: (f32, f32) = (330.0, 140.0);
    const SECOND: (f32, f32) = (610.0, 140.0);

    #[test]
    fn a_key_does_nothing_until_the_ring_is_seen() {
        let (win, _ui, all) = page(vec![row("nginx", true), row("mysql", true), row("redis", true)], vec![]);
        click(&win, SECOND.0, SECOND.1);
        press(&win, " ");
        assert!(all.take().is_empty(), "it only shows where the keyboard is");
        press(&win, " ");
        assert_eq!(all.take(), ["stop mysql"]);
        press(&win, Key::RightArrow);
        press(&win, Key::Return);
        assert_eq!(all.take(), ["stop redis"]);
    }

    #[test]
    fn the_arrows_stay_within_the_cards() {
        let names = ["a", "b", "c", "d", "e"];
        let (win, _ui, all) = page(names.iter().map(|n| row(n, false)).collect(), vec![]);
        click(&win, FIRST.0, FIRST.1);
        press(&win, Key::RightArrow);
        let go = |key: Key| {
            press(&win, key);
            press(&win, " ");
            all.take().concat()
        };
        assert_eq!(go(Key::LeftArrow), "start a", "the first key only showed the ring");
        assert_eq!(go(Key::UpArrow), "start a");
        assert_eq!(go(Key::DownArrow), "start d");
        assert_eq!(go(Key::UpArrow), "start a");
        assert_eq!(go(Key::End), "start e");
        assert_eq!(go(Key::RightArrow), "start e");
        assert_eq!(go(Key::DownArrow), "start e");
        assert_eq!(go(Key::Home), "start a");
        assert_eq!(go(Key::RightArrow), "start b");
        assert_eq!(go(Key::RightArrow), "start c");
        // There is none right below the third one, but there is a row.
        assert_eq!(go(Key::DownArrow), "start e");
    }

    #[test]
    fn tab_passes_over_the_buttons_of_other_cards() {
        let own = vec![row("nginx", true), row("mysql", true), row("redis", true)];
        let (win, _ui, all) = page(own, vec![row("found", false), row("other", false)]);
        click(&win, SECOND.0, SECOND.1);
        press(&win, " ");
        press(&win, Key::Tab);
        press(&win, " ");
        assert_eq!(all.take(), ["stop mysql"]);
        press(&win, Key::Tab);
        press(&win, " ");
        assert_eq!(all.take(), ["restart mysql"]);
        // Past "More" to the next group of cards.
        press(&win, Key::Tab);
        press(&win, Key::Tab);
        press(&win, " ");
        assert_eq!(all.take(), ["start found"]);
    }

    #[test]
    fn keys_leave_a_card_alone_whose_button_is_off() {
        let busy = ServiceRow {
            busy: true,
            ..row("busy", true)
        };
        let stuck = ServiceRow {
            can_start: false,
            ..row("stuck", false)
        };
        let (win, ui, all) = page(vec![busy, stuck, row("redis", true)], vec![]);
        click(&win, FIRST.0, FIRST.1);
        press(&win, " ");
        press(&win, " ");
        press(&win, Key::RightArrow);
        press(&win, " ");
        assert!(all.take().is_empty());
        // The Windows service has them.
        ui.global::<Api>().set_by_windows(true);
        press(&win, Key::RightArrow);
        press(&win, " ");
        assert!(all.take().is_empty());
    }

    #[test]
    fn the_ring_goes_when_there_are_more_or_fewer_cards() {
        let (win, ui, all) = page(vec![row("nginx", true), row("mysql", true)], vec![]);
        click(&win, FIRST.0, FIRST.1);
        press(&win, " ");
        let more = vec![row("apache", true), row("nginx", true), row("mysql", true)];
        ui.global::<Api>().set_services(rows(more));
        slint::platform::update_timers_and_animations();
        press(&win, " ");
        assert!(all.take().is_empty(), "another card is there now");
        press(&win, " ");
        assert_eq!(all.take(), ["stop apache"]);
    }

    #[test]
    fn the_page_scrolls_along_with_the_ring() {
        let (win, _ui, all) = page((0..30).map(|i| row(&i.to_string(), false)).collect(), vec![]);
        click(&win, FIRST.0, FIRST.1);
        press(&win, " ");
        press(&win, Key::End);
        slint::platform::update_timers_and_animations();
        // Its button, at the end of the last line.
        click(&win, 935.0, 647.0);
        assert_eq!(all.take(), ["start 29"]);
        // The card on top comes back with the first line.
        press(&win, Key::Home);
        slint::platform::update_timers_and_animations();
        click(&win, 960.0, 58.0);
        assert_eq!(all.take(), ["all true"]);
    }

    #[test]
    fn the_menu_of_a_card_has_its_files() {
        let files = rows(["Open folder".into(), "nginx.conf".into()]);
        let mcp = ServiceRow {
            files,
            mcp_url: "http://localhost/mcp".into(),
            ..row("taskboard", true)
        };
        let (win, _ui, all) = page(vec![mcp], vec![]);
        click(&win, FIRST.0, FIRST.1);
        press(&win, " ");
        for (entry, what) in [
            (1, "mcp of taskboard"),
            (2, "file 0 of taskboard"),
            (3, "file 1 of taskboard"),
        ] {
            // Stop, Restart and then this one, where the keyboard stays.
            tab(&win, if entry == 1 { 3 } else { 0 });
            choose(&win, entry);
            assert_eq!(all.take(), [what]);
        }
    }

    #[test]
    fn servers_from_elsewhere_count_too() {
        let own = vec![row("nginx", true), row("mysql", false)];
        let (_win, ui, _) = page(own, vec![row("found", true), row("other", false)]);
        let api = ui.global::<Api>();
        assert_eq!((api.get_running_count(), api.get_total_count()), (2, 4));
    }

    /// The last button is the one for all of them, and the one before it only stands there while
    /// some run and others do not.
    #[test]
    fn the_card_on_top_starts_and_stops_all() {
        let (win, ui, all) = page(vec![row("nginx", true), row("mysql", true)], vec![]);
        let api = ui.global::<Api>();
        let press_both = |running: bool, stopped: bool| {
            api.set_services(rows(vec![row("nginx", running), row("mysql", !stopped)]));
            super::count(&api);
            api.set_any_running(running);
            api.set_any_stopped(stopped);
            slint::platform::update_timers_and_animations();
            click(&win, 960.0, 58.0);
            click(&win, 845.0, 58.0);
            all.take()
        };
        assert_eq!(press_both(true, false), ["all false"]);
        assert_eq!(press_both(true, true), ["all false", "all true"]);
        assert_eq!(press_both(false, true), ["all true"]);
        // The Windows service has them all.
        api.set_by_windows(true);
        assert!(press_both(true, true).is_empty());
    }

    #[test]
    fn without_a_service_there_is_nothing_to_start() {
        let (win, ui, all) = page(vec![], vec![]);
        click(&win, 960.0, 58.0);
        assert!(all.take().is_empty());
        // "Choose software" in the middle of the page.
        click(&win, 601.0, 423.0);
        assert_eq!(ui.global::<Api>().get_page(), 2);
    }
}
