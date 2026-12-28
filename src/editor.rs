//! The built-in editor for configuration files and logs. Each file gets a window of its own;
//! the windows live on the interface thread.

use crate::app::{self, Ctx};
use crate::{EditorWindow, Theme};
use anyhow::Result;
use mserver_core::textfile::{self, Encoding, Loaded, Stamp};
use mserver_core::{msg, sys};
use slint::platform::WindowEvent;
use slint::{CloseRequestResponse, ComponentHandle};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

/// What the Tab key inserts. A tab character cannot be typed into the text, and spaces suit every
/// configuration format, YAML too.
const INDENT: usize = 4;

struct State {
    path: PathBuf,
    encoding: Encoding,
    crlf: bool,
    /// The text as it is on disk.
    saved: String,
    stamp: Option<Stamp>,
    log: bool,
    read_only: bool,
    /// Why the file cannot be edited, or that another program changed it meanwhile.
    notice: String,
    /// Another program changed the file while it had edits here.
    outside: bool,
    /// What the open question does with its answer.
    pending: Option<Box<dyn FnOnce(i32)>>,
}

struct Doc {
    win: EditorWindow,
    state: Rc<RefCell<State>>,
}

thread_local! {
    static DOCS: RefCell<Vec<Doc>> = const { RefCell::new(Vec::new()) };
}

/// Opens a file in its own window, or brings forward the one it is in. Reads it on this thread.
pub fn open(ctx: &Ctx, path: &Path) -> Result<()> {
    let loaded = textfile::read(path)?;
    let path = path.to_path_buf();
    app::on_ui(ctx, move |ctx, _, _| {
        if let Err(e) = show(ctx, path, loaded) {
            app::fail(ctx, &e);
        }
    });
    Ok(())
}

fn find(path: &Path) -> Option<(EditorWindow, Rc<RefCell<State>>)> {
    DOCS.with_borrow(|docs| {
        docs.iter()
            .find(|d| sys::same_path(&d.state.borrow().path, path))
            .map(|d| (d.win.clone_strong(), d.state.clone()))
    })
}

fn show(ctx: &Ctx, path: PathBuf, loaded: Loaded) -> Result<()> {
    if let Some((win, state)) = find(&path) {
        if !win.get_dirty() {
            load(&win, &mut state.borrow_mut(), loaded);
        }
        raise(&win);
        return Ok(());
    }
    let win = EditorWindow::new()?;
    let (ui_font, mono_font) = app::fonts();
    win.set_ui_font(ui_font.into());
    win.global::<Theme>().set_mono_font(mono_font.into());
    crate::frame::connect_editor(&win);
    style(ctx, &win, true);
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    win.set_file_name(name.into());
    win.set_path(path.display().to_string().into());
    let log = textfile::is_log(&path);
    // Long lines are common in logs.
    win.set_wrap(log);
    let state = Rc::new(RefCell::new(State {
        path,
        encoding: Encoding::Utf8,
        crlf: false,
        saved: String::new(),
        stamp: None,
        log,
        read_only: false,
        notice: String::new(),
        outside: false,
        pending: None,
    }));
    load(&win, &mut state.borrow_mut(), loaded);
    connect(&win, &state);
    win.set_follow(log);
    win.show()?;
    DOCS.with_borrow_mut(|d| d.push(Doc { win, state }));
    Ok(())
}

fn raise(win: &EditorWindow) {
    win.window().set_minimized(false);
    // Showing it once more is what brings a window to the front everywhere.
    let _ = win.hide();
    let _ = win.show();
}

/// Light or dark mode and the colour, as for the main window.
fn style(ctx: &Ctx, win: &EditorWindow, first: bool) {
    let s = ctx.settings();
    crate::look::paint(&win.global::<Theme>(), &s);
    match s.theme_mode.as_str() {
        "light" => win.invoke_set_dark(false),
        "dark" => win.invoke_set_dark(true),
        // A new window follows the system by itself.
        _ if first => {}
        _ => win.invoke_set_dark(sys::dark_mode()),
    }
}

/// After the look was changed in the settings.
pub fn restyle(ctx: &Ctx) {
    DOCS.with_borrow(|docs| docs.iter().for_each(|d| style(ctx, &d.win, false)));
}

