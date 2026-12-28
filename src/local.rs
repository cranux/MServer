//! Software that was on this computer before: the page that lists it, and what can be done there.

use crate::app::{self, fail, lock, on_ui, toast, Ctx};
use crate::services::with_busy;
use crate::{Api, LocalGroup, LocalRow, MainWindow, ServiceRow};
use anyhow::{Context, Result};
use mserver_core::category::Category;
use mserver_core::local::{self, Action, Found, Origin, State};
use mserver_core::removal::{self, Plan};
use mserver_core::{msg, node, python, sys};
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
    let c = ctx.clone();
    api.on_local_fold(move |id| fold(&c, &id));
    let ui_weak = ui.as_weak();
    api.on_local_choose(move |to| {
        if let Some(ui) = ui_weak.upgrade() {
            let api = ui.global::<Api>();
            mark(&api, step(&folds(&api), api.get_local_at(), to));
        }
    });
    let c = ctx.clone();
    api.on_local_uninstall(move |id| ask_uninstall(&c, &id));
}

/// Folds or unfolds a group, and remembers it.
fn fold(ctx: &Ctx, id: &str) {
    if let Some(ui) = ctx.ui.upgrade() {
        let api = ui.global::<Api>();
        let groups = api.get_local_groups();
        if let Some((i, mut g)) = groups.iter().enumerate().find(|(_, g)| g.id == id) {
            g.folded = !g.folded;
            groups.set_row_data(i, g);
            mark(&api, api.get_local_at());
        }
    }
    app::change_settings(ctx, |s| match s.local_folds.iter().position(|x| x == id) {
        Some(i) => drop(s.local_folds.remove(i)),
        None => s.local_folds.push(id.into()),
    });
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
        // Without its folder, `store` has complained already.
        if ctx.paths.check().is_ok() {
            let list = lock(&ctx.local).clone();
            if let Err(e) = node::remember(&ctx.paths, &list, true) {
                fail(&ctx, &e);
            }
        }
        if let Err(e) = crate::java::refresh(&ctx) {
            fail(&ctx, &e);
        }
        ctx.wake();
        on_ui(&ctx, |ctx, _, api| {
            api.set_scanning(false);
            crate::store::reload(ctx);
            crate::node::show(ctx);
            // One may have been uninstalled on this page.
            crate::python::show(ctx);
            crate::java::show(ctx);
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
    with_busy(ctx, vec![id.clone()], move |ctx| control(ctx, &id, action));
}

fn control(ctx: &Ctx, id: &str, action: Action) -> Result<()> {
    let mut f = find(ctx, id)?;
    if action != Action::Start {
        local::observe(&mut f);
        update(ctx, &f);
    }
    let r = local::control(&ctx.paths, &f, action);
    local::ask_homebrew(&mut f);
    update(ctx, &f);
    r
}

/// [`act`], done before it returns.
pub fn control_now(ctx: &Ctx, id: &str, action: Action) -> Result<()> {
    lock(&ctx.busy).insert(id.to_string());
    ctx.wake();
    let r = control(ctx, id, action);
    lock(&ctx.busy).remove(id);
    ctx.wake();
    r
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
    with_busy(ctx, busy, move |ctx| upgrade_found(ctx, &id));
}

fn upgrade_found(ctx: &Ctx, id: &str) -> Result<()> {
    let f = find(ctx, id)?;
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let r = local::upgrade(&ctx.paths, &f, &cancel, &|line| {
        lock(&ctx.local_status).insert(id.to_string(), line.to_string());
        ctx.wake();
    });
    lock(&ctx.local_status).remove(id);
    scan(ctx);
    r?;
    toast(ctx, msg!("{} 已升级", "{} is upgraded", "{} est à jour", f.name));
    Ok(())
}

/// [`upgrade`], done before it returns.
pub fn upgrade_now(ctx: &Ctx, id: &str) -> Result<()> {
    ensure_free(ctx, &[id.to_string()])?;
    lock(&ctx.busy).insert(id.to_string());
    ctx.wake();
    let r = upgrade_found(ctx, id);
    lock(&ctx.busy).remove(id);
    ctx.wake();
    r
}

fn ensure_free(ctx: &Ctx, ids: &[String]) -> Result<()> {
    let busy = lock(&ctx.busy);
    match ids.iter().find(|i| busy.contains(*i)) {
        Some(i) => anyhow::bail!("{i} is busy with something else; try again in a moment"),
        None => Ok(()),
    }
}

/// Finding out how can take a few seconds.
fn ask_uninstall(ctx: &Ctx, id: &str) {
    let id = id.to_string();
    if lock(&ctx.busy).contains(&id) {
        return;
    }
    with_busy(ctx, vec![id.clone()], move |ctx| {
        let list = lock(&ctx.local).clone();
        let plan = removal::plan(&ctx.paths, &find(ctx, &id)?, &list)?;
        let ok = msg!("卸载", "Uninstall", "Désinstaller");
        app::confirm(ctx, ok.clone(), plan.text(&ctx.paths), ok, move |ctx| {
            uninstall(ctx, plan)
        });
        Ok(())
    });
}

fn uninstall(ctx: &Ctx, plan: Plan) {
    let ids: Vec<String> = std::iter::once(&plan.found)
        .chain(&plan.with)
        .map(|f| f.id.clone())
        .collect();
    if ids.iter().any(|i| lock(&ctx.busy).contains(i)) {
        return;
    }
    with_busy(ctx, ids.clone(), move |ctx| {
        let text = carry_out(ctx, &plan, &ids)?;
        toast(ctx, text);
        Ok(())
    });
}

/// Uninstalls as planned; says how that went.
fn carry_out(ctx: &Ctx, plan: &Plan, ids: &[String]) -> Result<String> {
    let id = &plan.found.id;
    let r = plan.run(&ctx.paths, &|line| {
        lock(&ctx.local_status).insert(id.clone(), line.to_string());
        ctx.wake();
    });
    lock(&ctx.local_status).remove(id);
    if matches!(r, Ok(true)) {
        lock(&ctx.local).retain(|f| !ids.contains(&f.id));
        store(ctx);
    }
    // One that began before may still have seen it.
    while ctx.scanning.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(200));
    }
    scan(ctx);
    let name = &plan.found.name;
    Ok(if r? {
        msg!("{} 已卸载", "{} is uninstalled", "{} est désinstallé", name)
    } else {
        msg!(
            "{} 还在。如果卸载程序还开着，完成后点「重新扫描」。",
            "{} is still there. If its uninstaller is still open, scan again when it is done.",
            "{} est toujours là. Si son désinstallateur est encore ouvert, relancez l'analyse ensuite.",
            name
        )
    })
}

