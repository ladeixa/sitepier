use ratatui::backend::TestBackend;
use ratatui::style::{Color, Modifier};
use ratatui::Terminal;
use tempfile::tempdir;

use sitepier::app::SitePierApp;
use sitepier::config::ThemeConfig;
use sitepier::tui::state::{FocusPane, Modal, SettingsState, TuiState};
use sitepier::tui::theme::{parse_terminal_color, Theme, THEME_PRESETS};
use sitepier::tui::widgets::render;
use sitepier::utils::xdg::XdgPaths;

fn is_terminal_native(color: Color) -> bool {
    matches!(color, Color::Reset | Color::Indexed(_))
}

fn assert_theme_is_terminal_native(theme: &Theme) {
    assert_eq!(
        theme.background,
        Color::Reset,
        "preset '{}' background must be Color::Reset for transparency",
        theme.name
    );
    assert_eq!(
        theme.surface,
        Color::Reset,
        "preset '{}' surface must be Color::Reset for transparency",
        theme.name
    );
    assert_eq!(
        theme.text,
        Color::Reset,
        "preset '{}' text must inherit terminal foreground (Color::Reset)",
        theme.name
    );

    for (label, c) in [
        ("primary", theme.primary),
        ("secondary", theme.secondary),
        ("accent", theme.accent),
        ("muted", theme.muted),
        ("success", theme.success),
        ("warning", theme.warning),
        ("error", theme.error),
        ("border", theme.border),
        ("focus_border", theme.focus_border),
    ] {
        assert!(
            is_terminal_native(c),
            "preset '{}' color '{}' must be terminal-native (Reset or Indexed), got {:?}",
            theme.name,
            label,
            c
        );
    }
}

#[test]
fn all_theme_presets_use_terminal_native_colors_and_reset_backgrounds() {
    for preset in THEME_PRESETS {
        let theme = Theme::preset(preset);
        assert_theme_is_terminal_native(&theme);
    }

    // Default theme uses pure ANSI 0..=15 + Color::Reset.
    let default_theme = Theme::from_config(&ThemeConfig::default());
    assert_eq!(default_theme.name, "terminal");
    assert_eq!(default_theme.background, Color::Reset);
    assert_eq!(default_theme.surface, Color::Reset);
    assert_eq!(default_theme.text, Color::Reset);
    assert!(matches!(default_theme.primary, Color::Indexed(0..=15)));
    assert!(matches!(default_theme.error, Color::Indexed(0..=15)));

    // Verified End4Dots Material 3 indexed slots preset (243 primary, 244 error, 245 outlineVariant).
    let mat = Theme::preset("terminal-material");
    assert_eq!(mat.primary, Color::Indexed(243));
    assert_eq!(mat.error, Color::Indexed(244));
    assert_eq!(mat.border, Color::Indexed(245));
    assert_eq!(mat.background, Color::Reset);

    // Hardcoded RGB hex overrides are rejected; terminal-native overrides work.
    assert_eq!(parse_terminal_color("#82B1FF"), None);
    assert_eq!(parse_terminal_color("reset"), Some(Color::Reset));
    assert_eq!(parse_terminal_color("4"), Some(Color::Indexed(4)));
    assert_eq!(
        parse_terminal_color("indexed(243)"),
        Some(Color::Indexed(243))
    );
    assert_eq!(parse_terminal_color("cyan"), Some(Color::Indexed(6)));

    // Legacy preset names from old configs gracefully inherit terminal colors.
    let legacy = Theme::preset("material-dark");
    assert_theme_is_terminal_native(&legacy);
    assert_eq!(legacy.name, "terminal");
}