/// Names of the files with changes that were not saved.
pub fn unsaved() -> Vec<String> {
    DOCS.with_borrow(|docs| {
        docs.iter()
            .filter(|d| d.win.get_dirty())
            .map(|d| d.win.get_file_name().to_string())
            .collect()
    })
}

/// Runs `f` at once, or once the user agrees to lose the changes not saved. The question is asked
/// in the main window.
pub fn leave(ctx: &Ctx, f: fn(&Ctx)) {
    let names = unsaved();
    if names.is_empty() {
        return f(ctx);
    }
    if let Some(ui) = ctx.ui.upgrade() {
        ctx.visible.store(true, std::sync::atomic::Ordering::Relaxed);
        let _ = ui.show();
        ui.window().set_minimized(false);
        sys::to_front();
    }
    app::confirm(
        ctx,
        msg!(
            "有修改还没保存",
            "Changes are not saved",
            "Modifications non enregistrées"
        ),
        msg!(
            "{} 有还没保存的修改。仍然退出 MServer？",
            "{} has changes that are not saved. Exit MServer anyway?",
            "{} a des modifications non enregistrées. Quitter MServer quand même ?",
            names.join(", ")
        ),
        msg!("不保存并退出", "Exit without saving", "Quitter sans enregistrer"),
        f,
    );
}

fn load(win: &EditorWindow, st: &mut State, l: Loaded) {
    st.encoding = l.encoding;
    st.crlf = l.crlf;
    st.stamp = l.stamp.clone();
    st.read_only = st.log || l.read_only();
    st.outside = false;
    st.notice = if let Some(len) = l.cut {
        msg!(
            "这个文件有 {}，这里只显示最后 1 MB，不能编辑。",
            "This file is {} long. Only its last 1 MB is shown, and it cannot be edited here.",
            "Ce fichier fait {}. Seul son dernier Mo est affiché, et il ne peut pas être modifié ici.",
            size(len)
        )
    } else if l.unreadable {
        msg!(
            "这个文件不是能识别的文本，显示的内容可能不对，所以不能在这里保存。",
            "This file is not text in an encoding MServer knows. What is shown may be wrong, so it cannot be saved here.",
            "Ce fichier n'est pas du texte dans un encodage connu. L'affichage peut être faux, il ne peut donc pas être enregistré ici."
        )
    } else {
        String::new()
    };
    st.saved = l.text;
    win.set_text(st.saved.as_str().into());
    win.set_lines(lines(&st.saved));
    win.set_line(line_at(&st.saved, win.get_cursor()));
    win.set_dirty(false);
    win.set_read_only(st.read_only);
    win.set_notice(st.notice.as_str().into());
    win.set_notice_action("".into());
    win.set_info(info(st).into());
}

/// The line a byte offset is on, counted from 1.
fn line_at(text: &str, offset: i32) -> i32 {
    let end = (offset.max(0) as usize).min(text.len());
    let before = text.as_bytes()[..end].iter().filter(|&&b| b == b'\n').count();
    (before + 1).min(i32::MAX as usize) as i32
}

fn lines(text: &str) -> i32 {
    (text.bytes().filter(|&b| b == b'\n').count() + 1).min(i32::MAX as usize) as i32
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 30 => format!("{:.1} GB", b as f64 / (1u64 << 30) as f64),
        b => format!("{:.1} MB", b as f64 / (1u64 << 20) as f64),
    }
}

fn info(st: &State) -> String {
    format!("{} · {}", st.encoding.label(), if st.crlf { "CRLF" } else { "LF" })
}