/// [`uninstall`], done before it returns.
pub fn uninstall_now(ctx: &Ctx, plan: Plan) -> Result<String> {
    let ids: Vec<String> = std::iter::once(&plan.found)
        .chain(&plan.with)
        .map(|f| f.id.clone())
        .collect();
    ensure_free(ctx, &ids)?;
    lock(&ctx.busy).extend(ids.iter().cloned());
    ctx.wake();
    let r = carry_out(ctx, &plan, &ids);
    lock(&ctx.busy).retain(|n| !ids.contains(n));
    ctx.wake();
    r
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

/// Everything in the list of the page, also what is in folded groups.
fn listed(api: &Api) -> app::Listed {
    local_rows(api).into_iter().map(|r| (r.id, false)).collect()
}

fn local_rows(api: &Api) -> Vec<LocalRow> {
    let groups = api.get_local_groups();
    groups.iter().flat_map(|g| g.rows.iter().collect::<Vec<_>>()).collect()
}

/// Whether each group is folded, and how many rows it has.
fn folds(api: &Api) -> Vec<(bool, i32)> {
    let groups = api.get_local_groups();
    groups.iter().map(|g| (g.folded, g.rows.row_count() as i32)).collect()
}

/// Shows this row beside the list.
fn mark(api: &Api, at: i32) {
    let folds = folds(api);
    let spot = spot(&folds, at);
    let current = usize::try_from(at)
        .ok()
        .and_then(|at| local_rows(api).into_iter().nth(at));
    api.set_local_current(current.unwrap_or_default());
    api.set_local_count(folds.iter().map(|g| g.1).sum());
    api.set_local_hidden(spot.hidden);
    api.set_local_above(spot.above);
    api.set_local_titles(spot.titles);
    api.set_local_at(at);
}

/// Where a row is in the list.
#[derive(Debug, Default, PartialEq)]
struct Spot {
    /// Its group is folded.
    hidden: bool,
    /// How many rows are above it that are not.
    above: i32,
    titles: i32,
}

fn spot(folds: &[(bool, i32)], at: i32) -> Spot {
    let mut spot = Spot::default();
    let mut first = 0;
    for (folded, rows) in folds {
        spot.titles += 1;
        if at < first + rows {
            spot.hidden = *folded;
            spot.above += at - first;
            break;
        }
        if !folded {
            spot.above += rows;
        }
        first += rows;
    }
    spot
}

/// The row to go to from `from` when `to` was asked for: what is folded is passed over. Stays
/// where it is if there is nothing more that way.
fn step(folds: &[(bool, i32)], from: i32, to: i32) -> i32 {
    let count: i32 = folds.iter().map(|g| g.1).sum();
    let seen = |at: &i32| !spot(folds, *at).hidden;
    let found = if to >= from {
        // Back again from the end, for the last one of all.
        (to..count)
            .find(seen)
            .or_else(|| (from + 1..to.min(count)).rev().find(seen))
    } else {
        let below = to.min(count - 1);
        (0..=below)
            .rev()
            .find(seen)
            .or_else(|| (below.max(0)..from.min(count)).find(seen))
    };
    found.unwrap_or(from.max(if count > 0 { 0 } else { -1 }))
}

/// Where the choice is after the list changed: with what it showed, or else on the nearest row in
/// sight.
fn after(before: &app::Listed, at: i32, now: &app::Listed, folds: &[(bool, i32)]) -> i32 {
    let shown = usize::try_from(at).ok().and_then(|at| before.get(at));
    shown
        .and_then(|(id, _)| app::place(now, id))
        .unwrap_or_else(|| step(folds, -1, at.max(0)))
}

/// `folds` are the groups that are not as they are at first.
pub fn show(api: &Api, rows: &[Row], folds: &[String]) {
    let port = |r: &Row| r.state.port.map(|p| p.to_string()).unwrap_or_default();
    let files = |old: Option<ModelRc<slint::SharedString>>, r: &Row| {
        let folder = msg!("打开目录", "Open folder", "Ouvrir le dossier");
        app::keep_strings(old, std::iter::once(folder).chain(r.conf.clone()).collect())
    };
    let brewed = |r: &Row| matches!(r.found.origin, Origin::Brew { .. });
    let groups = api.get_local_groups();
    let before = listed(api);
    let mut first = 0;
    let mut new_groups = vec![];
    for category in Category::ALL {
        let mine: Vec<&Row> = rows.iter().filter(|r| r.found.category == category).collect();
        if mine.is_empty() {
            continue;
        }
        // Says nothing where it goes for all of them.
        let all_brewed = mine.iter().all(|r| brewed(r));
        let known = groups.iter().find(|g| g.id == category.id());
        let mut model = known.map(|g| g.rows).unwrap_or_default();
        let list = mine
            .iter()
            .enumerate()
            .map(|(i, r)| LocalRow {
                id: r.found.id.as_str().into(),
                name: r.found.name.as_str().into(),
                version: r.found.version.as_str().into(),
                detail: if r.found.about.is_empty() {
                    r.found.exe.display().to_string().into()
                } else {
                    r.found.about.as_str().into()
                },
                origin: match r.found.origin {
                    Origin::Brew { .. } if all_brewed => "".into(),
                    Origin::Brew { .. } => "Homebrew".into(),
                    Origin::WinService(_) => msg!("Windows 服务", "Windows service", "Service Windows").into(),
                    Origin::Plain if local::of_nvm(r.found.real_exe()) => "nvm".into(),
                    Origin::Plain if python::of_uv(r.found.real_exe()).is_some() => "uv".into(),
                    Origin::Plain => "".into(),
                },
                server: r.found.server,
                running: r.state.running,
                busy: r.busy,
                status: r.status.as_str().into(),
                port: port(r).into(),
                latest: r.found.latest.as_str().into(),
                can_start: r.found.can_start(),
                files: files(model.row_data(i).map(|o| o.files), r),
            })
            .collect();
        app::sync(model.clone(), list, |m| model = m);
        let newer = mine.iter().filter(|r| !r.found.latest.is_empty()).count();
        new_groups.push(LocalGroup {
            id: category.id().into(),
            title: category.title().into(),
            upgrades: if newer == 0 {
                "".into()
            } else {
                msg!("{} 个可升级", "{} to upgrade", "{} à mettre à jour", newer).into()
            },
            folded: category.folded() != folds.iter().any(|f| f == category.id()),
            first,
            rows: model,
        });
        first += mine.len() as i32;
    }
    app::sync(groups, new_groups, |m| api.set_local_groups(m));
    mark(api, after(&before, api.get_local_at(), &listed(api), &self::folds(api)));

    // Some are on the pages for Node and Java too.
    for list in [api.get_other_nodes(), api.get_other_javas()] {
        for (i, mut n) in list.iter().enumerate() {
            let busy = rows.iter().any(|r| r.busy && r.found.id == n.id.as_str());
            if n.busy != busy {
                n.busy = busy;
                list.set_row_data(i, n);
            }
        }
    }

    // The services page has them too, except those MServer runs with its own configuration, and
    // what only came along with something else.
    let old = api.get_local_services();
    let list = rows
        .iter()
        .filter(|r| r.found.server && !r.ours)
        .filter(|r| r.found.category != Category::Dependencies || r.state.running)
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
                has_page: false,
                mcp_url: Default::default(),
                files: files(old.row_data(i).map(|o| o.files), r),
            }
        })
        .collect();
    app::sync(old, list, |m| api.set_local_services(m));
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two rows, three folded ones, one more, and a folded one at the end.
    const FOLDS: [(bool, i32); 4] = [(false, 2), (true, 3), (false, 1), (true, 1)];

    #[test]
    fn the_choice_does_not_fall_into_a_folded_group() {
        let list = |v: &[&str]| -> app::Listed { v.iter().map(|s| ((*s).into(), false)).collect() };
        let before = list(&["a", "b", "x", "y", "c"]);
        // "b" was the last one of its group, and the next one is folded.
        let folds = [(false, 1), (true, 2), (false, 1)];
        assert_eq!(after(&before, 1, &list(&["a", "x", "y", "c"]), &folds), 3);
        let folds = [(false, 1), (true, 2)];
        assert_eq!(after(&before, 1, &list(&["a", "x", "y"]), &folds), 0);
        // Folding its group is no reason to leave it.
        let folds = [(true, 2), (true, 2), (false, 1)];
        assert_eq!(after(&before, 1, &before, &folds), 1);
        assert_eq!(after(&list(&[]), -1, &before, &folds), 4);
    }

    #[test]
    fn a_row_is_below_what_is_in_sight() {
        let spot = |at| super::spot(&FOLDS, at);
        assert_eq!(
            spot(0),
            Spot {
                hidden: false,
                above: 0,
                titles: 1
            }
        );
        assert_eq!(
            spot(1),
            Spot {
                hidden: false,
                above: 1,
                titles: 1
            }
        );
        assert!(spot(3).hidden);
        // Past two rows and the title of the folded group.
        assert_eq!(
            spot(5),
            Spot {
                hidden: false,
                above: 2,
                titles: 3
            }
        );
    }

    #[test]
    fn arrow_keys_pass_over_what_is_folded() {
        assert_eq!(step(&FOLDS, 0, 1), 1);
        assert_eq!(step(&FOLDS, 1, 2), 5);
        assert_eq!(step(&FOLDS, 5, 4), 1);
        // Nothing more that way.
        assert_eq!(step(&FOLDS, 5, 6), 5);
        assert_eq!(step(&FOLDS, 0, -1), 0);
        // The last and the first one of all.
        assert_eq!(step(&FOLDS, 0, 6), 5);
        assert_eq!(step(&[(true, 2), (false, 3)], 4, 0), 2);
    }

    #[test]
    fn the_first_choice_is_in_sight_if_anything_is() {
        assert_eq!(step(&FOLDS, -1, 0), 0);
        assert_eq!(step(&[(true, 3), (false, 1)], -1, 0), 3);
        assert_eq!(step(&[(true, 3)], -1, 0), 0);
        assert_eq!(step(&[], -1, 0), -1);
    }
}
