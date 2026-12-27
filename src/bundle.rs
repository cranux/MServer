//! Keeps a single MServer in Applications: installs it when it is opened from its disk image, and
//! clears away older copies and the disk image.

use crate::app::{toast, work, Ctx};
use crate::{prefs, single};
use anyhow::{Context, Result};
use mserver_core::{bundle, i18n, msg, Paths, Settings};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};

/// Whether the window clears up once it is open.
static TIDY: AtomicBool = AtomicBool::new(false);

/// Before the window opens. `true` if another copy takes over and this one has to end.
///
/// After a question this copy never goes on to open its own window: a dialog may have started the
/// application already, and winit waits for that.
pub fn settle(paths: &Paths, restarted: bool) -> Result<bool> {
    TIDY.store(true, Ordering::Relaxed);
    let Some(here) = bundle::here() else {
        return Ok(false);
    };
    let target = here.target();
    if target.is_none() && here.older().is_empty() {
        return Ok(false);
    }
    if let Ok(settings) = Settings::load(paths) {
        i18n::set(prefs::language(&settings));
    }
    let version = &here.bundle.version;
    let mut asked = false;
    if let Some(newer) = here.newer() {
        let text = msg!(
            "“应用程序”里的 MServer 是更新的版本 {}。仍要换成 {} 吗？",
            "The MServer in Applications is newer: {}. Replace it with {} anyway?",
            "Le MServer dans Applications est plus récent : {}. Le remplacer quand même par {} ?",
            newer.version,
            version
        );
        let open = msg!("打开 {}", "Open {}", "Ouvrir {}", newer.version);
        if !ask(
            text,
            msg!("换成 {}", "Replace with {}", "Remplacer par {}", version),
            open,
        ) {
            // Comes forward if it is open already.
            mserver_core::sys::open(&newer.path)?;
            return Ok(true);
        }
        asked = true;
    }
    let others = bundle::others();
    if restarted {
        // The one before this is about to end by itself.
        if !bundle::ended(&others) {
            return Ok(asked);
        }
    } else if !others.is_empty() {
        let text = msg!(
            "MServer 正在运行。要退出它，换成 {} 吗？\n\n正在运行的 Nginx、MySQL 等服务不受影响。没有保存的编辑和正在进行的安装会丢失。",
            "MServer is open. Exit it and use {} instead?\n\nNginx, MySQL and other servers keep running. Edits that are not saved and installations under way are lost.",
            "MServer est ouvert. Le quitter et utiliser {} à la place ?\n\nNginx, MySQL et les autres serveurs continuent. Les modifications non enregistrées et les installations en cours seront perdues.",
            version
        );
        if !ask(
            text,
            msg!("退出并替换", "Exit and Replace", "Quitter et remplacer"),
            msg!("取消", "Cancel", "Annuler"),
        ) {
            // Shows the window of the one that is open.
            drop(single::Instance::acquire(paths.root(), false, true));
            return Ok(true);
        }
        bundle::quit(&others)?;
        asked = true;
    }
    let installed: Option<Result<PathBuf>> = target.map(|to| here.install(&to).map(|()| to));
    let next = match installed {
        Some(Ok(to)) => to,
        Some(Err(e)) if here.on_image() => {
            return Err(e.context(msg!(
                "没能把 MServer 装进“应用程序”。请把磁盘映像里的 MServer 拖进“应用程序”，出现提示时选择“替换”",
                "MServer could not be installed. Drag it from the disk image to Applications, and choose Replace if asked",
                "MServer n'a pas pu être installé. Glissez-le de l'image disque dans Applications, et choisissez Remplacer si on vous le demande"
            )))
        }
        // One icon too many is no reason not to open.
        _ if asked => here.bundle.path.clone(),
        _ => return Ok(false),
    };
    bundle::open(&next, paths.root()).with_context(|| next.display().to_string())?;
    Ok(true)
}

fn ask(text: String, yes: String, no: String) -> bool {
    let answer = rfd::MessageDialog::new()
        .set_title("MServer")
        .set_description(text)
        .set_buttons(rfd::MessageButtons::OkCancelCustom(yes.clone(), no))
        .show();
    answer == rfd::MessageDialogResult::Custom(yes)
}

/// Clears away the older copies and the disk image, once the window is open.
pub fn tidy(ctx: &Ctx) {
    if !TIDY.load(Ordering::Relaxed) {
        return;
    }
    work(ctx, |ctx| {
        let Some(here) = bundle::here() else {
            return Ok(());
        };
        let mut done = vec![];
        for old in here.older() {
            let name = old.path.file_name().unwrap_or_default().to_string_lossy();
            done.push(match bundle::trash(&old.path) {
                Ok(()) => msg!(
                    "旧的 {} 已移到废纸篓",
                    "The old {} is in the Trash",
                    "L'ancien {} est dans la corbeille",
                    name
                ),
                Err(_) => msg!(
                    "请自己删除旧的 {}",
                    "Please delete the old {} yourself",
                    "Supprimez vous-même l'ancien {}",
                    name
                ),
            });
        }
        match here.eject() {
            Ok(true) => done.push(msg!(
                "磁盘映像已推出",
                "The disk image is ejected",
                "L'image disque est éjectée"
            )),
            Ok(false) => {}
            Err(_) => done.push(msg!(
                "请自己推出 MServer 的磁盘映像",
                "Please eject the MServer disk image yourself",
                "Éjectez vous-même l'image disque de MServer"
            )),
        }
        if !done.is_empty() {
            toast(ctx, done.join(" · "));
        }
        Ok(())
    });
}
