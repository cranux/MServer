//! Language of messages produced outside the UI files.

use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Lang {
    Zh,
    En,
    Fr,
}

static LANG: AtomicU8 = AtomicU8::new(0);

pub fn set(code: &str) {
    let v = match code {
        "en" => 1,
        "fr" => 2,
        _ => 0,
    };
    LANG.store(v, Ordering::Relaxed);
}

pub fn lang() -> Lang {
    match LANG.load(Ordering::Relaxed) {
        1 => Lang::En,
        2 => Lang::Fr,
        _ => Lang::Zh,
    }
}

/// As [`set`] takes it.
pub fn code() -> &'static str {
    match lang() {
        Lang::Zh => "zh",
        Lang::En => "en",
        Lang::Fr => "fr",
    }
}

/// `msg!("中文 {}", "English {}", "Français {}", value)`
#[macro_export]
macro_rules! msg {
    ($zh:literal, $en:literal, $fr:literal $(, $arg:expr)* $(,)?) => {
        match $crate::i18n::lang() {
            $crate::i18n::Lang::Zh => format!($zh $(, $arg)*),
            $crate::i18n::Lang::En => format!($en $(, $arg)*),
            $crate::i18n::Lang::Fr => format!($fr $(, $arg)*),
        }
    };
}
