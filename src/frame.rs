//! Windows without a title bar on macOS: what is drawn goes up to the edge, below the window's own
//! buttons. Elsewhere the system's title bar stays.

use crate::{Api, EditorWindow, MainWindow, Theme};
use slint::platform::{PointerEventButton, WindowEvent};
use slint::ComponentHandle;
use std::time::Duration;

/// As high as the title bar would be.
const STRIP: f32 = if cfg!(target_os = "macos") { 28.0 } else { 0.0 };

/// Has to come before the first window.
pub fn prepare() -> anyhow::Result<()> {
    #[cfg(target_os = "macos")]
    {
        use slint::winit_030::winit::platform::macos::WindowAttributesExtMacOS;
        slint::BackendSelector::new()
            .backend_name("winit".into())
            .renderer_name("software".into())
            .with_winit_window_attributes_hook(|a| {
                a.with_titlebar_transparent(true)
                    .with_title_hidden(true)
                    .with_fullsize_content_view(true)
            })
            .select()?;
    }
    Ok(())
}

pub fn connect(ui: &MainWindow) {
    ui.global::<Theme>().set_strip(STRIP);
    let api = ui.global::<Api>();
    let w = ui.as_weak();
    api.on_window_drag(move || drag(&w));
    let w = ui.as_weak();
    api.on_window_zoom(move || zoom(&w));
}

pub fn connect_editor(win: &EditorWindow) {
    win.global::<Theme>().set_strip(STRIP);
    let w = win.as_weak();
    win.on_window_drag(move || drag(&w));
    let w = win.as_weak();
    win.on_window_zoom(move || zoom(&w));
}

fn drag<T: ComponentHandle + 'static>(win: &slint::Weak<T>) {
    #[cfg(target_os = "macos")]
    if let Some(win) = win.upgrade() {
        use slint::winit_030::WinitWindowAccessor;
        win.window().with_winit_window(|w| {
            let _ = w.drag_window();
        });
    }
    // From here on the system has the mouse and may keep the release of the button for itself.
    // Without one, the next click would be taken for more of this.
    let win = win.clone();
    slint::Timer::single_shot(Duration::ZERO, move || {
        if let Some(win) = win.upgrade() {
            win.window().dispatch_event(WindowEvent::PointerReleased {
                position: slint::LogicalPosition::new(win.window().size().width as f32 / 4.0, STRIP / 2.0),
                button: PointerEventButton::Left,
            });
        }
    });
}

/// What a double click on the top of a window does.
#[derive(Debug, PartialEq)]
enum Title {
    Zoom,
    Minimize,
    Nothing,
}

/// `wish` is what was chosen in the settings of macOS, or nothing.
fn title(wish: &str) -> Title {
    match wish.trim() {
        "Minimize" => Title::Minimize,
        "None" => Title::Nothing,
        _ => Title::Zoom,
    }
}

