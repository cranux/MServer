//! The page for programs the user adds.

use crate::app::{self, dialog_work, fail, work, Ctx};
use crate::{Api, CustomForm, CustomRow, Dialog, MainWindow};
use anyhow::Context;
use mserver_core::custom::{self, Custom};
use mserver_core::{msg, mysql, sys, Kind};
use slint::ComponentHandle;

const KINDS: [Kind; 3] = [Kind::Server, Kind::Php, Kind::Tool];

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_custom_new(move || open(&c, CustomForm::default()));
    let c = ctx.clone();
    api.on_custom_edit(move |name| match find(&c, &name) {
        Ok(item) => open(&c, form(&item)),
        Err(e) => fail(&c, &e),
    });
    let c = ctx.clone();
    api.on_custom_open(move |name| work(&c, move |ctx| sys::open(find(ctx, &name)?.exe)));
    let c = ctx.clone();
    api.on_custom_delete(move |name| {
        let ok = msg!("移除", "Remove", "Retirer");
        let text = msg!(
            "从列表移除 {}？程序本身不会被删除，也不会停止。",
            "Remove {} from the list? The program itself is neither deleted nor stopped.",
            "Retirer {} de la liste ? Le programme n'est ni supprimé ni arrêté.",
            name
        );
        app::confirm(&c, ok.clone(), text, ok, move |ctx| {
            if let Err(e) = custom::remove(&ctx.paths, &name) {
                fail(ctx, &e);
            }
            changed(ctx);
        });
    });
    let c = ctx.clone();
    api.on_custom_template(move |i| {
        if let Some(ui) = c.ui.upgrade() {
            ui.global::<Api>().set_custom(template(i));
        }
    });
    let c = ctx.clone();
    api.on_custom_pick(move |field| {
        crate::pick_file(&c, &[], move |api, path| {
            let mut f = api.get_custom();
            match field {
                0 => f.exe = path.into(),
                1 => f.control = path.into(),
                _ => f.conf = path.into(),
            }
            api.set_custom(f);
        })
    });
    let c = ctx.clone();
    api.on_custom_save(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let f = ui.global::<Api>().get_custom();
        dialog_work(&c, move |ctx| {
            let item = Custom {
                name: f.name.trim().into(),
                label: f.label.trim().into(),
                kind: KINDS[(f.kind.max(0) as usize).min(2)],
                exe: f.exe.trim().into(),
                control: f.control.trim().into(),
                start_args: f.start_args.trim().into(),
                stop_args: f.stop_args.trim().into(),
                port: match f.port.trim() {
                    "" | "0" => 0,
                    p => crate::sites::port(p)?,
                },
                conf: f.conf.trim().into(),
                desc: f.desc.trim().into(),
            };
            custom::put(&ctx.paths, (!f.old.is_empty()).then_some(f.old.as_str()), &item)?;
            app::on_ui(ctx, |ctx, _, _| changed(ctx));
            Ok(())
        });
    });
}

fn find(ctx: &Ctx, name: &str) -> anyhow::Result<Custom> {
    custom::load(&ctx.paths)?
        .into_iter()
        .find(|c| c.name == name)
        .with_context(|| name.to_string())
}

pub fn changed(ctx: &Ctx) {
    reload(ctx);
    ctx.wake();
    crate::prefs::show(ctx);
}

pub fn reload(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let list = custom::load(&ctx.paths).unwrap_or_else(|e| {
        fail(ctx, &e);
        vec![]
    });
    let rows: Vec<CustomRow> = list
        .into_iter()
        .map(|c| CustomRow {
            label: if c.label.is_empty() {
                c.name.as_str()
            } else {
                c.label.as_str()
            }
            .into(),
            kind: KINDS.iter().position(|k| *k == c.kind).unwrap_or(0) as i32,
            name: c.name.into(),
            exe: c.exe.into(),
            desc: c.desc.into(),
        })
        .collect();
    app::sync(api.get_customs(), rows, |m| api.set_customs(m));
}

fn open(ctx: &Ctx, f: CustomForm) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    api.set_custom(f);
    api.set_working(false);
    api.set_dialog(Dialog::Custom);
}

