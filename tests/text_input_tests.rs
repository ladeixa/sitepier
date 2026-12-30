use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use tempfile::tempdir;

use sitepier::app::SitePierApp;
use sitepier::tui::clipboard::{Clipboard, MemoryClipboard};
use sitepier::tui::events::{handle_key, handle_paste};
use sitepier::tui::input::{InputOutcome, TextInput};
use sitepier::tui::state::{AppFormState, FocusPane, Modal, TuiState};
use sitepier::tui::theme::Theme;
use sitepier::utils::xdg::XdgPaths;

fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

fn key_mod(code: KeyCode, mods: KeyModifiers) -> KeyEvent {
    KeyEvent::new(code, mods)
}

#[test]
fn cursor_movement_insertion_and_line_editing() {
    let mut cb = MemoryClipboard::new();
    let mut input = TextInput::new("hello world");

    // Ctrl+A moves to beginning; typing inserts at start (not appending).
    assert_eq!(
        input.handle_key(key_mod(KeyCode::Char('a'), KeyModifiers::CONTROL), &mut cb),
        InputOutcome::Consumed
    );
    assert_eq!(input.cursor_byte(), 0);
    input.handle_key(key(KeyCode::Char('!')), &mut cb);
    assert_eq!(input.value(), "!hello world");

    // Ctrl+E moves to end; Backspace deletes last char.
    input.handle_key(key_mod(KeyCode::Char('e'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.cursor_byte(), input.value().len());
    input.handle_key(key(KeyCode::Backspace), &mut cb);
    assert_eq!(input.value(), "!hello worl");

    // Home + Delete removes leading '!'.
    input.handle_key(key(KeyCode::Home), &mut cb);
    input.handle_key(key(KeyCode::Delete), &mut cb);
    assert_eq!(input.value(), "hello worl");

    // End + type 'd' restores "hello world".
    input.handle_key(key(KeyCode::End), &mut cb);
    input.handle_key(key(KeyCode::Char('d')), &mut cb);
    assert_eq!(input.value(), "hello world");

    // Move to middle and test Ctrl+K (delete to end) then Ctrl+Z (undo) then Ctrl+U (delete to start).
    input.handle_key(key_mod(KeyCode::Left, KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.cursor_byte(), 6);
    input.handle_key(key_mod(KeyCode::Char('k'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "hello ");

    // Undo restores "hello world".
    input.handle_key(key_mod(KeyCode::Char('z'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "hello world");

    // Ctrl+U deletes from cursor to beginning.
    input.handle_key(key_mod(KeyCode::Char('u'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "world");
    assert_eq!(input.cursor_byte(), 0);
}

#[test]
fn word_movement_and_word_deletion_shortcuts() {
    let mut cb = MemoryClipboard::new();
    let mut input = TextInput::new("one two three four");

    // Ctrl+Left moves word by word.
    input.handle_key(key_mod(KeyCode::Left, KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.cursor_byte(), 14); // before "four"
    input.handle_key(key_mod(KeyCode::Left, KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.cursor_byte(), 8); // before "three"

    // Ctrl+Right jumps forward to next word.
    input.handle_key(key_mod(KeyCode::Right, KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.cursor_byte(), 14); // before "four"

    // Ctrl+W deletes previous word ("three ").
    input.handle_key(key_mod(KeyCode::Char('w'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "one two four");

    // End, then Ctrl+Backspace deletes "four".
    input.handle_key(key(KeyCode::End), &mut cb);
    input.handle_key(key_mod(KeyCode::Backspace, KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "one two ");

    // Alt+Backspace deletes "two ".
    input.handle_key(key_mod(KeyCode::Backspace, KeyModifiers::ALT), &mut cb);
    assert_eq!(input.value(), "one ");
}

#[test]
fn character_word_and_line_selection_with_replacement_and_clipboard() {
    let mut cb = MemoryClipboard::new();
    let mut input = TextInput::new("alpha beta gamma");

    // Shift+Left selects "ma".
    input.handle_key(key_mod(KeyCode::Left, KeyModifiers::SHIFT), &mut cb);
    input.handle_key(key_mod(KeyCode::Left, KeyModifiers::SHIFT), &mut cb);
    assert_eq!(input.selected_text(), Some("ma"));

    // Ctrl+Shift+Left extends selection to start of "gamma".
    input.handle_key(
        key_mod(KeyCode::Left, KeyModifiers::CONTROL | KeyModifiers::SHIFT),
        &mut cb,
    );
    assert_eq!(input.selected_text(), Some("gamma"));

    // Ctrl+C copies selection without modifying text.
    assert_eq!(
        input.handle_key(key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL), &mut cb),
        InputOutcome::Copied
    );
    assert_eq!(cb.get_text().as_deref(), Some("gamma"));
    assert_eq!(input.value(), "alpha beta gamma");

    // Typing replaces the active selection.
    input.handle_key(key(KeyCode::Char('Z')), &mut cb);
    assert_eq!(input.value(), "alpha beta Z");
    assert!(!input.has_selection());

    // Shift+Home selects entire line; Ctrl+X cuts it.
    input.handle_key(key_mod(KeyCode::Home, KeyModifiers::SHIFT), &mut cb);
    assert_eq!(input.selected_text(), Some("alpha beta Z"));
    input.handle_key(key_mod(KeyCode::Char('x'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "");
    assert_eq!(cb.get_text().as_deref(), Some("alpha beta Z"));

    // Ctrl+V pastes clipboard text back.
    input.handle_key(key_mod(KeyCode::Char('v'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "alpha beta Z");

    // Shift+End from start selects all, then paste replaces.
    input.handle_key(key(KeyCode::Home), &mut cb);
    input.handle_key(key_mod(KeyCode::End, KeyModifiers::SHIFT), &mut cb);
    cb.set_text("replaced");
    input.handle_key(key_mod(KeyCode::Char('v'), KeyModifiers::CONTROL), &mut cb);
    assert_eq!(input.value(), "replaced");
}

#[test]
fn unicode_multibyte_editing_and_horizontal_scrolling() {
    let mut cb = MemoryClipboard::new();
    let mut input = TextInput::new("café 🚀 日本語");

    // Move left across multibyte characters without panicking.
    input.handle_key(key(KeyCode::Left), &mut cb);
    input.handle_key(key(KeyCode::Left), &mut cb);
    input.handle_key(key(KeyCode::Char('★')), &mut cb);
    assert_eq!(input.value(), "café 🚀 日★本語");

    // Ctrl+Right jumps across multibyte word + non-word emoji to start of CJK word.
    input.handle_key(key(KeyCode::Home), &mut cb);
    input.handle_key(key_mod(KeyCode::Right, KeyModifiers::CONTROL), &mut cb);
    input.handle_key(key_mod(KeyCode::Right, KeyModifiers::SHIFT), &mut cb);
    assert_eq!(input.selected_text(), Some("日"));

    // Navigate back across space to select and delete the 4-byte emoji cleanly.
    input.handle_key(key(KeyCode::Left), &mut cb);
    input.handle_key(key(KeyCode::Left), &mut cb);
    input.handle_key(key_mod(KeyCode::Left, KeyModifiers::SHIFT), &mut cb);
    assert_eq!(input.selected_text(), Some("🚀"));
    input.handle_key(key(KeyCode::Backspace), &mut cb);
    assert_eq!(input.value(), "café  日★本語");

    // Long-line horizontal scrolling shows left indicator `‹` when cursor is at the end.
    let long = TextInput::new("https://example.com/very/long/path/to/application/icon.svg");
    let theme = Theme::preset("terminal");
    let spans = long.render_spans(20, true, &theme);
    let rendered: String = spans.iter().map(|s| s.content.as_ref()).collect();
    assert!(
        rendered.starts_with('‹'),
        "long scrolled line should show left overflow marker: {rendered}"
    );
    assert!(
        rendered.contains("icon.svg"),
        "viewport should scroll to keep cursor at end visible: {rendered}"
    );
    assert!(long.effective_scroll_col(20) > 0);
}

#[test]
fn tui_integration_bracketed_paste_and_existing_navigation_preserved() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let app = SitePierApp::with_xdg(xdg, vec![]).unwrap();
    let mut state = TuiState::new(app);
    let mut cb = MemoryClipboard::new();

    // '/' focuses search, typing 'yt' filters to YouTube, Ctrl+U clears search.
    handle_key(&mut state, key(KeyCode::Char('/')), &mut cb);
    assert_eq!(state.focus, FocusPane::Search);
    handle_paste(&mut state, "yt\n");
    assert_eq!(state.search_query(), "yt");
    assert_eq!(state.active_app_id().as_deref(), Some("youtube"));

    // Ctrl+C with selection copies and does NOT quit!
    handle_key(
        &mut state,
        key_mod(KeyCode::Home, KeyModifiers::SHIFT),
        &mut cb,
    );
    handle_key(
        &mut state,
        key_mod(KeyCode::Char('c'), KeyModifiers::CONTROL),
        &mut cb,
    );
    assert!(!state.should_quit);
    assert_eq!(cb.get_text().as_deref(), Some("yt"));

    // Esc exits search back to Catalog.
    handle_key(&mut state, key(KeyCode::Esc), &mut cb);
    assert_eq!(state.focus, FocusPane::Catalog);

    // Open Add Custom Website form, tab to Icon Source (field 4), and bracket-paste multiline SVG.
    state.modal = Modal::AppForm(Box::new(AppFormState::new_custom()));
    for _ in 0..4 {
        handle_key(&mut state, key(KeyCode::Tab), &mut cb);
    }
    let multiline_svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\" fill=\"currentColor\">\n  <path d=\"M4 4h16v16H4z\"/>\n</svg>";
    handle_paste(&mut state, multiline_svg);

    if let Modal::AppForm(form) = &state.modal {
        assert_eq!(form.active_field, 4);
        assert_eq!(form.icon_source.value(), multiline_svg);
        assert!(matches!(
            form.icon_validation,
            sitepier::tui::state::IconValidationState::Valid(_)
        ));
    } else {
        panic!("expected AppForm modal to stay open");
    }
}
