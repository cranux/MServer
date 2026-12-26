//! Software that was on this computer before: the page that lists it, and what can be done there.

use crate::app::{self, fail, lock, on_ui, toast, Ctx};
use crate::services::with_busy;
use crate::{Api, LocalRow, MainWindow, ServiceRow};
use anyhow::{Context, Result};
use mserver_core::local::{self, Action, Found, Origin, State};
use mserver_core::{msg, sys};
use slint::{ComponentHandle, Model, ModelRc};
use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

pub const PAGE: i32 = 8;

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    api.set_homebrew(local::has_homebrew());
    let c = ctx.clone();
    api.on_local_scan(move || scan(&c));
    let c = ctx.clone();
    api.on_local_updates(move || {
        let ctx = c.clone();
        on_ui(&ctx, |_, _, api| api.set_checking_updates(true));
        std::thread::spawn(move || {
            let r = local::check_updates();
            on_ui(&ctx, |_, _, api| api.set_checking_updates(false));
            match r {
                Ok(()) => scan(&ctx),
                Err(e) => fail(&ctx, &e),
            }
        });
    });
    let c = ctx.clone();
    api.on_local_upgrade(move |id| upgrade(&c, &id));
}

/// Shows the last result at once. The very first start looks around by itself.
pub fn start(ctx: &Ctx) {
    match local::load(&ctx.paths) {
        Some(list) => *lock(&ctx.local) = list,
        None => scan(ctx),
    }
}

pub fn opened(ctx: &Ctx) {
    ctx.wake();
    let old = lock(&ctx.scanned).is_none_or(|t| t.elapsed() > Duration::from_secs(300));
    if old {
        scan(ctx);
    }
}

pub fn scan(ctx: &Ctx) {
    if ctx.scanning.swap(true, Ordering::Relaxed) {
        return;
    }
    on_ui(ctx, |_, _, api| api.set_scanning(true));
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        let old = lock(&ctx.local).clone();
        let new = local::scan(&ctx.paths, &old);
        *lock(&ctx.local) = new;
        *lock(&ctx.scanned) = Some(Instant::now());
        ctx.scanning.store(false, Ordering::Relaxed);
        store(&ctx);
        ctx.wake();
        on_ui(&ctx, |ctx, _, api| {
            api.set_scanning(false);
            crate::store::reload(ctx);
        });
    });
}

fn store(ctx: &Ctx) {
    let list = lock(&ctx.local).clone();
    if let Err(e) = ctx.paths.check().and_then(|_| local::save(&ctx.paths, &list)) {
        fail(ctx, &e);
    }
}

fn find(ctx: &Ctx, id: &str) -> Result<Found> {
    let list = lock(&ctx.local);
    list.iter().find(|f| f.id == id).cloned().context(id.to_string())
}

/// Keeps what an action found out about one entry.
fn update(ctx: &Ctx, f: &Found) {
    let mut list = lock(&ctx.local);
    let changed = match list.iter_mut().find(|x| x.id == f.id) {
        Some(x) if x != f => {
            *x = f.clone();
            true
        }
        _ => false,
    };
    drop(list);
    if changed {
        store(ctx);
    }
}

pub fn act(ctx: &Ctx, id: &str, action: &str) {
    let (Some(action), id) = (Action::parse(action), id.to_string()) else {
        return;
    };
    with_busy(ctx, vec![id.clone()], move |ctx| {
        let mut f = find(ctx, &id)?;
        if action != Action::Start {
            local::observe(&mut f);
            update(ctx, &f);
        }
        let r = local::control(&ctx.paths, &f, action);
        local::ask_homebrew(&mut f);
        update(ctx, &f);
        r
    });
}

pub fn open_file(ctx: &Ctx, id: &str, index: i32) -> Result<()> {
    let f = find(ctx, id)?;
    match f.conf().filter(|_| index > 0) {
        Some(file) => app::open_text(ctx, &file),
        None => sys::open(f.folder()),
    }
}

fn upgrade(ctx: &Ctx, id: &str) {
    let id = id.to_string();
    if lock(&ctx.busy).contains(&id) {
        return;
    }
    let mut busy = vec![id.clone()];
    if let Ok(f) = find(ctx, &id) {
        busy.extend(
            mserver_core::catalog::all()
                .into_iter()
                .filter(|a| f.matches_app(&ctx.paths, a))
                .map(|a| a.name),
        );
    }
    with_busy(ctx, busy, move |ctx| {
        let f = find(ctx, &id)?;
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let r = local::upgrade(&ctx.paths, &f, &cancel, &|line| {
            lock(&ctx.local_status).insert(id.clone(), line.to_string());
            ctx.wake();
        });
        lock(&ctx.local_status).remove(&id);
        scan(ctx);
        r?;
        toast(ctx, msg!("{} 已升级", "{} is upgraded", "{} est à jour", f.name));
        Ok(())
    });
}

