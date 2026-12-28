//! State shared by all pages, and how work moves off the interface thread and back.

use crate::{Api, MainWindow};
use anyhow::Result;
use mserver_core::service::PortInUse;
use mserver_core::{msg, service, settings, Paths, Settings};
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::atomic::{AtomicBool, AtomicI32, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard};

pub type Ctx = Arc<App>;

type Action = Box<dyn FnOnce(&Ctx) + Send>;

#[derive(Default)]
pub struct Alert {
    pub title: String,
    pub text: String,
    /// Label of the button that runs `action`; empty for a plain message.
    pub ok: String,
    pub danger: bool,
    pub action: Option<Action>,
}

pub struct App {
    pub paths: Paths,
    pub settings: Mutex<Settings>,
    pub ui: slint::Weak<MainWindow>,
    /// Wakes the thread that looks at the services.
    pub refresh: Sender<()>,
    /// Restarts the countdown of the timed restart.
    pub timer: Sender<()>,
    pub visible: AtomicBool,
    pub page: AtomicI32,
    /// Services something is being done to.
    pub busy: Mutex<HashSet<String>>,
    pub one_click_busy: AtomicBool,
    pub jobs: Mutex<HashMap<String, crate::store::Job>>,
    /// Cancels the PHP extension being installed.
    pub cancel: Arc<AtomicBool>,
    pub alerts: Mutex<VecDeque<Alert>>,
    /// Every Node version there is, once it was asked for.
    pub releases: Mutex<Vec<mserver_core::node::Release>>,
    pub python: Mutex<crate::python::State>,
    pub conda: Mutex<crate::conda::State>,
    pub java: Mutex<crate::java::State>,
    /// What the last scan of this computer found, and when it was.
    pub local: Mutex<Vec<mserver_core::local::Found>>,
    pub scanned: Mutex<Option<std::time::Instant>>,
    pub scanning: AtomicBool,
    /// Homebrew's latest line for each upgrade under way.
    pub local_status: Mutex<HashMap<String, String>>,
    pub update: crate::update::State,
}

/// A poisoned lock only means some thread panicked; the data here stays usable.
pub fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

impl App {
    pub fn settings(&self) -> Settings {
        lock(&self.settings).clone()
    }

    pub fn wake(&self) {
        let _ = self.refresh.send(());
    }
}

/// Runs `f` on the interface thread.
pub fn on_ui(ctx: &Ctx, f: impl FnOnce(&Ctx, &MainWindow, Api) + Send + 'static) {
    let ctx = ctx.clone();
    let _ = slint::invoke_from_event_loop(move || {
        if let Some(ui) = ctx.ui.upgrade() {
            f(&ctx, &ui, ui.global::<Api>());
        }
    });
}

/// Runs `f` on its own thread and shows its error, if any.
pub fn work(ctx: &Ctx, f: impl FnOnce(&Ctx) -> Result<()> + Send + 'static) {
    let ctx = ctx.clone();
    std::thread::spawn(move || {
        if let Err(e) = f(&ctx) {
            fail(&ctx, &e);
        }
    });
}

/// Like [`work`] for the open dialog: locks its buttons, and closes it when all went well.
pub fn dialog_work(ctx: &Ctx, f: impl FnOnce(&Ctx) -> Result<()> + Send + 'static) {
    if let Some(ui) = ctx.ui.upgrade() {
        ui.global::<Api>().set_working(true);
    }
    work(ctx, move |ctx| {
        let r = f(ctx);
        let ok = r.is_ok();
        on_ui(ctx, move |_, _, api| {
            api.set_working(false);
            if ok {
                api.set_dialog(crate::Dialog::None);
            }
        });
        r
    });
}

pub fn fail(ctx: &Ctx, e: &anyhow::Error) {
    alert(
        ctx,
        Alert {
            title: msg!("操作没有完成", "That did not work", "L'opération a échoué"),
            text: format!("{e:#}"),
            ..Default::default()
        },
    );
}

/// Shows a message, after those already waiting.
pub fn alert(ctx: &Ctx, a: Alert) {
    let first = {
        let mut q = lock(&ctx.alerts);
        q.push_back(a);
        q.len() == 1
    };
    if first {
        on_ui(ctx, |ctx, _, api| show_alert(ctx, api));
    }
}

