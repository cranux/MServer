//! The websites page and its dialogs.

use crate::app::{self, dialog_work, lock, work, Ctx};
use crate::{Api, Dialog, MainWindow, SiteForm, SiteRow};
use anyhow::{Context, Result};
use mserver_core::nginx::{self, Site, Ssl};
use mserver_core::{hosts, msg, service, sys};
use slint::ComponentHandle;
use std::path::PathBuf;
use std::sync::Mutex;

/// The folder suggested for a new website; replaced only while the user has not chosen one.
static SUGGESTED: Mutex<String> = Mutex::new(String::new());

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    let c = ctx.clone();
    api.on_sites_reload(move || reload(&c));
    let c = ctx.clone();
    api.on_site_new(move || create(&c));
    let c = ctx.clone();
    api.on_site_open(move |conf| {
        if let Err(e) = edit(&c, &conf) {
            app::fail(&c, &e);
        }
    });
    let c = ctx.clone();
    api.on_site_action(move |conf, i| action(&c, conf.to_string(), i));
    let c = ctx.clone();
    api.on_site_save(move || save(&c));
    let c = ctx.clone();
    api.on_site_name_edited(move || {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        let mut form = api.get_site();
        let mut auto = lock(&SUGGESTED);
        if form.conf.is_empty() && form.root == auto.as_str() {
            *auto = folder(&c, &form.name);
            form.root = auto.as_str().into();
            api.set_site(form);
        }
    });
    let c = ctx.clone();
    api.on_rewrite_template(move |i| {
        let Some(ui) = c.ui.upgrade() else { return };
        let api = ui.global::<Api>();
        if let Some((_, text)) = nginx::rewrite_templates(&c.paths).get(i as usize) {
            let mut form = api.get_site();
            form.rewrite = text.into();
            api.set_site(form);
        }
    });
    let c = ctx.clone();
    api.on_pick_site_root(move || {
        crate::pick_folder(&c, |api, path| {
            let mut form = api.get_site();
            form.root = path.into();
            api.set_site(form);
        })
    });
    let c = ctx.clone();
    api.on_pick_cert(move || {
        crate::pick_file(&c, &[], |api, path| {
            let mut form = api.get_site();
            form.cert = path.into();
            api.set_site(form);
        })
    });
    let c = ctx.clone();
    api.on_pick_key(move || {
        crate::pick_file(&c, &[], |api, path| {
            let mut form = api.get_site();
            form.key = path.into();
            api.set_site(form);
        })
    });
}

pub fn folder(ctx: &Ctx, name: &str) -> String {
    let dir = ctx.settings().website_dir(&ctx.paths);
    mserver_core::paths::slash(dir.join(name.trim()))
}

pub fn reload(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let all = nginx::sites(&ctx.paths);
    let search = api.get_site_search().trim().to_lowercase();
    api.set_site_total(all.len() as i32);
    let rows: Vec<SiteRow> = all
        .into_iter()
        .filter(|s| {
            search.is_empty()
                || s.port.to_string() == search
                || [&s.name, &s.aliases, &s.note]
                    .iter()
                    .any(|t| t.to_lowercase().contains(&search))
        })
        .map(|s| SiteRow {
            ssl: nginx::ssl(&ctx.paths, &s.conf).is_ok_and(|x| x.enabled),
            conf: s.conf.into(),
            name: s.name.into(),
            aliases: s.aliases.into(),
            port: s.port.to_string().into(),
            php: s.php.into(),
            note: s.note.into(),
        })
        .collect();
    app::sync(api.get_sites(), rows, |m| api.set_sites(m));
}

/// Labels of the "More" menu, in the order `action` expects. It counts them from 1, as opening the
/// website is number 0.
pub fn menu() -> Vec<String> {
    vec![
        msg!("打开网站目录", "Open website folder", "Ouvrir le dossier du site"),
        msg!("Nginx 配置文件", "Nginx configuration", "Configuration Nginx"),
        msg!("URL 重写配置文件", "Rewrite rules file", "Fichier de réécriture"),
        msg!("访问日志", "Access log", "Journal d'accès"),
        msg!("错误日志", "Error log", "Journal d'erreurs"),
    ]
}

