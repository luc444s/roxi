//! Built-in colour themes.
//!
//! Three themes are available: Catppuccin Mocha, Nord Dark and a monochrome
//! black-and-white theme. The theme is chosen with the `ROXI_THEME` environment
//! variable; Catppuccin Mocha is the default.

use super::ansi::{Color, ColorMode, Style};

/// Identifier of a built-in theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeKind {
    #[default]
    CatppuccinMocha,
    NordDark,
    Mono,
}

impl ThemeKind {
    /// Built-in themes in picker order.
    pub const ALL: [Self; 3] = [Self::CatppuccinMocha, Self::NordDark, Self::Mono];

    /// Human-readable name shown in the theme picker.
    pub const fn label(self) -> &'static str {
        match self {
            Self::CatppuccinMocha => "Catppuccin Mocha",
            Self::NordDark => "Nord Dark",
            Self::Mono => "Blanco y negro",
        }
    }

    /// Short description shown next to the theme name.
    pub const fn summary(self) -> &'static str {
        match self {
            Self::CatppuccinMocha => "default · malva y amarillo",
            Self::NordDark => "azul hielo y amarillo",
            Self::Mono => "negro y blanco puros",
        }
    }

    /// Canonical name used in documentation and `ROXI_THEME`.
    pub const fn name(self) -> &'static str {
        match self {
            Self::CatppuccinMocha => "catppuccin-mocha",
            Self::NordDark => "nord-dark",
            Self::Mono => "mono",
        }
    }

    /// Parse a theme name or alias, case-insensitively.
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase().replace('_', "-");
        match normalized.as_str() {
            "catppuccin-mocha" | "catppuccin" | "mocha" => Some(Self::CatppuccinMocha),
            "nord-dark" | "nord" => Some(Self::NordDark),
            "mono" | "monochrome" | "bw" | "black-and-white" | "black-white" | "blanco-y-negro"
            | "blanco-negro" => Some(Self::Mono),
            _ => None,
        }
    }

    /// Select the theme from `ROXI_THEME`, falling back to Catppuccin Mocha.
    pub fn from_env() -> Self {
        std::env::var("ROXI_THEME")
            .ok()
            .and_then(|value| Self::parse(&value))
            .unwrap_or_default()
    }

    /// Background colour used before Roxi paints its first frame (for
    /// example as the host terminal's background, avoiding a flash).
    pub const fn background_rgb(self) -> (u8, u8, u8) {
        match self {
            Self::CatppuccinMocha => (0x1e, 0x1e, 0x2e),
            Self::NordDark => (0x2e, 0x34, 0x40),
            Self::Mono => (0, 0, 0),
        }
    }

    /// Background colour as `rrggbb`, the syntax used by `foot --override`.
    pub fn background_hex(self) -> String {
        let (r, g, b) = self.background_rgb();
        format!("{r:02x}{g:02x}{b:02x}")
    }
}

/// Visual theme, instantiated either with 16-colour ANSI or 24-bit colours.
#[derive(Debug, Clone, Copy)]
pub struct Theme {
    /// Full-screen base style (foreground text colour plus theme background).
    pub background: Style,
    pub title: Style,
    pub subtitle: Style,
    pub muted: Style,
    pub divider: Style,
    pub prompt: Style,
    pub selected: Style,
    pub selected_highlight: Style,
    pub selected_detail: Style,
    pub match_highlight: Style,
    pub detail: Style,
    pub cursor: Style,
    pub key: Style,
}

impl Theme {
    /// Build the default theme (Catppuccin Mocha) for `mode`.
    pub fn new(mode: ColorMode) -> Self {
        Self::with_kind(ThemeKind::default(), mode)
    }

    /// Build a specific built-in theme for the detected colour mode.
    pub fn with_kind(kind: ThemeKind, mode: ColorMode) -> Self {
        match kind {
            ThemeKind::CatppuccinMocha => catppuccin_mocha(mode),
            ThemeKind::NordDark => nord_dark(mode),
            ThemeKind::Mono => monochrome(mode),
        }
    }
}

