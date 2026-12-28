#![windows_subsystem = "windows"]

mod agent;
mod app;
#[cfg(target_os = "macos")]
mod bundle;
mod conda;
mod customs;
#[cfg(target_os = "macos")]
mod dock;
mod editor;
mod frame;
mod java;
mod local;
mod look;
mod node;
mod prefs;
mod python;
mod services;
mod single;
mod sites;
mod store;
mod tools;
mod update;
mod winservice;

slint::include_modules!();

use anyhow::{Context, Result};
use app::{App, Ctx};
use mserver_core::{hosts, i18n, msg, service, sys, textfile, Paths, Settings};
use slint::{CloseRequestResponse, ComponentHandle};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicI32, Ordering};
use std::sync::{mpsc, Arc, Mutex};

const HELP: &str = "MServer [--data <folder>] [--background] [--service=start|--service=stop]
        [mcp | call [<tool> [<JSON object> | - | <name>=<value>...]] | skill [<folder>]]";

fn main() {
    sys::init();
    i18n::set(sys::ui_language());
    let args: Vec<String> = std::env::args().skip(1).collect();
    if let Err(e) = run(&args) {
        let text = format!("{e:#}");
        let console = args.iter().any(|a| {
            (a.starts_with("--") && !["--data", "--restarted", "--background"].contains(&a.as_str()))
                || CONSOLE.contains(&a.as_str())
        });
        if console {
            if !sys::has_stdout() {
                sys::attach_console();
            }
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

/// Commands that answer in a terminal or a pipe, never in a window.
const CONSOLE: [&str; 3] = ["mcp", "call", "skill"];

fn owned(v: &[&String]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn run(args: &[String]) -> Result<()> {
    let mut paths = None;
    let mut command = None;
    let mut operands: Vec<&String> = vec![];
    let mut restarted = false;
    let mut background = false;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--data" => {
                let dir = PathBuf::from(it.next().context(HELP)?);
                paths = Some(Paths::new(std::path::absolute(dir)?));
            }
            "--restarted" => restarted = true,
            // In the tray only, as when an agent needs it.
            "--background" => background = true,
            "mcp" if command.is_none() => command = Some("mcp"),
            // What follows is the tool's or the folder; only `--data` is still MServer's.
            c @ ("call" | "skill") if command.is_none() => {
                command = Some(c);
                while let Some(x) = it.next() {
                    match x.as_str() {
                        "--data" => {
                            let dir = PathBuf::from(it.next().context(HELP)?);
                            paths = Some(Paths::new(std::path::absolute(dir)?));
                        }
                        _ => operands.push(x),
                    }
                }
            }
            "--write-hosts" => {
                command = Some("--write-hosts");
                operands.push(it.next().context(HELP)?);
            }
            // What to write, then where.
            "--write-file" => {
                command = Some("--write-file");
                operands.extend([it.next().context(HELP)?, it.next().context(HELP)?]);
            }
            // A word, then what it applies to.
            c @ ("--control-service" | "--system-path") => {
                command = Some(c);
                operands.extend([it.next().context(HELP)?, it.next().context(HELP)?]);
            }
            c @ ("--uninstall" | "--stop-iis" | "--install-service" | "--remove-service" | "--stop-service"
            | "--run-service" | "--service=start" | "--service=stop") => command = Some(c),
            // Finder passes arguments of its own.
            a if cfg!(target_os = "macos") && a.starts_with("-psn") => {}
            _ => anyhow::bail!(HELP),
        }
    }
    // A data folder of its own means that somebody only tries something.
    #[cfg(target_os = "macos")]
    let settle = paths.is_none() || restarted;
    let paths = match paths {
        Some(p) => p,
        None => Paths::detect()?,
    };
    match command {
        #[cfg(target_os = "macos")]
        None if settle && bundle::settle(&paths, restarted)? => Ok(()),
        None => window(paths, restarted, background),
        Some(c @ ("mcp" | "call" | "skill")) => {
            if let Ok(settings) = Settings::load(&paths) {
                i18n::set(prefs::language(&settings));
            }
            match c {
                "mcp" => agent::stdio(paths),
                "call" => agent::call(paths, &owned(&operands)),
                _ => agent::skill_command(paths, &owned(&operands)),
            }
        }
        Some("--write-hosts") => hosts::install_from(Path::new(operands[0])),
        Some("--write-file") => textfile::install_from(Path::new(operands[0]), Path::new(operands[1])),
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
        Some("--uninstall") => uninstall(&paths),
        #[cfg(windows)]
        Some("--stop-iis") => {
            let out = sys::command("net.exe").args(["stop", "http", "/y"]).output()?;
            anyhow::ensure!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
            Ok(())
        }
        #[cfg(windows)]
        Some("--control-service") => {
            if operands[0] == "remove" {
                return mserver_core::sys::delete_service(operands[1]).with_context(|| operands[1].clone());
            }
            let action = mserver_core::local::Action::parse(operands[0]).context(HELP)?;
            mserver_core::local::control_service(operands[1], action).with_context(|| operands[1].clone())
        }
        #[cfg(windows)]
        Some("--system-path") => mserver_core::envvar::system_path(operands[1], operands[0] == "add"),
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

/// The uninstaller runs this first, so that nothing is left behind that needs this program.
/// Websites, databases and settings stay.
#[cfg(windows)]
fn uninstall(paths: &Paths) -> Result<()> {
    let exe = std::env::current_exe()?.display().to_string().to_lowercase();
    let mine = |s: &sys::WinService| {
        s.name.eq_ignore_ascii_case(mserver_core::APP_NAME) && s.command.to_lowercase().contains(&exe)
    };
    if sys::services().iter().any(mine) {
        sys::run_elevated(&["--remove-service", "--data", &paths.root().display().to_string()])?;
    }
    let list: Vec<_> = service::all(paths).into_iter().filter(|s| !s.custom).collect();
    for (s, e) in service::each(&list, service::stop) {
        sys::attach_console();
        eprintln!("{}: {e:#}", s.label);
    }
    let mut settings = Settings::load(paths)?;
    if settings.enable_env {
        settings.enable_env = false;
        mserver_core::envvar::apply(paths, &settings)?;
        settings.save(paths)?;
    }
    Ok(())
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

fn window(paths: Paths, restarted: bool, background: bool) -> Result<()> {
    let Some(instance) = single::Instance::acquire(paths.root(), restarted, !background) else {
        // The running one has been told to show its window.
        return Ok(());
    };
    paths.check()?;
    let settings = Settings::load(&paths)?;
    frame::prepare()?;
    let ui = MainWindow::new()?;
    frame::connect(&ui);
    let (refresh, wake) = mpsc::channel();
    let (timer, timer_changed) = mpsc::channel();
    let ctx: Ctx = Arc::new(App {
        paths,
        settings: Mutex::new(settings),
        ui: ui.as_weak(),
        refresh,
        timer,
        visible: (!background).into(),
        page: AtomicI32::new(0),
        busy: Default::default(),
        one_click_busy: false.into(),
        jobs: Default::default(),
        cancel: Default::default(),
        alerts: Default::default(),
        releases: Default::default(),
        python: Default::default(),
        conda: Default::default(),
        java: Default::default(),
        local: Default::default(),
        scanned: Default::default(),
        scanning: Default::default(),
        local_status: Default::default(),
        update: Default::default(),
    });

    let (ui_font, mono_font) = app::fonts();
    ui.set_ui_font(ui_font.into());
    ui.set_mono_font(mono_font.into());
    ui.global::<Brand>().on_letters(|name| look::letters(&name).into());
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
    let c = ctx.clone();
    api.on_exit_app(move || editor::leave(&c, quit));
    let c = ctx.clone();
    api.on_restart_app(move || editor::leave(&c, restart));
    services::connect(&ctx, &ui);
    sites::connect(&ctx, &ui);
    store::connect(&ctx, &ui);
    customs::connect(&ctx, &ui);
    tools::connect(&ctx, &ui);
    prefs::connect(&ctx, &ui);
    node::connect(&ctx, &ui);
    python::connect(&ctx, &ui);
    conda::connect(&ctx, &ui);
    java::connect(&ctx, &ui);
    local::connect(&ctx, &ui);
    update::connect(&ctx, &ui);

    let c = ctx.clone();
    ui.on_page_opened(move |page| {
        c.page.store(page, Ordering::Relaxed);
        match page {
            0 => c.wake(),
            1 => sites::reload(&c),
            2 => store::reload(&c),
            3 => customs::reload(&c),
            5 => prefs::show(&c),
            node::PAGE => {
                prefs::show(&c);
                node::show(&c);
                local::opened(&c);
            }
            python::PAGE => {
                prefs::show(&c);
                python::show(&c);
                python::look(&c);
                conda::look(&c);
                local::opened(&c);
            }
            java::PAGE => {
                prefs::show(&c);
                java::show(&c);
                conda::look(&c);
                local::opened(&c);
            }
            local::PAGE => local::opened(&c),
            _ => {}
        }
    });

    let c = ctx.clone();
    let reveal = move || {
        if let Some(ui) = c.ui.upgrade() {
            c.visible.store(true, Ordering::Relaxed);
            let _ = ui.show();
            ui.window().set_minimized(false);
            c.wake();
        }
    };
    // macOS has brought the program itself to the front by then. `to_front` would look like
    // another click on the icon.
    #[cfg(target_os = "macos")]
    dock::on_reopen({
        let reveal = reveal.clone();
        move || {
            let _ = slint::invoke_from_event_loop(reveal.clone());
        }
    });
    let show = move || {
        reveal();
        sys::to_front();
    };
    let has_tray = match Tray::new() {
        Ok(tray) => {
            let open = show.clone();
            tray.on_open(open);
            let c = ctx.clone();
            tray.on_exit(move || editor::leave(&c, quit));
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
        } else if editor::unsaved().is_empty() {
            quit(&c);
        } else {
            editor::leave(&c, quit);
            return CloseRequestResponse::KeepWindowShown;
        }
        CloseRequestResponse::HideWindow
    });
    instance.on_open(move || {
        let show = show.clone();
        let _ = slint::invoke_from_event_loop(show);
    });

    local::start(&ctx);
    node::start(&ctx);
    python::start(&ctx);
    #[cfg(target_os = "macos")]
    bundle::tidy(&ctx);
    let c = ctx.clone();
    service::on_exit(move || c.wake());
    let c = ctx.clone();
    std::thread::spawn(move || services::refresher(c, wake));
    let c = ctx.clone();
    std::thread::spawn(move || services::timer(c, timer_changed));
    if ctx.settings().start_on_open && winservice::state() != winservice::State::Running {
        services::one_click(&ctx, true);
    }

    agent::apply(&ctx);
    std::thread::spawn(agent::place_console);
    if !background {
        ui.show()?;
    }
    slint::run_event_loop_until_quit()?;
    TRAY.set(None);
    Ok(())
}

fn quit(_: &Ctx) {
    let _ = slint::quit_event_loop();
}

fn restart(ctx: &Ctx) {
    let data = ctx.paths.root().to_path_buf();
    let started = std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .arg("--restarted")
            .arg("--data")
            .arg(data)
            .spawn()
    });
    match started {
        Ok(_) => quit(ctx),
        Err(e) => app::fail(ctx, &e.into()),
    }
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

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// Where a translation is missing, the English text is shown, and nothing else tells.
    #[test]
    fn every_text_of_the_interface_is_translated() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR"));
        let read = |p: &Path| std::fs::read_to_string(p).unwrap().replace("\r\n", "\n");
        let files = std::fs::read_dir(root.join("ui")).unwrap();
        let ui: String = files.map(|f| read(&f.unwrap().path())).collect();
        let texts: Vec<&str> = ui.split("@tr(\"").skip(1).filter_map(|t| t.split('"').next()).collect();
        assert!(texts.len() > 100, "{}", texts.len());
        for lang in ["zh", "fr"] {
            let have = read(&root.join("lang").join(lang).join("LC_MESSAGES/mserver.po"));
            let missing = |t: &&&str| {
                let entry = format!("\nmsgid \"{t}\"\nmsgstr \"");
                have.split_once(&entry).is_none_or(|(_, rest)| rest.starts_with('"'))
            };
            let missing: Vec<&&str> = texts.iter().filter(missing).collect();
            assert!(missing.is_empty(), "{lang}: {missing:#?}");
        }
    }
}