#[test]
fn tui_renders_sitepier_branding_transparent_backgrounds_and_distinct_focus() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let app = SitePierApp::with_xdg(xdg, vec![]).unwrap();
    let state = TuiState::new(app);

    let backend = TestBackend::new(110, 32);
    let mut terminal = Terminal::new(backend).unwrap();
    terminal.draw(|f| render(f, &state)).unwrap();

    let buf = terminal.backend().buffer();
    let mut screen = String::new();
    let mut saw_focused_selected_cell = false;
    let mut saw_unselected_item_cell = false;
    let mut saw_focused_border = false;
    let mut saw_unfocused_border = false;

    for y in 0..buf.area.height {
        let mut row_text = String::new();
        for x in 0..buf.area.width {
            let cell = &buf[(x, y)];
            assert_eq!(
                cell.bg,
                Color::Reset,
                "cell ({x}, {y}) painted non-transparent background {:?}; must be Color::Reset",
                cell.bg
            );
            assert!(
                is_terminal_native(cell.fg),
                "cell ({x}, {y}) used non-terminal-native fg {:?}",
                cell.fg
            );
            if cell.symbol() == "╭" {
                if cell.fg == state.theme.focus_border {
                    saw_focused_border = true;
                } else if cell.fg == state.theme.border {
                    saw_unfocused_border = true;
                }
            }
            row_text.push_str(cell.symbol());
        }
        if row_text.contains("▸") && row_text.contains("Monkeytype") {
            // Find the 'M' of selected Monkeytype row and verify bold primary highlight.
            if let Some(col) = row_text.find('M') {
                let c = &buf[(col as u16, y)];
                if c.fg == state.theme.primary && c.modifier.contains(Modifier::BOLD) {
                    saw_focused_selected_cell = true;
                }
            }
        }
        if !row_text.contains("▸")
            && row_text.contains("YouTube")
            && row_text.contains("[Available]")
        {
            if let Some(col) = row_text.find('Y') {
                let c = &buf[(col as u16, y)];
                if c.fg == Color::Reset && !c.modifier.contains(Modifier::BOLD) {
                    saw_unselected_item_cell = true;
                }
            }
        }
        screen.push_str(&row_text);
        screen.push('\n');
    }

    assert!(
        screen.contains("SITEPIER"),
        "TUI header should display SITEPIER branding:\n{screen}"
    );
    assert!(
        !screen.to_ascii_lowercase().contains("webforge"),
        "TUI should not contain legacy branding:\n{screen}"
    );
    for app_name in [
        "YouTube",
        "YouTube Music",
        "WhatsApp",
        "Outlook",
        "Monkeytype",
    ] {
        assert!(
            screen.contains(app_name),
            "TUI should display predefined app '{app_name}'"
        );
    }

    assert!(
        saw_focused_selected_cell,
        "selected catalog item must be visually distinct (primary + bold)"
    );
    assert!(
        saw_unselected_item_cell,
        "unselected catalog items must use default foreground without bold noise"
    );
    assert!(
        saw_focused_border && saw_unfocused_border,
        "focused and unfocused panel borders must be distinguishable"
    );
}

#[test]
fn modals_preserve_terminal_transparency_and_native_colors() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let app = SitePierApp::with_xdg(xdg, vec![]).unwrap();
    let mut state = TuiState::new(app);
    state.focus = FocusPane::Catalog;

    let modals = [
        Modal::Help,
        Modal::Details {
            app_id: "youtube".to_string(),
        },
        Modal::Settings(SettingsState::default()),
    ];

    let backend = TestBackend::new(110, 32);
    let mut terminal = Terminal::new(backend).unwrap();

    for modal in modals {
        state.modal = modal;
        terminal.draw(|f| render(f, &state)).unwrap();
        let buf = terminal.backend().buffer();
        for y in 0..buf.area.height {
            for x in 0..buf.area.width {
                let cell = &buf[(x, y)];
                assert_eq!(
                    cell.bg,
                    Color::Reset,
                    "modal cell ({x}, {y}) must preserve transparent Color::Reset background"
                );
                assert!(
                    is_terminal_native(cell.fg),
                    "modal cell ({x}, {y}) must use terminal-native fg, got {:?}",
                    cell.fg
                );
            }
        }
    }
}
