use ratatui::style::{Color, Modifier, Style};

use crate::config::ThemeConfig;

/// Terminal-native theme presets (all inherit the terminal's palette and background transparency).
///
/// - `terminal`: Default. Uses `Color::Reset` and standard ANSI slots `Indexed(0..=15)`,
///   automatically inheriting dynamic palettes (e.g. Kitty / End4Dots `$term0..$term15`) and
///   working consistently on every Linux terminal.
/// - `terminal-material`: Uses `Color::Reset`, ANSI slots, and End4Dots' verified Material 3
///   256-color slots (`Indexed(243)` primary, `Indexed(244)` error, `Indexed(245)` outlineVariant),
///   which fall back cleanly to neutral mid-greys in unthemed 256-color terminals.
/// - `terminal-minimal`: Low-visual-noise monochrome-leaning terminal palette.
/// - `terminal-contrast`: Higher-emphasis ANSI palette while preserving transparent backgrounds.
pub const THEME_PRESETS: &[&str] = &[
    "terminal",
    "terminal-material",
    "terminal-minimal",
    "terminal-contrast",
];

/// Terminal-native semantic color palette for SitePier.
///
/// Never hardcodes RGB values or opaque backgrounds; all colors resolve through the host
/// terminal's active palette so live palette updates (such as wallpaper theming via OSC 4)
/// take effect immediately without restarting SitePier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Theme {
    pub name: String,
    pub primary: Color,
    pub secondary: Color,
    pub accent: Color,
    pub background: Color,
    pub surface: Color,
    pub text: Color,
    pub muted: Color,
    pub success: Color,
    pub warning: Color,
    pub error: Color,
    pub border: Color,
    pub focus_border: Color,
    pub dim_unfocused_borders: bool,
}

impl Theme {
    pub fn from_config(cfg: &ThemeConfig) -> Self {
        let mut theme = Self::preset(&cfg.preset);
        if let Some(c) = cfg.primary.as_deref().and_then(parse_terminal_color) {
            theme.primary = c;
            theme.focus_border = c;
        }
        if let Some(c) = cfg.secondary.as_deref().and_then(parse_terminal_color) {
            theme.secondary = c;
        }
        if let Some(c) = cfg.accent.as_deref().and_then(parse_terminal_color) {
            theme.accent = c;
        }
        if let Some(c) = cfg.background.as_deref().and_then(parse_terminal_color) {
            theme.background = c;
        }
        if let Some(c) = cfg.surface.as_deref().and_then(parse_terminal_color) {
            theme.surface = c;
        }
        if let Some(c) = cfg.text.as_deref().and_then(parse_terminal_color) {
            theme.text = c;
        }
        if let Some(c) = cfg.muted.as_deref().and_then(parse_terminal_color) {
            theme.muted = c;
        }
        if let Some(c) = cfg.success.as_deref().and_then(parse_terminal_color) {
            theme.success = c;
        }
        if let Some(c) = cfg.warning.as_deref().and_then(parse_terminal_color) {
            theme.warning = c;
        }
        if let Some(c) = cfg.error.as_deref().and_then(parse_terminal_color) {
            theme.error = c;
        }
        if let Some(c) = cfg.border.as_deref().and_then(parse_terminal_color) {
            theme.border = c;
        }
        theme
    }

