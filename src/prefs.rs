//! The settings page.

use crate::app::{self, change_settings, dialog_work, fail, on_ui, work, Ctx, SITE_PHP};
use crate::{look, winservice, Api, Choice, MainWindow, Prefs, Theme};
use mserver_core::{envvar, i18n, install, msg, mysql, paths, service, sys, Kind, Settings};
use slint::{Color, ComponentHandle, ModelRc, VecModel};
use std::path::PathBuf;

pub const COLORS: [&str; 6] = ["#2f6fde", "#0d8a96", "#16875f", "#6d4fc4", "#d6558a", "#cf4a3c"];
const LANGUAGES: [&str; 3] = ["zh", "en", "fr"];
const MODES: [&str; 3] = ["system", "light", "dark"];

pub fn color(hex: &str) -> Color {
    let v = u32::from_str_radix(hex.trim_start_matches('#'), 16).unwrap_or(0x2f6fde);
    Color::from_argb_encoded(0xff00_0000 | v)
}

fn position(list: &[&str], x: &str) -> i32 {
    list.iter().position(|v| *v == x).unwrap_or(0) as i32
}

pub fn language(s: &Settings) -> &str {
    if s.language.is_empty() {
        sys::ui_language()
    } else {
        &s.language
    }
}

/// Language, colours and light or dark mode.
pub fn apply_look(ctx: &Ctx, ui: &MainWindow, first: bool) {
    let s = ctx.settings();
    let lang = language(&s);
    i18n::set(lang);
    let _ = slint::select_bundled_translation(lang);
    look::paint(&ui.global::<Theme>(), &s);
    match s.theme_mode.as_str() {
        "light" => ui.invoke_set_dark(false),
        "dark" => ui.invoke_set_dark(true),
        // Untouched, the palette follows the system by itself.
        _ if first => {}
        _ => ui.invoke_set_dark(sys::dark_mode()),
    }
    if !first {
        crate::editor::restyle(ctx);
    }
    ui.global::<Api>().set_site_menu(app::strings(crate::sites::menu()));
}

pub fn connect(ctx: &Ctx, ui: &MainWindow) {
    let api = ui.global::<Api>();
    api.set_colors(ModelRc::new(COLORS.iter().map(|c| color(c)).collect::<VecModel<_>>()));
    let c = ctx.clone();
    api.on_prefs_changed(move || changed(&c));
    let c = ctx.clone();
    api.on_env_changed(move || env_changed(&c));
    let c = ctx.clone();
    api.on_choice(move |timer, name| {
        change_settings(&c, |s| {
            let list = if timer { &mut s.timer_services } else { &mut s.one_click };
            match list.iter().position(|n| *n == name.as_str()) {
                Some(i) => drop(list.remove(i)),
                None => list.push(name.to_string()),
            }
        });
        if timer {
            let _ = c.timer.send(());
        }
        show(&c);
    });
    let c = ctx.clone();
    api.on_pick_editor(move || {
        let ctx = c.clone();
        crate::pick_file(&c, &[], move |_, path| {
            change_settings(&ctx, |s| s.text_editor = path);
            show(&ctx);
        })
    });
    let c = ctx.clone();
    api.on_pick_website_dir(move || {
        let ctx = c.clone();
        crate::pick_folder(&c, move |_, path| {
            change_settings(&ctx, |s| s.website_dir = path);
            show(&ctx);
        })
    });
    let c = ctx.clone();
    api.on_clear_editor(move || {
        change_settings(&c, |s| s.text_editor.clear());
        show(&c);
    });
    let c = ctx.clone();
    api.on_clear_website_dir(move || {
        change_settings(&c, |s| s.website_dir.clear());
        show(&c);
    });
    let c = ctx.clone();
    api.on_winservice_set(move |install| {
        dialog_work(&c, move |ctx| {
            let data = ctx.paths.root().to_string_lossy().into_owned();
            let r = if install {
                sys::run_elevated(&["--install-service", "--data", &data])
            } else {
                sys::run_elevated(&["--remove-service", "--data", &data])
            };
            on_ui(ctx, |ctx, _, _| show(ctx));
            ctx.wake();
            r
        })
    });
    let c = ctx.clone();
    api.on_winservice_manage(move || work(&c, |_| sys::open("services.msc")));
    let c = ctx.clone();
    api.on_reset_configs(move || reset(&c));
    let c = ctx.clone();
    api.on_agent_changed(move || agent_changed(&c));
    let c = ctx.clone();
    api.on_agent_copy(move |what| {
        let k = crate::agent::connection(&c);
        let text = if what == 0 { k.json } else { k.http_json };
        match sys::set_clipboard(&text) {
            Ok(()) => app::toast(
                &c,
                msg!(
                    "已复制。粘贴到 AI 助手的 MCP 设置里，或者直接发给 AI 助手，让它自己添加",
                    "Copied. Paste it into the agent's MCP settings, or send it to the agent to add itself",
                    "Copié. Collez-le dans les réglages MCP de l'agent, ou envoyez-le à l'agent pour qu'il l'ajoute lui-même"
                ),
            ),
            Err(e) => fail(&c, &e),
        }
    });
    let c = ctx.clone();
    api.on_agent_skill(move |pick| {
        let saved = |ctx: &Ctx, dir: PathBuf| match crate::agent::write_skill(&ctx.paths, &dir) {
            Ok(file) => app::toast(
                ctx,
                msg!("已保存到 {}", "Saved to {}", "Enregistré dans {}", file.display()),
            ),
            Err(e) => fail(ctx, &e),
        };
        if pick {
            let ctx = c.clone();
            crate::pick_folder(&c, move |_, dir| saved(&ctx, PathBuf::from(dir)));
        } else if let Some(dir) = crate::agent::claude_skills() {
            saved(&c, dir);
        }
    });
}