fn connect(win: &EditorWindow, state: &Rc<RefCell<State>>) {
    let w = win.as_weak();
    let st = state.clone();
    win.on_edited(move || {
        let Some(win) = w.upgrade() else { return };
        let st = st.borrow();
        let text = win.get_text();
        win.set_lines(lines(&text));
        win.set_dirty(!st.read_only && text != st.saved.as_str());
        win.set_status("".into());
    });

    let w = win.as_weak();
    win.on_cursor_moved(move || {
        if let Some(win) = w.upgrade() {
            win.set_line(line_at(&win.get_text(), win.get_cursor()));
        }
    });

    let w = win.as_weak();
    let st = state.clone();
    win.on_save(move || {
        if let Some(win) = w.upgrade() {
            save(&win, &st, false);
        }
    });

    let w = win.as_weak();
    let st = state.clone();
    win.on_reload(move || {
        if let Some(win) = w.upgrade() {
            reload_asking(&win, &st);
        }
    });
    let w = win.as_weak();
    let st = state.clone();
    win.on_notice_clicked(move || {
        if let Some(win) = w.upgrade() {
            reload_asking(&win, &st);
        }
    });

    let st = state.clone();
    win.on_folder(move || {
        let path = st.borrow().path.clone();
        if let Some(dir) = path.parent() {
            let _ = sys::open(dir);
        }
    });

    let w = win.as_weak();
    win.on_find(move |forward, again| {
        if let Some(win) = w.upgrade() {
            search(&win, forward, again);
        }
    });

    // Typed as spaces, so that undo still works.
    let w = win.as_weak();
    win.on_tab(move || {
        let w = w.clone();
        slint::Timer::single_shot(std::time::Duration::ZERO, move || {
            if let Some(win) = w.upgrade() {
                for _ in 0..INDENT {
                    let space: slint::SharedString = " ".into();
                    win.window()
                        .dispatch_event(WindowEvent::KeyPressed { text: space.clone() });
                    win.window().dispatch_event(WindowEvent::KeyReleased { text: space });
                }
            }
        });
    });

    let w = win.as_weak();
    let st = state.clone();
    win.on_poll(move || {
        if let Some(win) = w.upgrade() {
            poll(&win, &st);
        }
    });

    let st = state.clone();
    win.on_answer(move |choice| {
        let f = st.borrow_mut().pending.take();
        if let Some(f) = f {
            f(choice);
        }
    });

    let w = win.as_weak();
    let st = state.clone();
    win.window().on_close_requested(move || {
        let Some(win) = w.upgrade() else {
            return CloseRequestResponse::HideWindow;
        };
        if !win.get_dirty() {
            close(&win, &st);
            return CloseRequestResponse::HideWindow;
        }
        let name = win.get_file_name();
        let (w, st2) = (win.as_weak(), st.clone());
        ask(
            &win,
            &st,
            Ask {
                title: msg!("保存修改？", "Save the changes?", "Enregistrer les modifications ?"),
                text: msg!(
                    "{} 有还没保存的修改。",
                    "{} has changes that are not saved.",
                    "{} a des modifications non enregistrées.",
                    name
                ),
                ok: msg!("保存", "Save", "Enregistrer"),
                other: msg!("不保存", "Don't save", "Ne pas enregistrer"),
                danger: false,
            },
            move |choice| {
                let Some(win) = w.upgrade() else { return };
                match choice {
                    1 => {
                        if save(&win, &st2, false) {
                            close(&win, &st2);
                        }
                    }
                    2 => close(&win, &st2),
                    _ => {}
                }
            },
        );
        CloseRequestResponse::KeepWindowShown
    });
}

/// Hides the window and lets it go once its own event is over.
fn close(win: &EditorWindow, state: &Rc<RefCell<State>>) {
    let _ = win.hide();
    let state = state.clone();
    slint::Timer::single_shot(std::time::Duration::ZERO, move || {
        DOCS.with_borrow_mut(|docs| docs.retain(|d| !Rc::ptr_eq(&d.state, &state)));
    });
}

#[derive(Default)]
struct Ask {
    title: String,
    text: String,
    /// Empty for a plain message.
    ok: String,
    other: String,
    danger: bool,
}

fn ask(win: &EditorWindow, state: &Rc<RefCell<State>>, a: Ask, then: impl FnOnce(i32) + 'static) {
    state.borrow_mut().pending = Some(Box::new(then));
    win.set_ask_title(a.title.into());
    win.set_ask_text(a.text.into());
    win.set_ask_ok(a.ok.into());
    win.set_ask_other(a.other.into());
    win.set_ask_danger(a.danger);
    win.set_ask_open(true);
}

fn tell(win: &EditorWindow, state: &Rc<RefCell<State>>, e: &anyhow::Error) {
    let a = Ask {
        title: msg!("没有保存", "Not saved", "Non enregistré"),
        text: format!("{e:#}"),
        ..Default::default()
    };
    ask(win, state, a, |_| {});
}