fn catppuccin_mocha(mode: ColorMode) -> Theme {
    match mode {
        ColorMode::TrueColor => {
            // Catppuccin Mocha palette.
            let base = Color::Rgb(0x1e, 0x1e, 0x2e);
            let surface1 = Color::Rgb(0x45, 0x47, 0x5a);
            let surface2 = Color::Rgb(0x58, 0x5b, 0x70);
            let text = Color::Rgb(0xcd, 0xd6, 0xf4);
            let subtext0 = Color::Rgb(0xa6, 0xad, 0xc8);
            let overlay1 = Color::Rgb(0x7f, 0x84, 0x9c);
            let mauve = Color::Rgb(0xcb, 0xa6, 0xf7);
            let yellow = Color::Rgb(0xf9, 0xe2, 0xaf);
            Theme {
                background: Style::fg(text).with_bg(base),
                title: Style::fg(mauve).with_bg(base).bold(),
                subtitle: Style::fg(text).with_bg(base),
                muted: Style::fg(overlay1).with_bg(base),
                divider: Style::fg(surface2).with_bg(base),
                prompt: Style::fg(mauve).with_bg(base).bold(),
                selected: Style::fg(text).with_bg(surface1).bold(),
                selected_highlight: Style::fg(yellow).with_bg(surface1).bold(),
                selected_detail: Style::fg(subtext0).with_bg(surface1).dim(),
                match_highlight: Style::fg(yellow).with_bg(base).bold(),
                detail: Style::fg(overlay1).with_bg(base),
                cursor: Style::fg(base).with_bg(mauve).bold(),
                key: Style::fg(mauve).with_bg(base).bold(),
            }
        }
        ColorMode::Ansi => {
            let base = Color::Ansi(30); // black background (SGR 40)
            let accent = Color::Ansi(95); // bright magenta
            let selection_bg = Color::Ansi(100); // bright black
            Theme {
                background: Style::fg(Color::Ansi(97)).with_bg(base),
                title: Style::fg(accent).with_bg(base).bold(),
                subtitle: Style::fg(Color::Ansi(97)).with_bg(base),
                muted: Style::fg(Color::Ansi(90)).with_bg(base).dim(),
                divider: Style::fg(Color::Ansi(90)).with_bg(base),
                prompt: Style::fg(accent).with_bg(base).bold(),
                selected: Style::fg(Color::Ansi(97)).with_bg(selection_bg).bold(),
                selected_highlight: Style::fg(Color::Ansi(93)).with_bg(selection_bg).bold(),
                selected_detail: Style::fg(Color::Ansi(97)).with_bg(selection_bg).dim(),
                match_highlight: Style::fg(Color::Ansi(93)).with_bg(base).bold(),
                detail: Style::fg(Color::Ansi(90)).with_bg(base),
                cursor: Style::fg(Color::Ansi(30)).with_bg(accent).bold(),
                key: Style::fg(accent).with_bg(base).bold(),
            }
        }
    }
}