thread_local! {
    /// A port applies once typing pauses: 39393 would otherwise pass through 3939.
    static PORT_TYPED: slint::Timer = slint::Timer::default();
}

/// The switch or the port for agents changed.
fn agent_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let enabled = ui.global::<Api>().get_prefs().agent;
    if enabled && ctx.settings().agent_enabled {
        let c = ctx.clone();
        PORT_TYPED.with(|t| {
            t.start(slint::TimerMode::SingleShot, std::time::Duration::from_millis(700), move || {
                apply_agent(&c)
            })
        });
    } else {
        PORT_TYPED.with(|t| t.stop());
        apply_agent(ctx);
    }
}

fn apply_agent(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let p = ui.global::<Api>().get_prefs();
    // Only a number that can be used counts.
    let port = p.agent_port.trim().parse::<u16>().ok().filter(|p| *p >= 1024);
    let before = ctx.settings();
    change_settings(ctx, |s| {
        s.agent_enabled = p.agent;
        if let Some(port) = port {
            s.agent_port = port;
        }
        if s.agent_enabled && s.agent_token.is_empty() {
            match crate::agent::new_token() {
                Ok(t) => s.agent_token = t,
                Err(e) => fail(ctx, &e),
            }
        }
    });
    let now = ctx.settings();
    if (now.agent_enabled, now.agent_port) == (before.agent_enabled, before.agent_port) {
        return;
    }
    // A port another program just let go of can take a moment.
    work(ctx, |ctx| {
        crate::agent::apply(ctx);
        on_ui(ctx, |ctx, _, _| show_agent(ctx));
        Ok(())
    });
}

fn show_agent(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let k = crate::agent::connection(ctx);
    api.set_agent_command(k.command.into());
    api.set_agent_url(k.url.into());
    api.set_agent_problem(crate::agent::problem().into());
}

