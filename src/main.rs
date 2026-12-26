#![windows_subsystem = "windows"]

mod app;
mod customs;
mod prefs;
mod services;
mod single;
mod sites;
mod store;
mod tools;
mod winservice;

slint::include_modules!();

use anyhow::{Context, Result};
use app::{App, Ctx};
use mserver_core::{hosts, i18n, msg, service, sys, Paths, Settings};
use slint::{CloseRequestResponse, ComponentHandle};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

const HELP: &str = "MServer [--data <folder>] [--service=start|--service=stop]";

fn main() {
    sys::init();
    i18n::set(sys::ui_language());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        let text = format!("{e:#}");
        if args
            .iter()
            .any(|a| a.starts_with("--") && !["--data", "--restarted"].contains(&a.as_str()))
        {
            sys::attach_console();
            eprintln!("{text}");
        } else {
            rfd::MessageDialog::new()
                .set_title("MServer")
                .set_level(rfd::MessageLevel::Error)
                .set_description(text)
                .show();
        }
        std::process::exit(1);
    }
}

fn run(args: &[String]) -> Result<()> {
    let mut paths = None;
    let mut command = None;
    let mut operand = None;
    let mut restarted = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data" => {
                let dir = PathBuf::from(it.next().context(HELP)?);
                paths = Some(Paths::new(std::path::absolute(dir)?));
            }
            "--restarted" => restarted = true,
            "--write-hosts" => {
                command = Some("--write-hosts");
                operand = Some(it.next().context(HELP)?);
            }
            c @ ("--stop-iis" | "--install-service" | "--remove-service" | "--stop-service" | "--run-service"
            | "--service=start" | "--service=stop") => command = Some(c),
            // Finder passes arguments of its own.
            a if cfg!(target_os = "macos") && a.starts_with("-psn") => {}
            _ => anyhow::bail!(HELP),
        }
    }
    let paths = match paths {
        Some(p) => p,
        None => Paths::detect()?,
    };
    match command {
        None => window(paths, restarted),
        Some("--write-hosts") => hosts::install_from(Path::new(operand.context(HELP)?)),
        Some(c @ ("--service=start" | "--service=stop")) => {
            let settings = Settings::load(&paths)?;
            i18n::set(prefs::language(&settings));
            let list = service::one_click(&paths, &settings);
            let errors = service::each(&list, |s| match c {
                "--service=start" => service::start(&paths, s),
                _ => service::stop(s),
            });
            if !errors.is_empty() {
                let lines: Vec<String> = errors.iter().map(|(s, e)| format!("{}: {e:#}", s.label)).collect();
                anyhow::bail!(lines.join("\n"));
            }
            Ok(())
        }
        #[cfg(windows)]
        Some("--stop-iis") => {
            let out = sys::command("net.exe").args(["stop", "http", "/y"]).output()?;
            anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            Ok(())
        }
        #[cfg(windows)]
        Some("--install-service") => winservice::install(&paths),
        #[cfg(windows)]
        Some("--remove-service") => winservice::remove(&paths),
        #[cfg(windows)]
        Some("--stop-service") => winservice::stop(),
        #[cfg(windows)]
        Some("--run-service") => winservice::run(paths),
        Some(_) => anyhow::bail!(HELP),
    }
}

thread_local! {
    static TRAY: RefCell<Option<Tray>> = const { RefCell::new(None) };
}

pub fn translate_tray() {
    TRAY.with_borrow(|t| {
        if let Some(t) = t {
            t.set_open_text(msg!("打开 MServer", "Open MServer", "Ouvrir MServer").into());
            t.set_exit_text(msg!("退出", "Exit", "Quitter").into());
        }
    });
}