fn form(c: &Custom) -> CustomForm {
    CustomForm {
        old: c.name.as_str().into(),
        name: c.name.as_str().into(),
        label: c.label.as_str().into(),
        kind: KINDS.iter().position(|k| *k == c.kind).unwrap_or(0) as i32,
        exe: c.exe.as_str().into(),
        control: c.control.as_str().into(),
        start_args: c.start_args.as_str().into(),
        stop_args: c.stop_args.as_str().into(),
        port: if c.port == 0 { String::new() } else { c.port.to_string() }.into(),
        conf: c.conf.as_str().into(),
        desc: c.desc.as_str().into(),
    }
}

/// Starting points; the paths are examples to replace.
fn template(i: i32) -> CustomForm {
    let (dir, exe) = if cfg!(windows) {
        ("C:\\".to_string(), ".exe")
    } else {
        // Where Homebrew is: `/opt/homebrew` or `/usr/local`.
        (format!("{}/", sys::brew_prefix().display()), "")
    };
    let sep = if cfg!(windows) { "\\" } else { "/" };
    let path = |parts: &[&str]| format!("{dir}{}", parts.join(sep));
    let program = |parts: &[&str]| format!("{}{exe}", path(parts));
    match i {
        0 if cfg!(windows) => CustomForm {
            name: "PHP-8.4-test".into(),
            kind: 1,
            exe: program(&["php-8.4-test", "php-cgi"]).into(),
            start_args: format!("-c \"{}\" -b 127.0.0.1:9184", path(&["php-8.4-test", "php.ini"])).into(),
            port: "9184".into(),
            conf: path(&["php-8.4-test", "php.ini"]).into(),
            ..Default::default()
        },
        0 => CustomForm {
            name: "PHP-8.4-test".into(),
            kind: 1,
            exe: path(&["php-8.4-test", "sbin", "php-fpm"]).into(),
            start_args: format!("-F -y \"{}\"", path(&["php-8.4-test", "etc", "php-fpm.conf"])).into(),
            port: "9184".into(),
            conf: path(&["php-8.4-test", "etc", "php-fpm.conf"]).into(),
            ..Default::default()
        },
        1 => CustomForm {
            name: "MySQL-test".into(),
            exe: program(&["mysql-test", "bin", "mysqld"]).into(),
            start_args: format!("--defaults-file=\"{}\"", path(&["mysql-test", mysql::CONF_NAME])).into(),
            port: "3307".into(),
            conf: path(&["mysql-test", mysql::CONF_NAME]).into(),
            ..Default::default()
        },
        2 => CustomForm {
            name: "PostgreSQL".into(),
            exe: program(&["pgsql", "bin", "postgres"]).into(),
            control: program(&["pgsql", "bin", "pg_ctl"]).into(),
            start_args: format!("start -D \"{}\"", path(&["pgsql", "data"])).into(),
            stop_args: format!("stop -D \"{}\"", path(&["pgsql", "data"])).into(),
            port: "5432".into(),
            conf: path(&["pgsql", "data", "postgresql.conf"]).into(),
            ..Default::default()
        },
        _ => CustomForm {
            name: "Node".into(),
            exe: if cfg!(windows) {
                "C:\\Program Files\\nodejs\\node.exe".into()
            } else {
                path(&["bin", "node"]).into()
            },
            start_args: format!("\"{}\"", path(&["app", "server.js"])).into(),
            port: "3000".into(),
            ..Default::default()
        },
    }
}

#[cfg(test)]
mod tests {
    use crate::frame::tests::{choose, press, ring, rows, tab, window, Said};
    use crate::{Api, CustomRow};
    use slint::platform::Key;
    use slint::ComponentHandle;

    #[test]
    fn a_card_opens_a_tool_and_edits_the_rest() {
        let (win, ui) = window();
        let api = ui.global::<Api>();
        let row = |name: &str, kind| CustomRow {
            name: name.into(),
            label: name.into(),
            kind,
            ..Default::default()
        };
        api.set_customs(rows([row("server", 0), row("tool", 2)]));
        api.set_page(3);
        let said = Said::default();
        let s = said.clone();
        api.on_custom_open(move |name| s.say(format!("open {name}")));
        let s = said.clone();
        api.on_custom_edit(move |name| s.say(format!("edit {name}")));
        let s = said.clone();
        api.on_custom_delete(move |name| s.say(format!("remove {name}")));

        ring(&win);
        press(&win, " ");
        press(&win, Key::RightArrow);
        press(&win, " ");
        assert_eq!(said.take(), ["edit server", "open tool"]);
        tab(&win, 2);
        tab(&win, 1);
        choose(&win, 1);
        assert_eq!(said.take(), ["edit tool", "remove tool"]);
    }
}