// ---- rows ----------------------------------------------------------------------------------

#[derive(Clone, PartialEq)]
pub struct Row {
    found: Found,
    state: State,
    busy: bool,
    status: String,
    conf: Option<String>,
    /// MServer runs it with its own configuration.
    ours: bool,
}

pub fn rows(ctx: &Ctx, list: &[Found], states: &[State], busy: &HashSet<String>) -> Vec<Row> {
    let status = lock(&ctx.local_status).clone();
    list.iter()
        .zip(states)
        .map(|(f, s)| Row {
            busy: busy.contains(&f.id),
            status: status.get(&f.id).cloned().unwrap_or_default(),
            conf: f
                .conf()
                .and_then(|c| Some(c.file_name()?.to_string_lossy().into_owned())),
            ours: f.is_ours(&ctx.paths),
            found: f.clone(),
            state: s.clone(),
        })
        .collect()
}

pub fn show(api: &Api, rows: &[Row]) {
    let port = |r: &Row| r.state.port.map(|p| p.to_string()).unwrap_or_default();
    let files = |old: Option<ModelRc<slint::SharedString>>, r: &Row| {
        let folder = msg!("打开目录", "Open folder", "Ouvrir le dossier");
        app::keep_strings(old, std::iter::once(folder).chain(r.conf.clone()).collect())
    };
    let group = |old: ModelRc<LocalRow>, want: &dyn Fn(&Found) -> bool| -> (ModelRc<LocalRow>, Vec<LocalRow>) {
        let list = rows
            .iter()
            .filter(|r| want(&r.found))
            .enumerate()
            .map(|(i, r)| LocalRow {
                id: r.found.id.as_str().into(),
                name: r.found.name.as_str().into(),
                version: r.found.version.as_str().into(),
                path: r.found.exe.display().to_string().into(),
                origin: match r.found.origin {
                    Origin::Brew { .. } => "Homebrew".into(),
                    Origin::WinService(_) => msg!("Windows 服务", "Windows service", "Service Windows").into(),
                    Origin::Plain => "".into(),
                },
                server: r.found.server,
                running: r.state.running,
                busy: r.busy,
                status: r.status.as_str().into(),
                port: port(r).into(),
                latest: r.found.latest.as_str().into(),
                can_start: r.found.can_start(),
                files: files(old.row_data(i).map(|o| o.files), r),
            })
            .collect();
        (old, list)
    };
    let (old, new) = group(api.get_local_servers(), &|f| f.server);
    app::sync(old, new, |m| api.set_local_servers(m));
    let (old, new) = group(api.get_local_tools(), &|f| !f.server && !f.kind.is_empty());
    app::sync(old, new, |m| api.set_local_tools(m));
    let (old, new) = group(api.get_local_others(), &|f| !f.server && f.kind.is_empty());
    app::sync(old, new, |m| api.set_local_others(m));

    // The services page has them too, except those MServer runs with its own configuration.
    let old = api.get_local_services();
    let list = rows
        .iter()
        .filter(|r| r.found.server && !r.ours)
        .enumerate()
        .map(|(i, r)| {
            let origin = match r.found.origin {
                Origin::Brew { .. } => "Homebrew".to_string(),
                Origin::WinService(_) => msg!("Windows 服务", "Windows service", "Service Windows"),
                Origin::Plain => String::new(),
            };
            let subtitle = match (origin.is_empty(), r.found.version.is_empty()) {
                (false, false) => format!("{origin} · {}", r.found.version),
                (false, true) => origin,
                (true, false) => r.found.version.clone(),
                (true, true) => String::new(),
            };
            let brand = if r.found.kind.is_empty() {
                crate::services::brand_of(&r.found.name)
            } else {
                crate::services::brand_of(&r.found.kind)
            };
            ServiceRow {
                name: r.found.id.as_str().into(),
                label: if r.found.kind.is_empty() || r.found.name.contains(char::is_numeric) {
                    r.found.name.clone()
                } else {
                    format!("{} {}", r.found.name, r.found.version)
                }
                .trim()
                .into(),
                subtitle: subtitle.into(),
                brand: brand.into(),
                port: port(r).into(),
                running: r.state.running,
                busy: r.busy,
                can_start: r.found.can_start(),
                files: files(old.row_data(i).map(|o| o.files), r),
            }
        })
        .collect();
    app::sync(old, list, |m| api.set_local_services(m));
}