/// Removes a website's configuration, applies that, and frees its domains in the hosts file.
pub fn delete_site(ctx: &Ctx, conf: &str) -> Result<()> {
    let site = nginx::site(&ctx.paths, conf)?;
    nginx::remove(&ctx.paths, conf)?;
    app::on_ui(ctx, |ctx, _, _| reload(ctx));
    app::reload_nginx(ctx)?;
    if site.sync_hosts {
        hosts::sync(&[], &nginx::unused(&ctx.paths, &site.domains()))?;
    }
    Ok(())
}

/// Where a browser finds the website.
pub fn url(site: &Site, ssl: &Ssl) -> String {
    let (scheme, port, usual) = match ssl.enabled && ssl.force {
        true => ("https", ssl.port, 443),
        false => ("http", site.port, 80),
    };
    let port = if port == usual {
        String::new()
    } else {
        format!(":{port}")
    };
    format!("{scheme}://{}{port}/", site.name)
}

/// What comes after the last entry of `menu`.
const DELETE: i32 = 6;

fn action(ctx: &Ctx, conf: String, i: i32) {
    if i == DELETE {
        let text = msg!(
            "删除网站 {}？网站目录里的文件会保留。",
            "Delete the website {}? The files in its folder stay.",
            "Supprimer le site {} ? Les fichiers de son dossier sont conservés.",
            conf
        );
        let ok = msg!("删除", "Delete", "Supprimer");
        return app::confirm(ctx, ok.clone(), text, ok, move |ctx| {
            work(ctx, move |ctx| delete_site(ctx, &conf));
        });
    }
    work(ctx, move |ctx| {
        let p = &ctx.paths;
        let site = nginx::site(p, &conf)?;
        let text = |f: PathBuf| app::open_text(ctx, &f);
        match i {
            0 => sys::open(url(&site, &nginx::ssl(p, &conf)?)),
            1 => sys::open(&site.root),
            2 => text(nginx::conf_path(p, &conf)),
            3 => text(nginx::rewrite_path(p, &conf)),
            4 => text(nginx::access_log(p, &conf)),
            _ => text(nginx::error_log(p, &conf)),
        }
    });
}

/// The PHP versions to choose from; the first entry is a site without PHP.
fn choices(ctx: &Ctx, api: &Api, current: &str) -> Vec<String> {
    let mut v = vec![String::new()];
    v.extend(app::php_versions(ctx));
    // A version that was uninstalled must not silently turn into another one.
    if !v.iter().any(|x| x == current) {
        v.push(current.into());
    }
    api.set_php_choices(app::strings(v.iter().map(|x| {
        if x.is_empty() {
            msg!("静态", "Static", "Statique")
        } else {
            x.clone()
        }
    })));
    v
}

fn create(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    if !ctx.paths.vhosts().is_dir() {
        return app::alert(
            ctx,
            app::Alert {
                title: msg!("还没有安装 Nginx", "Nginx is not installed", "Nginx n'est pas installé"),
                text: msg!(
                    "请先在软件页面安装 Nginx，再添加网站。",
                    "Install Nginx on the Software page before adding a website.",
                    "Installez Nginx depuis la page Logiciels avant d'ajouter un site."
                ),
                ..Default::default()
            },
        );
    }
    let versions = choices(ctx, &api, "");
    let root = folder(ctx, "");
    *lock(&SUGGESTED) = root.clone();
    api.set_site(SiteForm {
        port: nginx::DEFAULT_HTTP_PORT.to_string().into(),
        root: root.into(),
        // The newest version is the best guess.
        php: versions.len() as i32 - 1,
        sync_hosts: true,
        ..Default::default()
    });
    api.set_working(false);
    api.set_dialog(Dialog::SiteAdd);
}

