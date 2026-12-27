//! Updating MServer itself, on the About page.

use crate::app::{lock, on_ui, work, Ctx};
use crate::store::describe;
use crate::{winservice, Api, MainWindow, UpdateStage};
use anyhow::{bail, Context, Result};
use mserver_core::install::Step;
use mserver_core::net::Transfer;
use mserver_core::update::{self, Release};
use mserver_core::{msg, sys};
use slint::ComponentHandle;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

#[derive(Default)]
pub struct State {
    found: Mutex<Option<Release>>,
    file: Mutex<Option<PathBuf>>,
    cancel: AtomicBool,
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_update_check(move || check(&c));
    let c = ctx.clone();
    api.on_update_download(move || download(&c));
    let c = ctx.clone();
    api.on_update_cancel(move || c.update.cancel.store(true, Ordering::Relaxed));
    let c = ctx.clone();
    api.on_update_install(move || crate::editor::leave(&c, install));
    let c = ctx.clone();
    api.on_update_page(move || {
        work(&c, |ctx| {
            let page = lock(&ctx.update.found).as_ref().map(|r| r.page.clone());
            sys::open(page.as_deref().unwrap_or(update::PAGE))
        })
    });
    work(ctx, |ctx| {
        update::clean(&ctx.paths);
        Ok(())
    });
}

fn stage(ctx: &Ctx, stage: UpdateStage) {
    on_ui(ctx, move |_, _, api| api.set_update_stage(stage));
}

fn check(ctx: &Ctx) {
    stage(ctx, UpdateStage::Checking);
    work(ctx, |ctx| {
        let found = update::check(env!("CARGO_PKG_VERSION")).inspect_err(|_| stage(ctx, UpdateStage::Unknown))?;
        let Some(release) = found else {
            stage(ctx, UpdateStage::Latest);
            return Ok(());
        };
        let version = release.version.clone();
        *lock(&ctx.update.found) = Some(release);
        on_ui(ctx, move |_, _, api| api.set_update_version(version.into()));
        stage(ctx, UpdateStage::Found);
        Ok(())
    });
}

fn download(ctx: &Ctx) {
    let Some(release) = lock(&ctx.update.found).clone() else {
        return;
    };
    ctx.update.cancel.store(false, Ordering::Relaxed);
    show(ctx, Transfer::default());
    stage(ctx, UpdateStage::Downloading);
    work(ctx, move |ctx| {
        let cancel = &ctx.update.cancel;
        match update::download(&ctx.paths, &release, cancel, &|t| show(ctx, t)) {
            Ok(file) => {
                *lock(&ctx.update.file) = Some(file);
                stage(ctx, UpdateStage::Ready);
            }
            Err(e) => {
                stage(ctx, UpdateStage::Found);
                if !cancel.load(Ordering::Relaxed) {
                    return Err(e);
                }
            }
        }
        Ok(())
    });
}

fn show(ctx: &Ctx, t: Transfer) {
    let (text, progress, _) = describe(Step::Downloading(t));
    on_ui(ctx, move |_, _, api| {
        api.set_update_text(text.into());
        api.set_update_progress(progress);
    });
}

fn install(ctx: &Ctx) {
    stage(ctx, UpdateStage::Installing);
    work(ctx, |ctx| {
        let r = start(ctx);
        if r.is_err() {
            stage(ctx, UpdateStage::Ready);
        }
        r
    });
}

/// Hands over to the new version and ends this one. The servers keep running.
fn start(ctx: &Ctx) -> Result<()> {
    if !lock(&ctx.jobs).is_empty() || !lock(&ctx.busy).is_empty() {
        bail!(msg!(
            "还有安装或其他操作正在进行，请等它完成后再更新 MServer",
            "Something is still being installed or changed; update MServer once that is done",
            "Une opération est encore en cours ; mettez MServer à jour quand elle sera terminée"
        ));
    }
    if winservice::state() == winservice::State::Running {
        bail!(msg!(
            "MServer 的 Windows 服务正在运行。请先在“设置”里停止它，再更新",
            "The MServer Windows service is running. Stop it in the settings, then update",
            "Le service Windows de MServer est actif. Arrêtez-le dans les réglages, puis mettez à jour"
        ));
    }
    let file = lock(&ctx.update.file).clone().context("no file")?;
    match update::install(&ctx.paths, &file) {
        Ok(()) => {
            on_ui(ctx, |_, _, _| {
                let _ = slint::quit_event_loop();
            });
            Ok(())
        }
        Err(e) if cfg!(target_os = "macos") => {
            sys::open(&file)?;
            Err(e.context(msg!(
                "没能自动替换 MServer。新版本的磁盘映像已经打开：请退出 MServer，再把里面的 MServer 拖进“应用程序”",
                "MServer could not be replaced. The disk image with the new version is open: exit MServer, then drag the new one to Applications",
                "MServer n'a pas pu être remplacé. L'image disque de la nouvelle version est ouverte : quittez MServer, puis glissez le nouveau dans Applications"
            )))
        }
        Err(e) => Err(e),
    }
}
