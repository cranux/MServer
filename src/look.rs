//! The colours of the interface. The background is white in light mode and nearly black in dark
//! mode. The theme colour is for buttons and what is chosen, and never changes the background.

use crate::{Theme, Tones};
use mserver_core::Settings;
use slint::Color;

/// The hue of what deletes, in degrees.
const RED: f32 = 27.0;
const WHITE: Color = Color::from_rgb_u8(255, 255, 255);

pub fn paint(theme: &Theme, s: &Settings) {
    let chosen = crate::prefs::color(&s.theme_color);
    theme.set_day(tones(chosen, false));
    theme.set_night(tones(chosen, true));
}

/// How far a hue is from the red that deletes, from -180 to 180 degrees.
fn from_red(hue: f32) -> f32 {
    (hue - RED + 540.0).rem_euclid(360.0) - 180.0
}

/// The colours of dark or of light mode. What has the hue of the chosen one is as light and as
/// strong for all of them, so everything can be read with any.
pub fn tones(chosen: Color, dark: bool) -> Tones {
    let hue = hue(chosen);
    let own = |lightness, chroma| oklch(lightness, chroma, hue);
    let none = |lightness| oklch(lightness, 0.004, 260.0);
    // Red is for deleting. With a red or pink theme colour, it is one that differs.
    let red = match from_red(hue) {
        -15.0..=40.0 => RED - 37.0,
        -60.0..=-15.0 => RED + 15.0,
        _ => RED,
    };
    if dark {
        Tones {
            page: none(0.17),
            picked: own(0.33, 0.075),
            text: none(0.96),
            muted: none(0.73),
            accent: own(0.80, 0.13),
            on_accent: own(0.20, 0.05),
            good: oklch(0.82, 0.18, 152.0),
            bad: oklch(0.785, 0.14, red),
            warn: oklch(0.85, 0.15, 85.0),
        }
    } else {
        Tones {
            page: WHITE,
            picked: own(0.90, 0.055),
            text: none(0.22),
            muted: none(0.46),
            accent: own(0.48, 0.18),
            on_accent: WHITE,
            good: oklch(0.46, 0.13, 152.0),
            bad: oklch(0.48, 0.19, red),
            warn: oklch(0.46, 0.10, 75.0),
        }
    }
}

/// Up to two letters that stand for a program without a sign of its own.
pub fn letters(name: &str) -> String {
    let mut name = name.chars().skip_while(|c| !c.is_alphanumeric());
    let Some(first) = name.next() else { return String::new() };
    let second = name.next().filter(|c| first.is_ascii() && c.is_ascii_alphanumeric());
    first
        .to_uppercase()
        .chain(second.map(|c| c.to_ascii_lowercase()))
        .collect()
}

/// In degrees, of OKLCH.
fn hue(c: Color) -> f32 {
    let [_, a, b] = lab(c);
    b.atan2(a).to_degrees()
}

/// Lightness, green to red, and blue to yellow, of OKLab.
fn lab(c: Color) -> [f32; 3] {
    let [r, g, b] = [c.red(), c.green(), c.blue()].map(|v| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    });
    let l = (0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_995 * b).cbrt();
    let m = (0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b).cbrt();
    let s = (0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b).cbrt();
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_047 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_037 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Linear red, green and blue, which lie outside of 0 to 1 for what a screen cannot show.
fn linear(lightness: f32, chroma: f32, hue: f32) -> [f32; 3] {
    let (sin, cos) = hue.to_radians().sin_cos();
    let (a, b) = (chroma * cos, chroma * sin);
    let l = (lightness + 0.396_337_78 * a + 0.215_803_76 * b).powi(3);
    let m = (lightness - 0.105_561_346 * a - 0.063_854_17 * b).powi(3);
    let s = (lightness - 0.089_484_18 * a - 1.291_485_5 * b).powi(3);
    [
        4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s,
        -1.268_438 * l + 2.609_757_4 * m - 0.341_319_4 * s,
        -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s,
    ]
}