fn nord_dark(mode: ColorMode) -> Theme {
    match mode {
        ColorMode::TrueColor => {
            // Nord palette (Polar Night + Frost + Aurora).
            let nord0 = Color::Rgb(0x2e, 0x34, 0x40);
            let nord2 = Color::Rgb(0x43, 0x4c, 0x5e);
            let nord3 = Color::Rgb(0x4c, 0x56, 0x6a);
            let nord4 = Color::Rgb(0xd8, 0xde, 0xe9);
            let nord6 = Color::Rgb(0xec, 0xef, 0xf4);
            let nord8 = Color::Rgb(0x88, 0xc0, 0xd0);
            let nord13 = Color::Rgb(0xeb, 0xcb, 0x8b);
            let muted = Color::Rgb(0x8a, 0x94, 0xab);
            let selection_bg = nord2;
            Theme {
                background: Style::fg(nord4).with_bg(nord0),
                title: Style::fg(nord8).with_bg(nord0).bold(),
                subtitle: Style::fg(nord4).with_bg(nord0),
                muted: Style::fg(muted).with_bg(nord0),
                divider: Style::fg(nord3).with_bg(nord0),
                prompt: Style::fg(nord8).with_bg(nord0).bold(),
                selected: Style::fg(nord6).with_bg(selection_bg).bold(),
                selected_highlight: Style::fg(nord13).with_bg(selection_bg).bold(),
                selected_detail: Style::fg(nord4).with_bg(selection_bg).dim(),
                match_highlight: Style::fg(nord13).with_bg(nord0).bold(),
                detail: Style::fg(muted).with_bg(nord0),
                cursor: Style::fg(nord0).with_bg(nord8).bold(),
                key: Style::fg(nord8).with_bg(nord0).bold(),
            }
        }
        ColorMode::Ansi => {
            let base = Color::Ansi(30); // black background (SGR 40)
            let accent = Color::Ansi(96); // bright cyan
            let selection_bg = Color::Ansi(100); // bright black
            Theme {
                background: Style::fg(Color::Ansi(97)).with_bg(base),
                title: Style::fg(accent).with_bg(base).bold(),
                subtitle: Style::fg(Color::Ansi(97)).with_bg(base),
                muted: Style::fg(Color::Ansi(90)).with_bg(base).dim(),
                divider: Style::fg(Color::Ansi(90)).with_bg(base),
                prompt: Style::fg(accent).with_bg(base).bold(),
                selected: Style::fg(Color::Ansi(97)).with_bg(selection_bg).bold(),
                selected_highlight: Style::fg(Color::Ansi(93)).with_bg(selection_bg).bold(),
                selected_detail: Style::fg(Color::Ansi(97)).with_bg(selection_bg).dim(),
                match_highlight: Style::fg(Color::Ansi(93)).with_bg(base).bold(),
                detail: Style::fg(Color::Ansi(90)).with_bg(base),
                cursor: Style::fg(Color::Ansi(30)).with_bg(accent).bold(),
                key: Style::fg(accent).with_bg(base).bold(),
            }
        }
    }
}