    pub fn preset(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "terminal-material" => Self {
                name: "terminal-material".to_string(),
                // Verified End4Dots Material 3 terminal slots (kitty-theme.conf & sequences.txt):
                // 243 = $primary, 244 = $error, 245 = $outlineVariant.
                primary: Color::Indexed(243),
                secondary: Color::Indexed(6),
                accent: Color::Indexed(5),
                background: Color::Reset,
                surface: Color::Reset,
                text: Color::Reset,
                muted: Color::Indexed(8),
                success: Color::Indexed(2),
                warning: Color::Indexed(3),
                error: Color::Indexed(244),
                border: Color::Indexed(245),
                focus_border: Color::Indexed(243),
                dim_unfocused_borders: false,
            },
            "terminal-minimal" => Self {
                name: "terminal-minimal".to_string(),
                primary: Color::Reset,
                secondary: Color::Indexed(8),
                accent: Color::Indexed(4),
                background: Color::Reset,
                surface: Color::Reset,
                text: Color::Reset,
                muted: Color::Indexed(8),
                success: Color::Indexed(2),
                warning: Color::Indexed(3),
                error: Color::Indexed(1),
                border: Color::Indexed(8),
                focus_border: Color::Reset,
                dim_unfocused_borders: true,
            },
            "terminal-contrast" | "high-contrast" => Self {
                name: "terminal-contrast".to_string(),
                primary: Color::Indexed(12),
                secondary: Color::Indexed(14),
                accent: Color::Indexed(13),
                background: Color::Reset,
                surface: Color::Reset,
                text: Color::Reset,
                muted: Color::Indexed(8),
                success: Color::Indexed(10),
                warning: Color::Indexed(11),
                error: Color::Indexed(9),
                border: Color::Indexed(8),
                focus_border: Color::Indexed(12),
                dim_unfocused_borders: false,
            },
            _ => Self {
                // Default: pure ANSI 0..=15 + Color::Reset (transparent background,
                // inherits terminal foreground and dynamic ANSI palette).
                name: "terminal".to_string(),
                primary: Color::Indexed(4),
                secondary: Color::Indexed(6),
                accent: Color::Indexed(5),
                background: Color::Reset,
                surface: Color::Reset,
                text: Color::Reset,
                muted: Color::Indexed(8),
                success: Color::Indexed(2),
                warning: Color::Indexed(3),
                error: Color::Indexed(1),
                border: Color::Indexed(8),
                focus_border: Color::Indexed(4),
                dim_unfocused_borders: true,
            },
        }
    }

    pub fn base(&self) -> Style {
        Style::default().fg(self.text).bg(self.background)
    }

    pub fn surface(&self) -> Style {
        Style::default().fg(self.text).bg(self.surface)
    }

    pub fn title(&self) -> Style {
        Style::default()
            .fg(self.primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn section_title(&self, focused: bool) -> Style {
        if focused {
            Style::default()
                .fg(self.primary)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(self.muted)
        }
    }

    pub fn border(&self, focused: bool) -> Style {
        if focused {
            Style::default().fg(self.focus_border)
        } else if self.dim_unfocused_borders {
            Style::default().fg(self.border).add_modifier(Modifier::DIM)
        } else {
            Style::default().fg(self.border)
        }
    }

    /// Distinguish selected list items through color and weight while keeping the
    /// terminal background transparent (`Color::Reset`).
    pub fn selected_row(&self, focused: bool) -> Style {
        if focused {
            Style::default()
                .fg(self.primary)
                .bg(self.surface)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(self.text).bg(self.surface)
        }
    }

    pub fn item_name(&self, selected: bool, focused: bool) -> Style {
        if selected && focused {
            Style::default()
                .fg(self.primary)
                .add_modifier(Modifier::BOLD)
        } else if selected {
            Style::default().fg(self.text).add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(self.text)
        }
    }

    pub fn keycap(&self) -> Style {
        Style::default()
            .fg(self.primary)
            .add_modifier(Modifier::BOLD)
    }

    pub fn muted(&self) -> Style {
        Style::default().fg(self.muted)
    }

    pub fn badge_installed(&self) -> Style {
        Style::default().fg(self.success)
    }

    pub fn badge_available(&self) -> Style {
        Style::default().fg(self.muted)
    }

    pub fn badge_warning(&self) -> Style {
        Style::default().fg(self.warning)
    }

    pub fn badge_error(&self) -> Style {
        Style::default().fg(self.error).add_modifier(Modifier::BOLD)
    }

    pub fn badge_match(&self) -> Style {
        Style::default().fg(self.secondary)
    }
}

/// Parse a terminal-native color specification for optional TOML overrides.
///
/// Accepts:
/// - `"reset"` / `"default"` -> `Color::Reset`
/// - `"0"`..=`"255"` or `"indexed(N)"` -> `Color::Indexed(N)`
/// - Standard ANSI color names (`"black"`, `"red"`, `"green"`, `"yellow"`, `"blue"`,
///   `"magenta"`, `"cyan"`, `"white"`, `"gray"` / `"dark-gray"`, `"bright-*"`)
///
/// Hardcoded `#RRGGBB` values are intentionally not parsed so the terminal palette remains
/// the single source of truth.
pub fn parse_terminal_color(spec: &str) -> Option<Color> {
    let norm = spec.trim().to_ascii_lowercase();
    if norm.is_empty() {
        return None;
    }

    if matches!(norm.as_str(), "reset" | "default" | "transparent") {
        return Some(Color::Reset);
    }

    if let Ok(idx) = norm.parse::<u8>() {
        return Some(Color::Indexed(idx));
    }

    if let Some(inner) = norm
        .strip_prefix("indexed(")
        .and_then(|s| s.strip_suffix(')'))
    {
        if let Ok(idx) = inner.trim().parse::<u8>() {
            return Some(Color::Indexed(idx));
        }
    }

    match norm.as_str() {
        "black" => Some(Color::Indexed(0)),
        "red" => Some(Color::Indexed(1)),
        "green" => Some(Color::Indexed(2)),
        "yellow" => Some(Color::Indexed(3)),
        "blue" => Some(Color::Indexed(4)),
        "magenta" => Some(Color::Indexed(5)),
        "cyan" => Some(Color::Indexed(6)),
        "white" | "gray" => Some(Color::Indexed(7)),
        "dark-gray" | "darkgray" | "bright-black" | "muted" => Some(Color::Indexed(8)),
        "bright-red" | "light-red" => Some(Color::Indexed(9)),
        "bright-green" | "light-green" => Some(Color::Indexed(10)),
        "bright-yellow" | "light-yellow" => Some(Color::Indexed(11)),
        "bright-blue" | "light-blue" => Some(Color::Indexed(12)),
        "bright-magenta" | "light-magenta" => Some(Color::Indexed(13)),
        "bright-cyan" | "light-cyan" => Some(Color::Indexed(14)),
        "bright-white" => Some(Color::Indexed(15)),
        _ => None,
    }
}
