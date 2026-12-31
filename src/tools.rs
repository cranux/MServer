//! The tools page: hosts file, MySQL password, ports.

use crate::app::{self, dialog_work, fail, toast, work, Ctx};
use crate::{Api, Dialog, MainWindow, PortRow};
use mserver_core::{catalog, hosts, msg, mysql, service, sys};
use slint::ComponentHandle;
use std::path::Path;

pub fn installed_mysql(ctx: &Ctx) -> Vec<String> {
    catalog::all()
        .into_iter()
        .filter(|a| a.is_mysql() && a.installed(&ctx.paths))
        .map(|a| a.series)
        .collect()
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_hosts_open(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        match hosts::read() {
            Ok(text) => {
                api.set_hosts_text(text.into());
                api.set_working(false);
                api.set_dialog(Dialog::Hosts);
            }
            Err(e) => fail(&c, &e),
        }
    });
    let c = ctx.clone();
    api.on_hosts_save(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let mut text = ui.global::<Api>().get_hosts_text().to_string();
        if cfg!(windows) {
            text = text.replace("\r\n", "\n").replace('\n', "\r\n");
        }
        dialog_work(&c, move |ctx| {
            hosts::write(&text)?;
            toast(
                ctx,
                msg!("hosts 已保存", "The hosts file is saved", "Fichier hosts enregistré"),
            );
            Ok(())
        });
    });
    let c = ctx.clone();
    api.on_mysql_open(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        let list = installed_mysql(&c);
        if list.is_empty() {
            return app::alert(
                &c,
                app::Alert {
                    title: msg!("还没有安装 MySQL", "MySQL is not installed", "MySQL n'est pas installé"),
                    text: msg!(
                        "请先在软件页面安装 MySQL。",
                        "Install MySQL on the Software page first.",
                        "Installez d'abord MySQL depuis la page Logiciels."
                    ),
                    ..Default::default()
                },
            );
        }
        api.set_mysql_index(list.len() as i32 - 1);
        api.set_mysql_choices(app::strings(list.iter().map(|s| format!("MySQL {s}"))));
        api.set_mysql_password("".into());
        api.set_working(false);
        api.set_dialog(Dialog::Mysql);
    });
    let c = ctx.clone();
    api.on_mysql_reset(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        let (i, password) = (api.get_mysql_index() as usize, api.get_mysql_password().to_string());
        let Some(series) = installed_mysql(&c).get(i).cloned() else {
            return;
        };
        if api.get_working() || password.is_empty() {
            return;
        }
        dialog_work(&c, move |ctx| {
            let r = mysql::reset_password(&ctx.paths, &series, &password);
            ctx.wake();
            r?;
            toast(
                ctx,
                msg!("密码已修改", "The password is changed", "Mot de passe modifié"),
            );
            Ok(())
        });
    });
    let c = ctx.clone();
    api.on_ports_reload(move || ports(&c));
    let c = ctx.clone();
    api.on_port_folder(move |path| {
        work(&c, move |_| {
            sys::open(Path::new(path.as_str()).parent().unwrap_or(Path::new("/")))
        })
    });
    let c = ctx.clone();
    api.on_port_kill(move |pid| {
        let Ok(pid) = pid.parse::<u32>() else { return };
        let program = sys::path_of(pid).map(|p| p.display().to_string()).unwrap_or_default();
        let text = msg!(
            "强制结束这个程序？未保存的数据会丢失。\n\n{}（PID {}）",
            "End this program by force? Unsaved data is lost.\n\n{} (PID {})",
            "Forcer l'arrêt de ce programme ? Les données non enregistrées sont perdues.\n\n{} (PID {})",
            program,
            pid
        );
        let ok = msg!("强制结束", "End it", "Arrêter");
        app::confirm(&c, ok.clone(), text, ok, move |ctx| {
            // The number may meanwhile belong to another program.
            if sys::path_of(pid).map(|p| p.display().to_string()).unwrap_or_default() != program {
                return ports(ctx);
            }
            work(ctx, move |ctx| {
                let r = service::kill(pid);
                std::thread::sleep(std::time::Duration::from_millis(300));
                ctx.wake();
                app::on_ui(ctx, |ctx, _, _| ports(ctx));
                r
            });
        });
    });
}

fn ports(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let search = api.get_port_search().trim().to_lowercase();
    let mut list = sys::listeners();
    list.sort_by(|a, b| (a.port, a.pid, &a.addr).cmp(&(b.port, b.pid, &b.addr)));
    // The same program on IPv4 and IPv6 is one line.
    list.dedup_by(|b, a| {
        let same = a.port == b.port && a.pid == b.pid;
        if same && a.addr != b.addr && !a.addr.contains(&b.addr) {
            a.addr = format!("{}, {}", a.addr, b.addr);
        }
        same
    });
    let mut paths = std::collections::HashMap::new();
    let rows: Vec<PortRow> = list
        .into_iter()
        .map(|l| {
            let path = paths
                .entry(l.pid)
                .or_insert_with(|| sys::path_of(l.pid).map(|p| p.display().to_string()).unwrap_or_default());
            PortRow {
                pid: l.pid.to_string().into(),
                address: l.addr.into(),
                port: l.port.to_string().into(),
                program: Path::new(path.as_str())
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default()
                    .into(),
                path: path.as_str().into(),
            }
        })
        .filter(|r| {
            search.is_empty()
                || r.port.starts_with(&search)
                || r.pid == search.as_str()
                || r.path.to_lowercase().contains(&search)
        })
        .collect();
    app::sync(api.get_ports(), rows, |m| api.set_ports(m));
}

#[cfg(test)]
mod tests {
    use crate::frame::tests::{click, window, Said};
    use crate::{Api, Dialog};
    use slint::ComponentHandle;

    #[test]
    fn every_row_has_its_button() {
        let (win, ui) = window();
        let api = ui.global::<Api>();
        api.set_page(4);
        let said = Said::default();
        let s = said.clone();
        api.on_hosts_open(move || s.say("hosts".into()));
        let s = said.clone();
        api.on_mysql_open(move || s.say("mysql".into()));
        let s = said.clone();
        api.on_ports_reload(move || s.say("ports".into()));
        for row in 0..3 {
            click(&win, 960.0, 104.0 + 72.0 * row as f32);
        }
        assert_eq!(said.take(), ["hosts", "mysql", "ports"]);
        assert_eq!(api.get_dialog(), Dialog::Ports);
    }
}