fn show_alert(ctx: &Ctx, api: Api) {
    let q = lock(&ctx.alerts);
    if let Some(a) = q.front() {
        api.set_alert_title(a.title.as_str().into());
        api.set_alert_text(a.text.as_str().into());
        api.set_alert_ok(a.ok.as_str().into());
        api.set_alert_danger(a.danger);
        api.set_alert_open(true);
    }
}

pub fn answer_alert(ctx: &Ctx, api: Api, yes: bool) {
    let a = lock(&ctx.alerts).pop_front();
    if let (true, Some(f)) = (yes, a.and_then(|a| a.action)) {
        f(ctx);
    }
    show_alert(ctx, api);
}

pub fn confirm(ctx: &Ctx, title: String, text: String, ok: String, f: impl FnOnce(&Ctx) + Send + 'static) {
    alert(
        ctx,
        Alert {
            title,
            text,
            ok,
            danger: true,
            action: Some(Box::new(f)),
        },
    );
}

pub fn toast(ctx: &Ctx, text: String) {
    on_ui(ctx, move |_, _, api| api.set_toast(text.into()));
}

/// Changes only the rows that differ, so an open menu or the keyboard focus survives.
pub fn sync<T: Clone + PartialEq + 'static>(model: ModelRc<T>, rows: Vec<T>, set: impl FnOnce(ModelRc<T>)) {
    match model.as_any().downcast_ref::<VecModel<T>>() {
        Some(m) if m.row_count() == rows.len() => {
            for (i, r) in rows.into_iter().enumerate() {
                if m.row_data(i).as_ref() != Some(&r) {
                    m.set_row_data(i, r);
                }
            }
        }
        _ => set(ModelRc::new(VecModel::from(rows))),
    }
}

pub fn strings(v: impl IntoIterator<Item = String>) -> ModelRc<slint::SharedString> {
    ModelRc::new(v.into_iter().map(Into::into).collect::<VecModel<_>>())
}

/// The model a row had, if its texts are still these: replacing it would rebuild an open menu.
pub fn keep_strings(old: Option<ModelRc<slint::SharedString>>, new: Vec<String>) -> ModelRc<slint::SharedString> {
    old.filter(|m| m.iter().map(|s| s.to_string()).eq(new.iter().cloned()))
        .unwrap_or_else(|| strings(new))
}

/// The rows of a list by name, and whether each is the one that counts most, such as the global
/// version.
pub type Listed = Vec<(SharedString, bool)>;

/// Where the chosen row of a list is after the list changed. It stays with what it showed, not
/// with the number of the row. The row that counts most is chosen at first, and once more when it
/// is found only later, unless somebody went to another one in the meantime.
pub fn follow(before: &Listed, at: i32, after: &Listed) -> i32 {
    let main = after.iter().find(|(_, main)| *main).map(|(name, _)| name.as_str());
    let shown = usize::try_from(at).ok().and_then(|at| before.get(at));
    let Some((shown, _)) = shown else {
        let first = if after.is_empty() { -1 } else { 0 };
        return main.and_then(|m| place(after, m)).unwrap_or(first);
    };
    let found = main.filter(|m| at == 0 && place(before, m).is_none());
    found
        .and_then(|m| place(after, m))
        .or_else(|| place(after, shown))
        .unwrap_or(at.min(after.len() as i32 - 1))
}

/// Where a row is, if it is there.
pub fn place(list: &Listed, name: &str) -> Option<i32> {
    list.iter().position(|(n, _)| n == name).map(|i| i as i32)
}

/// Changes the settings and saves them. They stay as they were if that fails.
pub fn change_settings(ctx: &Ctx, f: impl FnOnce(&mut Settings)) {
    if let Err(e) = try_change_settings(ctx, f) {
        fail(ctx, &e);
    }
}

/// [`change_settings`] for whoever reports the error itself.
pub fn try_change_settings(ctx: &Ctx, f: impl FnOnce(&mut Settings)) -> Result<()> {
    let mut now = lock(&ctx.settings);
    let mut new = now.clone();
    f(&mut new);
    if new != *now {
        new.save(&ctx.paths)?;
        *now = new;
    }
    Ok(())
}