fn window(paths: Paths, restarted: bool) -> Result<()> {
    let Some(instance) = single::Instance::acquire(paths.root(), restarted) else {
        // The running one has been told to show its window.
        return Ok(());
    };
    paths.check()?;
    let settings = Settings::load(&paths)?;
    let ui = MainWindow::new()?;
    let (refresh, wake) = mpsc::channel();
    let (timer, timer_changed) = mpsc::channel();
    let ctx: Ctx = Arc::new(App {
        paths,
        settings: Mutex::new(settings),
        ui: ui.as_weak(),
        refresh,
        timer,
        visible: true.into(),
        page: AtomicI32::new(0),
        busy: Default::default(),
        one_click_busy: false.into(),
        jobs: Default::default(),
        cancel: Default::default(),
        alerts: Default::default(),
    });

    ui.set_ui_font(if cfg!(windows) { "Microsoft YaHei UI" } else { "" }.into());
    prefs::apply_look(&ctx, &ui, true);
    let api = ui.global::<Api>();
    api.set_windows(cfg!(windows));
    api.set_version(env!("CARGO_PKG_VERSION").into());
    api.set_data_dir(ctx.paths.root().display().to_string().into());
    api.set_website_default(prefs::website_default(&ctx.paths).into());
    let c = ctx.clone();
    api.on_alert_answer(move |yes| {
        if let Some(ui) = c.ui.upgrade() {
            app::answer_alert(&c, ui.global::<Api>(), yes);
        }
    });
    api.on_exit_app(|| {
        let _ = slint::quit_event_loop();
    });
    let c = ctx.clone();
    api.on_restart_app(move || {
        let data = c.paths.root().to_path_buf();
        let started = std::env::current_exe().and_then(|exe| {
            std::process::Command::new(exe)
                .arg("--restarted")
                .arg("--data")
                .arg(data)
                .spawn()
        });
        match started {
            Ok(_) => {
                let _ = slint::quit_event_loop();
            }
            Err(e) => app::fail(&c, &e.into()),
        }
    });
    services::connect(&ctx, &ui);
    sites::connect(&ctx, &ui);
    store::connect(&ctx, &ui);
    customs::connect(&ctx, &ui);
    tools::connect(&ctx, &ui);
    prefs::connect(&ctx, &ui);

    let c = ctx.clone();
    ui.on_page_opened(move |page| {
        c.page.store(page, Ordering::Relaxed);
        match page {
            0 => c.wake(),
            1 => sites::reload(&c),
            2 => store::reload(&c),
            3 => customs::reload(&c),
            5 => prefs::show(&c),
            _ => {}
        }
    });

    let c = ctx.clone();
    let show = move || {
        if let Some(ui) = c.ui.upgrade() {
            c.visible.store(true, Ordering::Relaxed);
            let _ = ui.show();
            ui.window().set_minimized(false);
            sys::to_front();
            c.wake();
        }
    };
    let has_tray = match Tray::new() {
        Ok(tray) => {
            let open = show.clone();
            tray.on_open(open);
            tray.on_exit(|| {
                let _ = slint::quit_event_loop();
            });
            let shown = tray.show().is_ok();
            TRAY.set(Some(tray));
            translate_tray();
            shown
        }
        Err(_) => false,
    };
    let c = ctx.clone();
    ui.window().on_close_requested(move || {
        if has_tray {
            c.visible.store(false, Ordering::Relaxed);
        } else {
            let _ = slint::quit_event_loop();
        }
        CloseRequestResponse::HideWindow
    });
    instance.on_open(move || {
        let show = show.clone();
        let _ = slint::invoke_from_event_loop(show);
    });

    let c = ctx.clone();
    service::on_exit(move || c.wake());
    let c = ctx.clone();
    std::thread::spawn(move || services::refresher(c, wake));
    let c = ctx.clone();
    std::thread::spawn(move || services::timer(c, timer_changed));
    if ctx.settings().start_on_open && winservice::state() != winservice::State::Running {
        services::one_click(&ctx, true);
    }

    ui.show()?;
    slint::run_event_loop_until_quit()?;
    TRAY.set(None);
    Ok(())
}

/// Asks for a file without blocking the window.
pub fn pick_file(ctx: &Ctx, extensions: &[&str], f: impl FnOnce(Api, String) + 'static) {
    let mut d = rfd::AsyncFileDialog::new();
    if !extensions.is_empty() {
        d = d.add_filter(extensions.join(", "), extensions);
    }
    picked(ctx, d.pick_file(), f);
}

pub fn pick_folder(ctx: &Ctx, f: impl FnOnce(Api, String) + 'static) {
    picked(ctx, rfd::AsyncFileDialog::new().pick_folder(), f);
}

fn picked(
    ctx: &Ctx,
    dialog: impl std::future::Future<Output = Option<rfd::FileHandle>> + 'static,
    f: impl FnOnce(Api, String) + 'static,
) {
    let ui = ctx.ui.clone();
    let _ = slint::spawn_local(async move {
        if let (Some(file), Some(ui)) = (dialog.await, ui.upgrade()) {
            f(ui.global::<Api>(), mserver_core::paths::slash(file.path()));
        }
    });
}