/// Black-and-white theme: pure black background, white foreground and inverted
/// (white background, black text) selection/cursor. Both colour modes use
/// explicit colours so the background is fully painted as well.
fn monochrome(mode: ColorMode) -> Theme {
    let (bg, fg, sel_bg, sel_fg) = match mode {
        ColorMode::TrueColor => (
            Color::Rgb(0, 0, 0),
            Color::Rgb(255, 255, 255),
            Color::Rgb(255, 255, 255),
            Color::Rgb(0, 0, 0),
        ),
        ColorMode::Ansi => (
            Color::Ansi(30),
            Color::Ansi(97),
            Color::Ansi(97),
            Color::Ansi(30),
        ),
    };
    Theme {
        background: Style::fg(fg).with_bg(bg),
        title: Style::fg(fg).with_bg(bg).bold(),
        subtitle: Style::fg(fg).with_bg(bg),
        muted: Style::fg(fg).with_bg(bg).dim(),
        divider: Style::fg(fg).with_bg(bg).dim(),
        prompt: Style::fg(fg).with_bg(bg).bold(),
        selected: Style::fg(sel_fg).with_bg(sel_bg).bold(),
        selected_highlight: Style::fg(sel_fg).with_bg(sel_bg).bold().underline(),
        selected_detail: Style::fg(sel_fg).with_bg(sel_bg).dim(),
        match_highlight: Style::fg(fg).with_bg(bg).bold().underline(),
        detail: Style::fg(fg).with_bg(bg).dim(),
        cursor: Style::fg(sel_fg).with_bg(sel_bg).bold(),
        key: Style::fg(fg).with_bg(bg).bold(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_canonical_names_and_aliases() {
        assert_eq!(
            ThemeKind::parse("catppuccin-mocha"),
            Some(ThemeKind::CatppuccinMocha)
        );
        assert_eq!(
            ThemeKind::parse("  CATPPUCCIN "),
            Some(ThemeKind::CatppuccinMocha)
        );
        assert_eq!(ThemeKind::parse("mocha"), Some(ThemeKind::CatppuccinMocha));
        assert_eq!(ThemeKind::parse("nord-dark"), Some(ThemeKind::NordDark));
        assert_eq!(ThemeKind::parse("NORD"), Some(ThemeKind::NordDark));
        assert_eq!(ThemeKind::parse("mono"), Some(ThemeKind::Mono));
        assert_eq!(ThemeKind::parse("blanco_y_negro"), Some(ThemeKind::Mono));
        assert_eq!(ThemeKind::parse("bw"), Some(ThemeKind::Mono));
        assert_eq!(ThemeKind::parse("desconocido"), None);
        assert_eq!(ThemeKind::default(), ThemeKind::CatppuccinMocha);
    }

    #[test]
    fn background_hex_matches_the_painted_background() {
        assert_eq!(ThemeKind::CatppuccinMocha.background_hex(), "1e1e2e");
        assert_eq!(ThemeKind::NordDark.background_hex(), "2e3440");
        assert_eq!(ThemeKind::Mono.background_hex(), "000000");
    }

    #[test]
    fn themes_paint_their_expected_backgrounds_and_palettes() {
        let cat = Theme::with_kind(ThemeKind::CatppuccinMocha, ColorMode::TrueColor);
        assert_eq!(cat.background.bg, Some(Color::Rgb(0x1e, 0x1e, 0x2e)));
        assert_eq!(cat.title.bg, Some(Color::Rgb(0x1e, 0x1e, 0x2e)));
        assert_eq!(cat.prompt.fg, Some(Color::Rgb(0xcb, 0xa6, 0xf7)));
        assert_eq!(cat.selected.bg, Some(Color::Rgb(0x45, 0x47, 0x5a)));

        let nord = Theme::with_kind(ThemeKind::NordDark, ColorMode::TrueColor);
        assert_eq!(nord.background.bg, Some(Color::Rgb(0x2e, 0x34, 0x40)));
        assert_eq!(nord.title.bg, Some(Color::Rgb(0x2e, 0x34, 0x40)));
        assert_eq!(nord.prompt.fg, Some(Color::Rgb(0x88, 0xc0, 0xd0)));
        assert_eq!(nord.selected.bg, Some(Color::Rgb(0x43, 0x4c, 0x5e)));
        assert_eq!(nord.match_highlight.fg, Some(Color::Rgb(0xeb, 0xcb, 0x8b)));

        let mono = Theme::with_kind(ThemeKind::Mono, ColorMode::TrueColor);
        assert_eq!(mono.background.bg, Some(Color::Rgb(0, 0, 0)));
        assert_eq!(mono.background.fg, Some(Color::Rgb(255, 255, 255)));
        assert_eq!(mono.selected.bg, Some(Color::Rgb(255, 255, 255)));
        assert_eq!(mono.selected.fg, Some(Color::Rgb(0, 0, 0)));
        assert_eq!(mono.cursor.bg, Some(Color::Rgb(255, 255, 255)));
        assert!(mono.match_highlight.underline);

        let mono_ansi = Theme::with_kind(ThemeKind::Mono, ColorMode::Ansi);
        assert_eq!(mono_ansi.background.bg, Some(Color::Ansi(30)));
        assert_eq!(mono_ansi.background.fg, Some(Color::Ansi(97)));
        assert_eq!(mono_ansi.selected.bg, Some(Color::Ansi(97)));
    }
}