/// The colour itself, or as strong as a screen can show it.
fn oklch(lightness: f32, chroma: f32, hue: f32) -> Color {
    let fits = |chroma| {
        let shown = -0.0005..=1.0005;
        linear(lightness, chroma, hue).iter().all(|v| shown.contains(v))
    };
    let (mut low, mut high) = (0.0, chroma);
    if fits(chroma) {
        low = chroma;
    } else {
        for _ in 0..16 {
            let middle = (low + high) / 2.0;
            if fits(middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
    }
    let [r, g, b] = linear(lightness, low, hue).map(|v| {
        let v = v.clamp(0.0, 1.0);
        let v = if v <= 0.003_130_8 {
            12.92 * v
        } else {
            1.055 * v.powf(1.0 / 2.4) - 0.055
        };
        (v * 255.0).round() as u8
    });
    Color::from_rgb_u8(r, g, b)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prefs::{color, COLORS};

    fn channels(c: Color) -> [f32; 3] {
        [c.red(), c.green(), c.blue()].map(|v| v as f32 / 255.0)
    }

    fn luminance(c: Color) -> f32 {
        let [r, g, b] = channels(c).map(|v| {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    }

    fn contrast(a: Color, b: Color) -> f32 {
        let (a, b) = (luminance(a), luminance(b));
        (a.max(b) + 0.05) / (a.min(b) + 0.05)
    }

    /// How different two colours look, whatever their lightness.
    fn apart(a: Color, b: Color) -> f32 {
        let ([_, a1, b1], [_, a2, b2]) = (lab(a), lab(b));
        (a1 - a2).hypot(b1 - b2)
    }

    fn all() -> impl Iterator<Item = (String, Color, Tones)> {
        COLORS
            .iter()
            .flat_map(|c| [true, false].map(|dark| (format!("{c}, dark: {dark}"), color(c), tones(color(c), dark))))
    }

    fn strength(c: Color) -> f32 {
        let [_, a, b] = lab(c);
        a.hypot(b)
    }

    #[test]
    fn only_the_mode_changes_the_background() {
        let first = [true, false].map(|dark| tones(color(COLORS[0]), dark));
        assert!(luminance(first[0].page) < 0.01 && strength(first[0].page) < 0.008);
        assert_eq!(first[1].page, WHITE);
        for c in COLORS {
            for (dark, first) in [true, false].into_iter().zip(&first) {
                let t = tones(color(c), dark);
                assert_eq!((t.page, t.text), (first.page, first.text), "{c}, dark: {dark}");
            }
        }
    }

    #[test]
    fn buttons_have_the_theme_colour() {
        for (name, chosen, t) in all() {
            let off = (hue(t.accent) - hue(chosen) + 540.0).rem_euclid(360.0) - 180.0;
            assert!(off.abs() < 4.0, "{name}: {off} degrees off");
            assert!(strength(t.accent) > 0.07, "{name}: {:?} is pale", t.accent);
        }
    }

    #[test]
    fn everything_on_it_can_be_read() {
        for (name, _, t) in all() {
            for (what, c, least) in [
                ("text", t.text, 9.0),
                ("muted", t.muted, 5.0),
                ("accent", t.accent, 4.5),
                ("good", t.good, 4.5),
                ("bad", t.bad, 4.5),
                ("warn", t.warn, 4.5),
            ] {
                let have = contrast(c, t.page);
                assert!(have >= least, "{name}: {what} has {have:.1}");
                let have = contrast(c, t.picked);
                assert!(have >= 4.5, "{name}: {what} has {have:.1} where a row is selected");
            }
            let have = contrast(t.on_accent, t.accent);
            assert!(have >= 4.5, "{name}: a button's text has {have:.1}");
        }
    }

    #[test]
    fn what_is_chosen_stands_out() {
        for (name, _, t) in all() {
            let have = contrast(t.picked, t.page);
            assert!(have >= 1.3, "{name}: {have:.2}");
        }
    }

    #[test]
    fn what_to_do_next_does_not_look_like_deleting() {
        for (name, _, t) in all() {
            let have = apart(t.accent, t.bad);
            assert!(have > 0.075, "{name}: {have:.3}");
        }
    }

    #[test]
    fn two_letters_stand_for_a_program_without_a_sign() {
        for (name, sign) in [
            ("Go", "Go"),
            ("rust", "Ru"),
            ("7zip", "7z"),
            ("R", "R"),
            ("c++", "C"),
            ("中文工具", "中"),
            ("", ""),
            ("@angular/cli", "An"),
        ] {
            assert_eq!(letters(name), sign);
        }
    }
}