fn zoom<T: ComponentHandle>(win: &slint::Weak<T>) {
    let Some(win) = win.upgrade() else { return };
    let w = win.window();
    let wish = std::process::Command::new("defaults")
        .args(["read", "-g", "AppleActionOnDoubleClick"])
        .output();
    match title(&String::from_utf8_lossy(&wish.map(|o| o.stdout).unwrap_or_default())) {
        Title::Zoom => w.set_maximized(!w.is_maximized()),
        Title::Minimize => w.set_minimized(true),
        Title::Nothing => {}
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use slint::platform::software_renderer::{MinimalSoftwareWindow, RepaintBufferType};
    use slint::platform::{Key, Platform, PointerEventButton::Left, WindowAdapter};
    use slint::{LogicalPosition, ModelRc, VecModel};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::Instant;

    struct Screen(Rc<MinimalSoftwareWindow>, Instant);

    /// The interface without a screen, and what to send the mouse and the keys to.
    pub fn window() -> (Rc<MinimalSoftwareWindow>, MainWindow) {
        let win = MinimalSoftwareWindow::new(RepaintBufferType::NewBuffer);
        slint::platform::set_platform(Box::new(Screen(win.clone(), Instant::now()))).unwrap();
        let ui = MainWindow::new().unwrap();
        ui.show().unwrap();
        win.set_size(slint::LogicalSize::new(1040.0, 690.0));
        (win, ui)
    }

    pub fn click(win: &MinimalSoftwareWindow, x: f32, y: f32) {
        let position = LogicalPosition::new(x, y);
        win.dispatch_event(WindowEvent::PointerMoved { position });
        win.dispatch_event(WindowEvent::PointerPressed { position, button: Left });
        win.dispatch_event(WindowEvent::PointerReleased { position, button: Left });
    }

    pub fn press(win: &MinimalSoftwareWindow, key: impl Into<slint::SharedString>) {
        let text = key.into();
        win.dispatch_event(WindowEvent::KeyPressed { text: text.clone() });
        win.dispatch_event(WindowEvent::KeyReleased { text });
    }

    /// What the buttons of a page asked for.
    #[derive(Clone, Default)]
    pub struct Said(Rc<RefCell<Vec<String>>>);

    impl Said {
        pub fn say(&self, what: String) {
            self.0.borrow_mut().push(what);
        }

        /// All of it since the last time.
        pub fn take(&self) -> Vec<String> {
            self.0.take()
        }
    }

    pub fn rows<T: Clone + 'static>(rows: impl Into<Vec<T>>) -> ModelRc<T> {
        ModelRc::new(VecModel::from(rows.into()))
    }

    /// The first card of a page with a title, away from its buttons.
    pub const CARD: (f32, f32) = (330.0, 120.0);

    /// Puts the ring around the first card.
    pub fn ring(win: &MinimalSoftwareWindow) {
        click(win, CARD.0, CARD.1);
        press(win, " ");
    }

    /// Goes to a button of that card with the Tab key, and presses it.
    pub fn tab(win: &MinimalSoftwareWindow, times: usize) {
        for _ in 0..times {
            press(win, Key::Tab);
        }
        press(win, " ");
    }

    /// Chooses from the menu that is open, counted from one.
    pub fn choose(win: &MinimalSoftwareWindow, entry: usize) {
        for _ in 0..entry {
            press(win, Key::DownArrow);
        }
        press(win, Key::Return);
    }

    impl Platform for Screen {
        fn create_window_adapter(&self) -> Result<Rc<dyn WindowAdapter>, slint::PlatformError> {
            Ok(self.0.clone())
        }
        fn duration_since_start(&self) -> Duration {
            self.1.elapsed()
        }
    }

    /// macOS keeps the release of the button for itself once it moves the window.
    #[test]
    fn the_mouse_is_free_after_moving_the_window() {
        let (win, ui) = window();
        connect(&ui);
        ui.global::<Theme>().set_strip(28.0);

        let zoomed = Rc::new(std::cell::Cell::new(0));
        let count = zoomed.clone();
        ui.global::<Api>().on_window_zoom(move || count.set(count.get() + 1));

        let title = LogicalPosition::new(600.0, 12.0);
        let press = || {
            win.dispatch_event(WindowEvent::PointerMoved { position: title });
            win.dispatch_event(WindowEvent::PointerPressed {
                position: title,
                button: Left,
            });
            std::thread::sleep(Duration::from_millis(5));
            slint::platform::update_timers_and_animations();
        };
        press();
        assert_eq!(zoomed.get(), 0);
        press();
        assert_eq!(zoomed.get(), 1, "a double click is still one");

        click(&win, 70.0, 152.0);
        assert_eq!(ui.global::<Api>().get_page(), 7);
    }

    #[test]
    fn a_double_click_does_what_the_system_was_told_to() {
        for (wish, what) in [
            ("", Title::Zoom),
            ("Maximize", Title::Zoom),
            ("Fill", Title::Zoom),
            ("Minimize\n", Title::Minimize),
            ("None\n", Title::Nothing),
        ] {
            assert_eq!(title(wish), what, "{wish:?}");
        }
    }
}