/// Starts services, offering to end whatever occupies a port.
pub fn report_start_errors(ctx: &Ctx, errors: Vec<(mserver_core::Service, anyhow::Error)>) {
    let mut other = vec![];
    for (s, e) in errors {
        match e.downcast::<PortInUse>() {
            Ok(p) => {
                let text = msg!(
                    "{}\n\n结束这个程序并启动 {}？",
                    "{}\n\nEnd that program and start {}?",
                    "{}\n\nArrêter ce programme et démarrer {} ?",
                    p,
                    s.label
                );
                confirm(
                    ctx,
                    msg!("端口被占用", "The port is taken", "Port déjà utilisé"),
                    text,
                    msg!("结束并启动", "End it and start", "Arrêter et démarrer"),
                    move |ctx| {
                        crate::services::with_busy(ctx, vec![s.name.clone()], move |ctx| {
                            service::free_port(&p)?;
                            service::start(&ctx.paths, &s)
                        });
                    },
                );
            }
            Err(e) => other.push(format!("{}: {e:#}", s.label)),
        }
    }
    if !other.is_empty() {
        fail(ctx, &anyhow::anyhow!(other.join("\n\n")));
    }
}

/// Opens a file in the editor chosen in the settings, or else in MServer's own. Logs only exist
/// once something was written to them.
pub fn open_text(ctx: &Ctx, file: &std::path::Path) -> Result<()> {
    if !file.exists() {
        anyhow::bail!(msg!(
            "文件还不存在：{}",
            "The file does not exist yet: {}",
            "Le fichier n'existe pas encore : {}",
            file.display()
        ));
    }
    match ctx.settings().text_editor.as_str() {
        "" => crate::editor::open(ctx, file),
        editor => mserver_core::sys::open_text(editor, file),
    }
}

/// The interface's font and the fixed-width one.
pub fn fonts() -> (&'static str, &'static str) {
    if cfg!(windows) {
        ("Microsoft YaHei UI", "Consolas")
    } else {
        // SF Mono is only there for those who installed it.
        ("", "Menlo")
    }
}

/// Applies a changed website, unless the user prefers to do that by hand.
pub fn reload_nginx(ctx: &Ctx) -> Result<()> {
    if ctx.settings().auto_restart {
        service::reload_nginx(&ctx.paths)?;
    }
    Ok(())
}

/// Versions websites can use: installed ones and custom ones with a suitable name.
pub fn php_versions(ctx: &Ctx) -> Vec<String> {
    service::all(&ctx.paths)
        .iter()
        .filter(|s| s.kind == mserver_core::Kind::Php)
        .filter_map(|s| mserver_core::custom::php_version(&s.name))
        .collect()
}

pub fn is_visible(ctx: &Ctx) -> bool {
    ctx.visible.load(Ordering::Relaxed)
}

pub const SITE_PHP: &str = settings::SITE_PHP;

#[cfg(test)]
mod tests {
    use super::*;

    /// The one that counts most has a star.
    fn listed(v: &[&str]) -> Listed {
        v.iter()
            .map(|s| (s.trim_end_matches('*').into(), s.ends_with('*')))
            .collect()
    }

    #[test]
    fn the_first_choice_is_what_counts_most_or_the_first_row() {
        assert_eq!(follow(&listed(&[]), -1, &listed(&["a", "b"])), 0);
        assert_eq!(follow(&listed(&[]), -1, &listed(&["a", "b*"])), 1);
        assert_eq!(follow(&listed(&[]), -1, &listed(&[])), -1);
    }

    #[test]
    fn a_choice_stays_with_its_row() {
        let before = listed(&["a", "b", "c"]);
        assert_eq!(follow(&before, 1, &listed(&["x", "a", "b", "c"])), 2);
        assert_eq!(follow(&before, 2, &listed(&["c"])), 0);
        assert_eq!(follow(&before, 1, &before), 1);
        // Another one counts now, which is no reason to leave the one that is shown.
        assert_eq!(follow(&before, 1, &listed(&["a", "b", "c*"])), 1);
    }

    #[test]
    fn a_neighbour_takes_the_place_of_a_row_that_is_gone() {
        let before = listed(&["a", "b", "c"]);
        assert_eq!(follow(&before, 1, &listed(&["a", "c"])), 1);
        assert_eq!(follow(&before, 2, &listed(&["a", "b"])), 1);
        assert_eq!(follow(&before, 0, &listed(&[])), -1);
    }

    #[test]
    fn what_counts_most_is_chosen_when_it_is_found_later() {
        let before = listed(&["a", "b"]);
        assert_eq!(follow(&before, 0, &listed(&["a", "b", "base*"])), 2);
        assert_eq!(follow(&before, 0, &listed(&["a", "b", "new"])), 0);
        // Not away from what somebody went to in the meantime.
        assert_eq!(follow(&before, 1, &listed(&["a", "b", "base*"])), 1);
    }
}