/// Shows the current settings, and what can be chosen now.
pub fn show(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let s = ctx.settings();
    let services = service::all(&ctx.paths);

    let mut cli = vec![String::new()];
    cli.extend(cli_versions(ctx));
    if !cli.contains(&s.php_cli_version) {
        cli.push(s.php_cli_version.clone());
    }
    api.set_cli_choices(app::strings(cli.iter().map(|v| {
        if v.is_empty() {
            msg!("无", "None", "Aucune")
        } else {
            v.clone()
        }
    })));

    let choice = |name: &str, label: String, on: bool| Choice {
        name: name.into(),
        label: label.into(),
        on,
    };
    let mut one_click = vec![choice(
        SITE_PHP,
        msg!("网站使用的 PHP", "PHP used by websites", "PHP des sites"),
        s.one_click.iter().any(|n| n == SITE_PHP),
    )];
    one_click.extend(
        services
            .iter()
            .map(|x| choice(&x.name, x.label.clone(), s.one_click.contains(&x.name))),
    );
    app::sync(api.get_one_click_choices(), one_click, |m| api.set_one_click_choices(m));
    let timed = services
        .iter()
        .map(|x| choice(&x.name, x.label.clone(), s.timer_services.contains(&x.name)))
        .collect();
    app::sync(api.get_timer_choices(), timed, |m| api.set_timer_choices(m));

    api.set_winservice(match winservice::state() {
        winservice::State::Missing => 0,
        winservice::State::Stopped => 1,
        winservice::State::Running => 2,
    });
    api.set_prefs(Prefs {
        language: position(&LANGUAGES, language(&s)),
        theme_mode: position(&MODES, &s.theme_mode),
        color: COLORS
            .iter()
            .position(|c| c.eq_ignore_ascii_case(&s.theme_color))
            .map_or(-1, |i| i as i32),
        auto_restart: s.auto_restart,
        start_on_open: s.start_on_open,
        timer: s.timer_enabled,
        timer_minutes: (s.timer_seconds / 60).to_string().into(),
        env: s.enable_env,
        php: cli.iter().position(|v| *v == s.php_cli_version).unwrap_or(0) as i32,
        composer: s.enable_composer,
        text_editor: s.text_editor.into(),
        website_dir: s.website_dir.into(),
        agent: s.agent_enabled,
        agent_port: s.agent_port.to_string().into(),
    });
    show_agent(ctx);
}

/// The PHP versions that `php` in terminals can be.
pub fn cli_versions(ctx: &Ctx) -> Vec<String> {
    service::all(&ctx.paths)
        .iter()
        .filter(|x| x.kind == Kind::Php && !x.custom)
        .filter_map(|x| mserver_core::custom::php_version(&x.name))
        .collect()
}

fn changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let p = ui.global::<Api>().get_prefs();
    let before = ctx.settings();
    change_settings(ctx, |s| {
        if p.language != position(&LANGUAGES, language(s)) {
            s.language = LANGUAGES[p.language.clamp(0, 2) as usize].into();
        }
        s.theme_mode = MODES[p.theme_mode.clamp(0, 2) as usize].into();
        if let Some(c) = COLORS.get(p.color as usize) {
            s.theme_color = c.to_string();
        }
        s.auto_restart = p.auto_restart;
        s.start_on_open = p.start_on_open;
        s.timer_enabled = p.timer;
        // While the number is being typed it may be empty; the last good one stays.
        if let Some(m) = p
            .timer_minutes
            .trim()
            .parse::<u64>()
            .ok()
            .filter(|m| (1..=525_600).contains(m))
        {
            s.timer_seconds = m * 60;
        }
    });
    after_change(ctx, &before);
}

/// What changed settings mean at once: another look or language, another timer.
pub fn after_change(ctx: &Ctx, before: &Settings) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let now = ctx.settings();
    let timer = |s: &Settings| (s.timer_enabled, s.timer_seconds, s.timer_services.clone());
    if timer(&now) != timer(before) {
        let _ = ctx.timer.send(());
    }
    let look = |s: &Settings| (s.language.clone(), s.theme_mode.clone(), s.theme_color.clone());
    if look(&now) != look(before) {
        apply_look(ctx, &ui, false);
        crate::translate_tray();
        if now.language != before.language {
            crate::node::language_changed(ctx);
            crate::python::language_changed(ctx);
            crate::java::language_changed(ctx);
            show(ctx);
            ctx.wake();
        }
    }
}