/// Writes the text. Returns whether it is on disk now; a question may still lead there.
fn save(win: &EditorWindow, state: &Rc<RefCell<State>>, overwrite: bool) -> bool {
    let (path, encoding, crlf, stamp, read_only) = {
        let st = state.borrow();
        (st.path.clone(), st.encoding, st.crlf, st.stamp.clone(), st.read_only)
    };
    if read_only {
        return false;
    }
    let text = win.get_text().to_string();
    let now = textfile::stamp(&path);
    if !overwrite && now.is_some() && now != stamp {
        let (w, st) = (win.as_weak(), state.clone());
        let a = Ask {
            title: msg!("文件已被修改", "The file has changed", "Le fichier a changé"),
            text: msg!(
                "打开之后，另一个程序修改了这个文件。用这里的内容覆盖它？",
                "Another program changed this file after it was opened here. Save over those changes?",
                "Un autre programme a modifié ce fichier après son ouverture ici. Enregistrer par-dessus ?"
            ),
            ok: msg!("覆盖", "Save over them", "Écraser"),
            danger: true,
            ..Default::default()
        };
        ask(win, state, a, move |choice| {
            if let (1, Some(win)) = (choice, w.upgrade()) {
                save(&win, &st, true);
            }
        });
        return false;
    }
    let bytes = match textfile::encode(&text, encoding, crlf) {
        Ok(b) => b,
        Err(e) => {
            let (w, st) = (win.as_weak(), state.clone());
            let a = Ask {
                title: msg!("改用 UTF-8 保存？", "Save as UTF-8?", "Enregistrer en UTF-8 ?"),
                text: msg!(
                    "{}。用 UTF-8 保存可以保留它们，但只认 {} 的程序可能会读错文件里的中文等字符。",
                    "{}. UTF-8 keeps them, but programs that expect {} may then read other characters wrongly.",
                    "{}. L'UTF-8 les conserve, mais les programmes qui attendent du {} risquent de mal lire d'autres caractères.",
                    e,
                    encoding.label()
                ),
                ok: msg!("用 UTF-8 保存", "Save as UTF-8", "Enregistrer en UTF-8"),
                ..Default::default()
            };
            ask(win, state, a, move |choice| {
                if let (1, Some(win)) = (choice, w.upgrade()) {
                    st.borrow_mut().encoding = Encoding::Utf8;
                    save(&win, &st, true);
                }
            });
            return false;
        }
    };
    match textfile::write(&path, &bytes) {
        Ok(()) => {
            saved(win, &mut state.borrow_mut(), text);
            true
        }
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
            let w = win.as_weak();
            let a = Ask {
                title: msg!(
                    "需要管理员权限",
                    "Administrator rights needed",
                    "Droits d'administrateur requis"
                ),
                text: msg!(
                    "只有管理员才能修改 {}。以管理员身份保存？",
                    "Only an administrator may change {}. Save it as administrator?",
                    "Seul un administrateur peut modifier {}. L'enregistrer en tant qu'administrateur ?",
                    path.display()
                ),
                ok: msg!(
                    "以管理员身份保存",
                    "Save as administrator",
                    "Enregistrer en administrateur"
                ),
                ..Default::default()
            };
            ask(win, state, a, move |choice| {
                if let (1, Some(win)) = (choice, w.upgrade()) {
                    save_elevated(&win, path, bytes, text);
                }
            });
            false
        }
        Err(e) => {
            tell(win, state, &anyhow::Error::from(e).context(path.display().to_string()));
            false
        }
    }
}

/// The system asks for the password, so this waits on another thread.
fn save_elevated(win: &EditorWindow, path: PathBuf, bytes: Vec<u8>, text: String) {
    win.set_working(true);
    let w = win.as_weak();
    std::thread::spawn(move || {
        let r = textfile::write_elevated(&path, &bytes).map_err(|e| format!("{e:#}"));
        let _ = slint::invoke_from_event_loop(move || {
            let Some(win) = w.upgrade() else { return };
            win.set_working(false);
            let Some((_, state)) = find(&path) else { return };
            match r {
                Ok(()) => saved(&win, &mut state.borrow_mut(), text),
                Err(e) => tell(&win, &state, &anyhow::anyhow!(e)),
            }
        });
    });
}