fn edit(ctx: &Ctx, conf: &str) -> Result<()> {
    let ui = ctx.ui.upgrade().context("window")?;
    let api = ui.global::<Api>();
    let site = nginx::site(&ctx.paths, conf)?;
    let ssl = nginx::ssl(&ctx.paths, conf)?;
    let versions = choices(ctx, &api, &site.php);
    api.set_rewrite_names(app::strings(
        nginx::rewrite_templates(&ctx.paths).into_iter().map(|t| t.0),
    ));
    api.set_site(SiteForm {
        conf: site.conf.into(),
        name: site.name.into(),
        aliases: site.aliases.into(),
        port: site.port.to_string().into(),
        root: site.root.into(),
        php: versions.iter().position(|v| *v == site.php).unwrap_or(0) as i32,
        sync_hosts: site.sync_hosts,
        note: site.note.into(),
        rewrite: nginx::rewrite(&ctx.paths, conf).into(),
        ssl: ssl.enabled,
        ssl_port: ssl.port.to_string().into(),
        cert: ssl.cert.into(),
        key: ssl.key.into(),
        force: ssl.force,
    });
    api.set_working(false);
    api.set_dialog(Dialog::SiteEdit);
    Ok(())
}

pub fn port(text: &str) -> Result<u16> {
    text.trim()
        .parse()
        .ok()
        .filter(|p| *p != 0)
        .with_context(|| msg!("端口无效：{}", "Invalid port: {}", "Port invalide : {}", text))
}

/// A website to save: a new one has no `conf` yet. Rewrite rules and HTTPS that are `None` stay
/// as they are.
pub struct SiteInput {
    pub site: Site,
    pub rewrite: Option<String>,
    pub ssl: Option<Ssl>,
}

fn save(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let form = ui.global::<Api>().get_site();
    let mut versions = vec![String::new()];
    versions.extend(app::php_versions(ctx));
    dialog_work(ctx, move |ctx| {
        let old = match form.conf.as_str() {
            "" => None,
            conf => Some(nginx::site(&ctx.paths, conf)?),
        };
        let php = match versions.get(form.php as usize) {
            Some(v) => v.clone(),
            None => old.as_ref().map(|o| o.php.clone()).unwrap_or_default(),
        };
        let site = Site {
            conf: form.conf.to_string(),
            name: form.name.trim().into(),
            aliases: form.aliases.split_whitespace().collect::<Vec<_>>().join(" "),
            port: port(&form.port)?,
            root: form.root.trim().into(),
            php,
            sync_hosts: form.sync_hosts,
            note: form.note.trim().into(),
        };
        // A new one is added with neither.
        let (rewrite, ssl) = match old {
            None => (None, None),
            Some(_) => {
                let ssl = Ssl {
                    enabled: form.ssl,
                    port: if form.ssl {
                        port(&form.ssl_port)?
                    } else {
                        nginx::DEFAULT_HTTPS_PORT
                    },
                    cert: form.cert.trim().into(),
                    key: form.key.trim().into(),
                    force: form.force,
                };
                (Some(form.rewrite.to_string()), Some(ssl))
            }
        };
        // The window has told about a PHP that does not start.
        save_site(ctx, SiteInput { site, rewrite, ssl })?;
        Ok(())
    });
}