fn env_changed(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else { return };
    let api = ui.global::<Api>();
    let p = api.get_prefs();
    let before = ctx.settings();
    let mut cli = vec![String::new()];
    cli.extend(
        slint::Model::iter(&api.get_cli_choices())
            .skip(1)
            .map(|s| s.to_string()),
    );
    let mut new = before.clone();
    new.enable_env = p.env;
    new.php_cli_version = cli.get(p.php as usize).cloned().unwrap_or_default();
    new.enable_composer = p.composer && !new.php_cli_version.is_empty();
    // Turned on without a version, the switch would do nothing.
    if new.enable_env && !before.enable_env && new.php_cli_version.is_empty() {
        new.php_cli_version = cli.last().cloned().unwrap_or_default();
    }
    set_env(ctx, new);
}

/// Applies what the settings say about the command line, and keeps them if that worked.
pub fn set_env(ctx: &Ctx, new: Settings) {
    work(ctx, move |ctx| set_env_now(ctx, new));
}

/// [`set_env`], done before it returns.
pub fn set_env_now(ctx: &Ctx, new: Settings) -> anyhow::Result<()> {
    let before = ctx.settings();
    let r = ctx.paths.prepare().and_then(|_| envvar::apply(&ctx.paths, &new));
    if r.is_ok() {
        let turned_on = new.enable_env && !before.enable_env;
        change_settings(ctx, |s| *s = new);
        if turned_on {
            crate::node::terminal_enabled(ctx);
        }
    } else if let Err(e) = envvar::apply(&ctx.paths, &before) {
        fail(ctx, &e);
    }
    on_ui(ctx, |ctx, _, _| {
        show(ctx);
        crate::node::show(ctx);
        crate::python::show(ctx);
        crate::java::show(ctx);
    });
    r
}

fn reset(ctx: &Ctx) {
    let ok = msg!("重置", "Reset", "Réinitialiser");
    let text = msg!(
        "把已安装程序的配置文件恢复为初始设置？你对 {}、php.ini、nginx.conf 等文件的修改会丢失，网站和数据库会保留。",
        "Restore the original configuration of every installed program? Your changes to {}, php.ini, nginx.conf and so on are lost. Websites and databases stay.",
        "Restaurer la configuration d'origine de chaque programme installé ? Vos modifications de {}, php.ini, nginx.conf, etc. sont perdues. Les sites et bases sont conservés.",
        mysql::CONF_NAME
    );
    app::confirm(ctx, ok.clone(), text, ok, |ctx| {
        dialog_work(ctx, |ctx| {
            install::configure_all(&ctx.paths)?;
            app::toast(
                ctx,
                msg!(
                    "配置已重置，重启服务后生效",
                    "Configuration reset; restart the services to apply it",
                    "Configuration réinitialisée ; redémarrez les services"
                ),
            );
            ctx.wake();
            Ok(())
        })
    });
}

pub fn website_default(p: &mserver_core::Paths) -> String {
    let dir: PathBuf = p.www();
    paths::slash(dir)
}

#[cfg(test)]
mod tests {
    use crate::frame::tests::{click, press, tab, window, Said};
    use crate::Api;
    use slint::platform::Key;
    use slint::ComponentHandle;

    #[test]
    fn the_sections_follow_the_mouse_and_the_arrow_keys() {
        let (win, ui) = window();
        let api = ui.global::<Api>();
        api.set_page(5);
        let said = Said::default();
        let s = said.clone();
        api.on_pick_editor(move || s.say("editor".into()));
        let s = said.clone();
        api.on_reset_configs(move || s.say("reset".into()));
        // "Files", the fifth one.
        click(&win, 250.0, 68.0 + 34.0 * 4.0 + 16.0);
        tab(&win, 1);
        assert_eq!(said.take(), ["editor"]);
        click(&win, 250.0, 68.0 + 34.0 * 4.0 + 16.0);
        press(&win, Key::DownArrow);
        tab(&win, 1);
        assert_eq!(said.take(), ["reset"]);
    }
}