fn saved(win: &EditorWindow, st: &mut State, text: String) {
    st.saved = text;
    st.stamp = textfile::stamp(&st.path);
    if st.outside {
        st.outside = false;
        win.set_notice(st.notice.as_str().into());
        win.set_notice_action("".into());
    }
    // Typing may have gone on while the system asked for the password.
    win.set_dirty(win.get_text() != st.saved.as_str());
    win.set_info(info(st).into());
    win.set_status(msg!("已保存", "Saved", "Enregistré").into());
}

fn reload_asking(win: &EditorWindow, state: &Rc<RefCell<State>>) {
    if !win.get_dirty() {
        reload(win, state);
        return;
    }
    let (w, st) = (win.as_weak(), state.clone());
    let a = Ask {
        title: msg!("放弃修改？", "Discard the changes?", "Abandonner les modifications ?"),
        text: msg!(
            "重新读取文件会丢掉这里还没保存的修改。",
            "Reading the file again loses the changes that are not saved.",
            "Relire le fichier fait perdre les modifications non enregistrées."
        ),
        ok: msg!("放弃并重新读取", "Discard and reload", "Abandonner et relire"),
        danger: true,
        ..Default::default()
    };
    ask(win, state, a, move |choice| {
        if let (1, Some(win)) = (choice, w.upgrade()) {
            reload(&win, &st);
        }
    });
}

fn reload(win: &EditorWindow, state: &Rc<RefCell<State>>) {
    let path = state.borrow().path.clone();
    match textfile::read(&path) {
        Ok(l) => load(win, &mut state.borrow_mut(), l),
        Err(e) => tell(win, state, &e),
    }
}

/// Follows changes other programs make: reads the file again unless it has edits here.
fn poll(win: &EditorWindow, state: &Rc<RefCell<State>>) {
    let (path, stamp, outside) = {
        let st = state.borrow();
        (st.path.clone(), st.stamp.clone(), st.outside)
    };
    let now = textfile::stamp(&path);
    if now.is_none() || now == stamp || outside || win.get_ask_open() {
        return;
    }
    if !win.get_dirty() {
        reload(win, state);
        return;
    }
    let mut st = state.borrow_mut();
    st.outside = true;
    win.set_notice(
        msg!(
            "另一个程序修改了这个文件。重新读取可以看到它的修改，保存则保留这里的内容。",
            "Another program changed this file. Reload it to see those changes, or save to keep yours.",
            "Un autre programme a modifié ce fichier. Relisez-le pour voir ses changements, ou enregistrez pour garder les vôtres."
        )
        .into(),
    );
    win.set_notice_action(msg!("重新读取", "Reload", "Relire").into());
}

/// Selects the next or previous match. Letters match in either case.
fn search(win: &EditorWindow, forward: bool, again: bool) {
    let query = win.get_query().to_ascii_lowercase();
    if query.is_empty() {
        win.set_found("".into());
        return;
    }
    let text = win.get_text().to_ascii_lowercase();
    let starts: Vec<usize> = text.match_indices(&query).map(|(i, _)| i).collect();
    let (a, c) = (win.get_anchor().max(0) as usize, win.get_cursor().max(0) as usize);
    let (from, selected) = (a.min(c), a != c);
    let i = match (forward, again) {
        // While typing, the match at the selection may just grow.
        (_, false) => starts.iter().position(|&s| s >= from),
        (true, true) => starts.iter().position(|&s| if selected { s > from } else { s >= from }),
        (false, true) => starts.iter().rposition(|&s| s < from),
    };
    let i = match (i, forward || !again) {
        (Some(i), _) => i,
        (None, true) if !starts.is_empty() => 0,
        (None, false) if !starts.is_empty() => starts.len() - 1,
        _ => {
            win.set_found(msg!("没有找到", "No results", "Aucun résultat").into());
            return;
        }
    };
    let s = starts[i];
    win.invoke_select(s as i32, (s + query.len()) as i32);
    win.set_found(format!("{} / {}", i + 1, starts.len()).into());
}