/// Adds or changes a website, applies it, and keeps the hosts file in step. Also returns why the
/// PHP it needs did not start, if so; the website is saved all the same.
pub fn save_site(ctx: &Ctx, input: SiteInput) -> Result<(Site, Option<String>)> {
    let p = &ctx.paths;
    let SiteInput { mut site, rewrite, ssl } = input;
    let old = match site.conf.as_str() {
        "" => None,
        conf => Some(nginx::site(p, conf)?),
    };
    match &old {
        None => site = nginx::add(p, &site)?,
        Some(old) if site != *old => nginx::update(p, &site)?,
        Some(_) => {}
    }
    if let Some(text) = rewrite.filter(|t| *t != nginx::rewrite(p, &site.conf)) {
        nginx::set_rewrite(p, &site.conf, &text)?;
    }
    if let Some(ssl) = ssl {
        let now = nginx::ssl(p, &site.conf)?;
        if ssl != now && (ssl.enabled || now.enabled) {
            nginx::set_ssl(p, &site.conf, &ssl)?;
        }
    }
    app::on_ui(ctx, |ctx, _, _| reload(ctx));
    app::reload_nginx(ctx)?;
    let php_error = start_php(ctx, &site.php);

    let before = old.filter(|o| o.sync_hosts).map(|o| o.domains()).unwrap_or_default();
    let after = if site.sync_hosts { site.domains() } else { vec![] };
    let gone: Vec<String> = before.iter().filter(|d| !after.contains(d)).cloned().collect();
    let new: Vec<String> = after.into_iter().filter(|d| !before.contains(d)).collect();
    let gone = nginx::unused(p, &gone);
    if !new.is_empty() || !gone.is_empty() {
        hosts::sync(&new, &gone).with_context(|| {
            msg!(
                "网站已保存，但 hosts 没有更新",
                "The website is saved, but the hosts file was not updated",
                "Le site est enregistré, mais le fichier hosts n'a pas été mis à jour"
            )
        })?;
    }
    Ok((site, php_error))
}

/// A site that moves to a version nobody used before needs that PHP while Nginx runs. Returns why
/// it did not start.
fn start_php(ctx: &Ctx, version: &str) -> Option<String> {
    let running = |name: &str| service::find(&ctx.paths, name).is_some_and(|s| service::pid(&s).is_some());
    if version.is_empty() || !ctx.settings().auto_restart || !running("Nginx") {
        return None;
    }
    let php = service::all(&ctx.paths)
        .into_iter()
        .find(|s| s.name.eq_ignore_ascii_case(&format!("PHP-{version}")));
    let php = php.filter(|s| service::pid(s).is_none())?;
    let error = Mutex::new(None);
    crate::services::each(ctx, &[php], |s| {
        service::start(&ctx.paths, s).inspect_err(|e| *lock(&error) = Some(format!("{e:#}")))
    });
    error.into_inner().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use crate::frame::tests::{choose, press, ring, rows, tab, window, Said};
    use crate::{app, Api, SiteRow};
    use slint::platform::Key;
    use slint::ComponentHandle;

    #[test]
    fn a_card_opens_edits_and_deletes_its_website() {
        let (win, ui) = window();
        let api = ui.global::<Api>();
        let site = |name: &str| SiteRow {
            conf: name.into(),
            name: name.into(),
            ..Default::default()
        };
        api.set_sites(rows([site("a.test"), site("b.test")]));
        api.set_site_total(2);
        api.set_site_menu(app::strings(super::menu()));
        api.set_page(1);
        let said = Said::default();
        let s = said.clone();
        api.on_site_action(move |conf, i| s.say(format!("{i} {conf}")));
        let s = said.clone();
        api.on_site_open(move |conf| s.say(format!("edit {conf}")));

        ring(&win);
        press(&win, Key::RightArrow);
        press(&win, " ");
        assert_eq!(said.take(), ["0 b.test"], "the browser");
        tab(&win, 1);
        assert_eq!(said.take(), ["0 b.test"]);
        tab(&win, 1);
        assert_eq!(said.take(), ["edit b.test"]);
        tab(&win, 1);
        choose(&win, 1);
        assert_eq!(said.take(), ["1 b.test"], "its folder");
        // The last one, below a line.
        press(&win, " ");
        choose(&win, super::menu().len() + 1);
        assert_eq!(said.take(), [format!("{} b.test", super::DELETE)]);
    }
}
