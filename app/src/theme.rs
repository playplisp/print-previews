//! Theme tokens. Dark follows playplisp.com's "Vaporwave: Neon Arcade" theme; light is its
//! daylight sibling. Easy Read swaps the display fonts for Atkinson Hyperlegible, raises
//! contrast and type size, and drops the glow. See docs/DESIGN.md §7.

use gpui::{rgb, Hsla, WindowAppearance};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Dark,
    Light,
}

impl Mode {
    pub fn from_appearance(a: WindowAppearance) -> Self {
        match a {
            WindowAppearance::Dark | WindowAppearance::VibrantDark => Mode::Dark,
            WindowAppearance::Light | WindowAppearance::VibrantLight => Mode::Light,
        }
    }
}

#[derive(Clone, Debug)]
#[allow(dead_code)] // mode, easy_read and accent_ink are used by the wizard and toolbar in M2
pub struct Theme {
    pub mode: Mode,
    pub easy_read: bool,
    pub bg: Hsla,
    pub surface: Hsla,
    pub surface_2: Hsla,
    pub well_top: Hsla,
    pub well_bottom: Hsla,
    pub line: Hsla,
    pub line_strong: Hsla,
    pub text: Hsla,
    pub text_muted: Hsla,
    /// Cyan in Neon Arcade.
    pub accent: Hsla,
    pub accent_ink: Hsla,
    /// Hot pink.
    pub hot: Hsla,
    pub font_ui: &'static str,
    pub font_display: &'static str,
    pub font_lcd: &'static str,
    /// Base text size in px.
    pub text_size: f32,
    pub radius: f32,
}

fn c(hex: u32) -> Hsla {
    rgb(hex).into()
}

impl Theme {
    pub fn new(mode: Mode, easy_read: bool) -> Self {
        let mut t = match mode {
            Mode::Dark => Theme {
                mode,
                easy_read,
                bg: c(0x0A0614),
                surface: c(0x160D2B),
                surface_2: c(0x1C1136),
                well_top: c(0x241645),
                well_bottom: c(0x110A21),
                line: c(0x2C1B52),
                line_strong: c(0x3E2670),
                text: c(0xF0FBFF),
                text_muted: c(0x8FA6C9),
                accent: c(0x00E5FF),
                accent_ink: c(0x021018),
                hot: c(0xFF2E97),
                font_ui: "Rubik",
                font_display: "Righteous",
                font_lcd: "VT323",
                text_size: 14.0,
                radius: 6.0,
            },
            Mode::Light => Theme {
                mode,
                easy_read,
                bg: c(0xF4F1FB),
                surface: c(0xFFFFFF),
                surface_2: c(0xEDE7FA),
                well_top: c(0xFBFAFE),
                well_bottom: c(0xE6E0F3),
                line: c(0xDCD3F0),
                line_strong: c(0xB9A9E0),
                text: c(0x150B2E),
                text_muted: c(0x5D5480),
                accent: c(0x007C8F),
                accent_ink: c(0xFFFFFF),
                hot: c(0xD1166E),
                font_ui: "Rubik",
                font_display: "Righteous",
                font_lcd: "VT323",
                text_size: 14.0,
                radius: 6.0,
            },
        };
        if easy_read {
            t.font_ui = "Atkinson Hyperlegible";
            t.font_display = "Atkinson Hyperlegible";
            t.font_lcd = "Atkinson Hyperlegible";
            t.text_size = 17.0;
            t.text_muted = t.text.opacity(0.82);
            t.line = t.line_strong;
        }
        t
    }
}

/// The bundled fonts. All are SIL Open Font License 1.1 (licences beside them in assets/fonts).
pub const FONTS: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Rubik-Variable.ttf"),
    include_bytes!("../assets/fonts/Righteous-Regular.ttf"),
    include_bytes!("../assets/fonts/VT323-Regular.ttf"),
    include_bytes!("../assets/fonts/AtkinsonHyperlegible-Regular.ttf"),
    include_bytes!("../assets/fonts/AtkinsonHyperlegible-Bold.ttf"),
];
