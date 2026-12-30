use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

use crate::catalog::{CatalogEntry, CatalogOrigin};
use crate::installer::icons::icon_source_from_user_input;
use crate::installer::InstallOptions;
use crate::tui::clipboard::Clipboard;
use crate::tui::input::{InputOutcome, TextInput};
use crate::tui::state::{
    AliasInputMode, AliasManagerState, AppFormState, FocusPane, Modal, NoticeLevel, SettingsState,
    TuiState,
};
use crate::tui::theme::THEME_PRESETS;
use crate::utils::validation::{slugify_app_id, validate_app_name, validate_url};

/// Actions requested by the event handler that should execute on the background worker thread
/// so network requests and SVG-to-PNG conversions never freeze the TUI.
#[derive(Debug, Clone)]
pub enum AsyncJob {
    Install {
        app_id: String,
        options: InstallOptions,
    },
    UpdateAndReinstall {
        entry: Box<CatalogEntry>,
        custom_aliases: Vec<String>,
        refresh_icon: bool,
    },
}

/// Process a terminal bracketed-paste event (`Event::Paste`) into whichever text field is focused.
pub fn handle_paste(state: &mut TuiState, text: &str) {
    if state.busy_message.is_some() {
        return;
    }

    match &mut state.modal {
        Modal::None if state.focus == FocusPane::Search => {
            if state.search_input.paste(text) {
                state.catalog_selected = 0;
                state.refresh_lists();
            }
        }
        Modal::AppForm(form) => {
            let field = form.active_field;
            if let Some(input) = form.active_input_mut() {
                if input.paste(text) {
                    form.error = None;
                    if field == 4 {
                        form.refresh_icon_validation();
                    }
                }
            }
        }
        Modal::AliasManager(am) if am.input_mode != AliasInputMode::Browse => {
            if am.input.paste(text) {
                am.error = None;
            }
        }
        _ => {}
    }
}

/// Process a single keyboard event, optionally returning an asynchronous job to run in the background.
pub fn handle_key(
    state: &mut TuiState,
    key: KeyEvent,
    clipboard: &mut dyn Clipboard,
) -> Option<AsyncJob> {
    // While a background job is running, only allow Ctrl+C / q to exit cleanly; prevent concurrent mutations.
    if state.busy_message.is_some() {
        if (key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c'))
            || key.code == KeyCode::Char('q')
        {
            state.should_quit = true;
        }
        return None;
    }

    // Route event to active modal first so text inputs receive Ctrl+C (when selecting), Ctrl+V,
    // Ctrl+X, Ctrl+Z, Ctrl+A/E/U/K/W, etc. before global shortcuts.
    match &state.modal {
        Modal::None => handle_dashboard_key(state, key, clipboard),
        Modal::Help => {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                state.should_quit = true;
                return None;
            }
            if matches!(
                key.code,
                KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') | KeyCode::Enter
            ) {
                state.modal = Modal::None;
            }
            None
        }
        Modal::Details { .. } => handle_details_key(state, key),
        Modal::InstallConfirm { .. } => handle_install_modal_key(state, key),
        Modal::RemoveConfirm { .. } => handle_remove_modal_key(state, key),
        Modal::RemoveAllConfirm { .. } => handle_remove_all_modal_key(state, key),
        Modal::AppForm(_) => handle_app_form_key(state, key, clipboard),
        Modal::AliasManager(_) => handle_alias_modal_key(state, key, clipboard),
        Modal::Settings(_) => handle_settings_modal_key(state, key),
    }
}

fn matches_binding(key: KeyEvent, binding: &str) -> bool {
    if key.modifiers.contains(KeyModifiers::CONTROL) || key.modifiers.contains(KeyModifiers::ALT) {
        return false;
    }
    let mut chars = binding.chars();
    match (chars.next(), chars.next(), key.code) {
        (Some(c), None, KeyCode::Char(pressed)) => pressed == c,
        _ => false,
    }
}

fn handle_dashboard_key(
    state: &mut TuiState,
    key: KeyEvent,
    clipboard: &mut dyn Clipboard,
) -> Option<AsyncJob> {
    if state.focus == FocusPane::Search {
        return handle_search_input_key(state, key, clipboard);
    }

    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return None;
    }

    let kb = state.app.config.keybindings.clone();

    if matches_binding(key, &kb.quit) {
        state.should_quit = true;
        return None;
    }
    if matches_binding(key, &kb.search) {
        state.focus = FocusPane::Search;
        return None;
    }
    if matches_binding(key, &kb.help) {
        state.modal = Modal::Help;
        return None;
    }
    if matches_binding(key, &kb.settings) {
        state.modal = Modal::Settings(SettingsState::default());
        return None;
    }
    if matches_binding(key, &kb.add) {
        state.modal = Modal::AppForm(Box::new(AppFormState::new_custom()));
        return None;
    }

    match key.code {
        KeyCode::Esc => {
            if !state.search_input.is_empty() {
                state.search_input.clear();
                state.refresh_lists();
            } else {
                state.notification = None;
            }
            return None;
        }
        KeyCode::Tab | KeyCode::BackTab => {
            state.focus = match state.focus {
                FocusPane::Catalog => {
                    if !state.installed_ids.is_empty() {
                        FocusPane::Installed
                    } else {
                        FocusPane::Catalog
                    }
                }
                FocusPane::Installed | FocusPane::Search => FocusPane::Catalog,
            };
            return None;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            move_selection(state, 1);
            return None;
        }
        KeyCode::Up | KeyCode::Char('k') => {
            move_selection(state, -1);
            return None;
        }
        KeyCode::Enter => {
            if state.is_add_custom_selected() {
                state.modal = Modal::AppForm(Box::new(AppFormState::new_custom()));
            } else if let Some(app_id) = state.active_app_id() {
                state.modal = Modal::Details { app_id };
            }
            return None;
        }
        KeyCode::Char('m') => {
            if let Some(app_id) = state.active_app_id() {
                state.modal = Modal::AliasManager(AliasManagerState {
                    app_id,
                    selected: 0,
                    input_mode: AliasInputMode::Browse,
                    input: TextInput::new(""),
                    error: None,
                });
            }
            return None;
        }
        _ => {}
    }

    if matches_binding(key, &kb.install) {
        if let Some(app_id) = state.active_app_id() {
            open_install_modal(state, app_id);
        }
        return None;
    }
    if matches_binding(key, &kb.launch) {
        if let Some(app_id) = state.active_app_id() {
            launch_app_with_notice(state, &app_id);
        }
        return None;
    }
    if matches_binding(key, &kb.remove) {
        if let Some(app_id) = state.active_app_id() {
            if state.app.registry.is_installed(&app_id) {
                state.modal = Modal::RemoveConfirm { app_id };
            } else {
                state.notify(NoticeLevel::Info, "Selected application is not installed.");
            }
        }
        return None;
    }
    if matches_binding(key, &kb.edit) {
        if let Some(app_id) = state.active_app_id() {
            if let Some(entry) = state.app.catalog.get(&app_id).cloned() {
                state.modal =
                    Modal::AppForm(Box::new(AppFormState::edit_existing(&state.app, &entry)));
            }
        }
        return None;
    }

    None
}

fn handle_search_input_key(
    state: &mut TuiState,
    key: KeyEvent,
    clipboard: &mut dyn Clipboard,
) -> Option<AsyncJob> {
    match key.code {
        KeyCode::Esc => {
            state.search_input.clear();
            state.refresh_lists();
            state.focus = FocusPane::Catalog;
            return None;
        }
        KeyCode::Enter | KeyCode::Down | KeyCode::Tab => {
            state.search_input.clear_selection();
            state.focus = FocusPane::Catalog;
            return None;
        }
        _ => {}
    }

    match state.search_input.handle_key(key, clipboard) {
        InputOutcome::Changed => {
            state.catalog_selected = 0;
            state.refresh_lists();
        }
        InputOutcome::Copied => {
            state.notify(NoticeLevel::Info, "Copied to clipboard.");
        }
        InputOutcome::Consumed => {}
        InputOutcome::Unhandled => {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                state.should_quit = true;
            }
        }
    }
    None
}

fn handle_details_key(state: &mut TuiState, key: KeyEvent) -> Option<AsyncJob> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return None;
    }
    let app_id = match &state.modal {
        Modal::Details { app_id } => app_id.clone(),
        _ => return None,
    };
    let kb = state.app.config.keybindings.clone();

    if matches!(key.code, KeyCode::Esc) {
        state.modal = Modal::None;
        return None;
    }
    if matches_binding(key, &kb.install) {
        open_install_modal(state, app_id);
        return None;
    }
    if matches_binding(key, &kb.launch) {
        launch_app_with_notice(state, &app_id);
        return None;
    }
    if matches_binding(key, &kb.remove) {
        if state.app.registry.is_installed(&app_id) {
            state.modal = Modal::RemoveConfirm { app_id };
        } else {
            state.notify(NoticeLevel::Info, "Application is not installed.");
        }
        return None;
    }
    if matches_binding(key, &kb.edit) {
        if let Some(entry) = state.app.catalog.get(&app_id).cloned() {
            state.modal = Modal::AppForm(Box::new(AppFormState::edit_existing(&state.app, &entry)));
        }
        return None;
    }
    if key.code == KeyCode::Char('m') {
        state.modal = Modal::AliasManager(AliasManagerState {
            app_id,
            selected: 0,
            input_mode: AliasInputMode::Browse,
            input: TextInput::new(""),
            error: None,
        });
    }
    None
}

fn open_install_modal(state: &mut TuiState, app_id: String) {
    let is_reinstall = state.app.registry.is_installed(&app_id);
    let default_idx = state
        .app
        .effective_browser_for(&app_id)
        .and_then(|eff| state.app.browsers.iter().position(|b| b.id() == eff.id()))
        .unwrap_or(0);

    state.modal = Modal::InstallConfirm {
        app_id,
        browser_idx: default_idx,
        refresh_icon: false,
        is_reinstall,
    };
}

fn handle_install_modal_key(state: &mut TuiState, key: KeyEvent) -> Option<AsyncJob> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return None;
    }
    let (app_id, mut browser_idx, mut refresh_icon, is_reinstall) = match &state.modal {
        Modal::InstallConfirm {
            app_id,
            browser_idx,
            refresh_icon,
            is_reinstall,
        } => (app_id.clone(), *browser_idx, *refresh_icon, *is_reinstall),
        _ => return None,
    };

    match key.code {
        KeyCode::Esc => {
            state.modal = Modal::None;
        }
        KeyCode::Down | KeyCode::Char('j') => {
            if !state.app.browsers.is_empty() {
                browser_idx = (browser_idx + 1) % state.app.browsers.len();
                state.modal = Modal::InstallConfirm {
                    app_id,
                    browser_idx,
                    refresh_icon,
                    is_reinstall,
                };
            }
        }
        KeyCode::Up | KeyCode::Char('k') => {
            if !state.app.browsers.is_empty() {
                browser_idx = if browser_idx == 0 {
                    state.app.browsers.len() - 1
                } else {
                    browser_idx - 1
                };
                state.modal = Modal::InstallConfirm {
                    app_id,
                    browser_idx,
                    refresh_icon,
                    is_reinstall,
                };
            }
        }
        KeyCode::Char('r') | KeyCode::Char(' ') => {
            refresh_icon = !refresh_icon;
            state.modal = Modal::InstallConfirm {
                app_id,
                browser_idx,
                refresh_icon,
                is_reinstall,
            };
        }
        KeyCode::Enter => {
            let Some(browser) = state.app.browsers.get(browser_idx) else {
                state.notify(
                    NoticeLevel::Error,
                    "No supported browser detected; cannot install.",
                );
                state.modal = Modal::None;
                return None;
            };
            let browser_id = browser.id().to_string();
            let app_name = state
                .app
                .catalog
                .get(&app_id)
                .map(|e| e.name.clone())
                .unwrap_or_else(|| app_id.clone());

            state.modal = Modal::None;
            state.busy_message = Some(format!(
                "Fetching official icon and installing {app_name} ({})...",
                browser.display_name()
            ));

            return Some(AsyncJob::Install {
                app_id,
                options: InstallOptions {
                    browser_override: Some(browser_id),
                    refresh_icon,
                    allow_reinstall: true,
                    offline: false,
                },
            });
        }
        _ => {}
    }
    None
}

fn handle_remove_modal_key(state: &mut TuiState, key: KeyEvent) -> Option<AsyncJob> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return None;
    }
    let app_id = match &state.modal {
        Modal::RemoveConfirm { app_id } => app_id.clone(),
        _ => return None,
    };

    match key.code {
        KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
            state.modal = Modal::None;
        }
        KeyCode::Enter | KeyCode::Char('y') | KeyCode::Char('Y') => {
            state.modal = Modal::None;
            match state.app.remove_by_id(&app_id) {
                Ok(removed) => {
                    state.refresh_lists();
                    state.notify(
                        NoticeLevel::Success,
                        format!(
                            "Removed '{}' safely (browser profiles untouched).",
                            removed.name
                        ),
                    );
                }
                Err(err) => {
                    state.notify(NoticeLevel::Error, format!("Removal failed: {err}"));
                }
            }
        }
        _ => {}
    }
    None
}

fn handle_remove_all_modal_key(state: &mut TuiState, key: KeyEvent) -> Option<AsyncJob> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return None;
    }
    match key.code {
        KeyCode::Esc | KeyCode::Char('n') | KeyCode::Char('N') => {
            state.modal = Modal::None;
        }
        KeyCode::Char('y') | KeyCode::Char('Y') => {
            state.modal = Modal::None;
            match state.app.remove_all() {
                Ok(removed) => {
                    state.refresh_lists();
                    state.notify(
                        NoticeLevel::Success,
                        format!(
                            "Removed all {} SitePier-managed application(s).",
                            removed.len()
                        ),
                    );
                }
                Err(err) => {
                    state.notify(NoticeLevel::Error, format!("Remove-all failed: {err}"));
                }
            }
        }
        _ => {}
    }
    None
}

fn handle_app_form_key(
    state: &mut TuiState,
    key: KeyEvent,
    clipboard: &mut dyn Clipboard,
) -> Option<AsyncJob> {
    let mut form = match &state.modal {
        Modal::AppForm(f) => (**f).clone(),
        _ => return None,
    };

    let save_requested = (key.modifiers.contains(KeyModifiers::CONTROL)
        && key.code == KeyCode::Char('s'))
        || (key.code == KeyCode::Enter && form.active_field == AppFormState::FIELD_COUNT - 1);

    if save_requested {
        return submit_app_form(state, form);
    }

    match key.code {
        KeyCode::Esc => {
            state.modal = Modal::None;
            return None;
        }
        KeyCode::Tab | KeyCode::Down => {
            if let Some(inp) = form.active_input_mut() {
                inp.clear_selection();
            }
            form.active_field = (form.active_field + 1) % AppFormState::FIELD_COUNT;
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
        KeyCode::BackTab | KeyCode::Up => {
            if let Some(inp) = form.active_input_mut() {
                inp.clear_selection();
            }
            form.active_field = if form.active_field == 0 {
                AppFormState::FIELD_COUNT - 1
            } else {
                form.active_field - 1
            };
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
        KeyCode::Enter => {
            if let Some(inp) = form.active_input_mut() {
                inp.clear_selection();
            }
            form.active_field = (form.active_field + 1) % AppFormState::FIELD_COUNT;
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
        KeyCode::Left if form.active_field == 5 => {
            let total = state.app.browsers.len() + 1;
            form.browser_choice = if form.browser_choice == 0 {
                total - 1
            } else {
                form.browser_choice - 1
            };
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
        KeyCode::Right if form.active_field == 5 => {
            let total = state.app.browsers.len() + 1;
            form.browser_choice = (form.browser_choice + 1) % total;
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
        KeyCode::Char(' ') if form.active_field == 6 => {
            form.install_after_save = !form.install_after_save;
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
        _ => {}
    }

    // Route all text-editing keys to the active TextInput (fields 0..=4).
    let active_field = form.active_field;
    if let Some(input) = form.active_input_mut() {
        match input.handle_key(key, clipboard) {
            InputOutcome::Changed => {
                form.error = None;
                if active_field == 4 {
                    form.refresh_icon_validation();
                }
            }
            InputOutcome::Copied => {
                state.notify(NoticeLevel::Info, "Copied to clipboard.");
            }
            InputOutcome::Consumed => {}
            InputOutcome::Unhandled => {
                if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                    state.should_quit = true;
                    return None;
                }
            }
        }
    } else if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return None;
    }

    state.modal = Modal::AppForm(Box::new(form));
    None
}

fn submit_app_form(state: &mut TuiState, mut form: AppFormState) -> Option<AsyncJob> {
    let valid_name = match validate_app_name(form.name.value()) {
        Ok(n) => n,
        Err(e) => {
            form.error = Some(e.to_string());
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
    };
    let valid_url = match validate_url(form.url.value()) {
        Ok(u) => u.to_string(),
        Err(e) => {
            form.error = Some(e.to_string());
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
    };

    let app_id = form
        .editing_id
        .clone()
        .unwrap_or_else(|| slugify_app_id(&valid_name));
    if app_id.is_empty() {
        form.error =
            Some("Application name must contain at least one ASCII letter or digit.".to_string());
        state.modal = Modal::AppForm(Box::new(form));
        return None;
    }

    let custom_aliases: Vec<String> = form
        .aliases
        .value()
        .split(',')
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .collect();

    let preferred_browser = if form.browser_choice == 0 {
        None
    } else {
        state
            .app
            .browsers
            .get(form.browser_choice - 1)
            .map(|b| b.id().to_string())
    };

    let existing_entry = form
        .editing_id
        .as_deref()
        .and_then(|id| state.app.catalog.get(id))
        .cloned();

    let icon_source = match icon_source_from_user_input(
        form.icon_source.value(),
        existing_entry.as_ref().map(|e| &e.icon),
    ) {
        Ok(src) => src,
        Err(err) => {
            // Preserve user's entered source and show clear, specific validation error.
            form.refresh_icon_validation();
            form.error = Some(err.to_string());
            state.modal = Modal::AppForm(Box::new(form));
            return None;
        }
    };

    let entry = CatalogEntry {
        id: app_id.clone(),
        name: valid_name.clone(),
        url: valid_url,
        description: form.description.value().trim().to_string(),
        aliases: existing_entry
            .as_ref()
            .map(|e| e.aliases.clone())
            .unwrap_or_default(),
        keywords: existing_entry
            .as_ref()
            .map(|e| e.keywords.clone())
            .unwrap_or_else(|| vec!["custom".to_string(), "webapp".to_string()]),
        icon: icon_source,
        categories: existing_entry
            .as_ref()
            .map(|e| e.categories.clone())
            .unwrap_or_else(|| vec!["Network".to_string(), "WebBrowser".to_string()]),
        preferred_browser,
        origin: CatalogOrigin::Custom,
    };

    let icon_changed = existing_entry
        .as_ref()
        .map(|e| e.icon != entry.icon)
        .unwrap_or(true);

    if form.install_after_save {
        state.modal = Modal::None;
        state.busy_message = Some(format!("Saving and installing {valid_name}..."));
        return Some(AsyncJob::UpdateAndReinstall {
            entry: Box::new(entry),
            custom_aliases,
            refresh_icon: icon_changed,
        });
    }

    // Save to catalog synchronously (no network needed).
    let save_res = if form.editing_id.is_some() {
        state
            .app
            .catalog
            .update_entry(entry.clone(), &state.app.xdg.custom_catalog_file())
            .and_then(|saved| {
                state.app.aliases.set_custom_aliases(
                    &saved.id,
                    custom_aliases,
                    &state.app.xdg.aliases_file(),
                )?;
                Ok(saved)
            })
    } else {
        state.app.add_custom_app(entry, custom_aliases)
    };

    match save_res {
        Ok(saved) => {
            state.modal = Modal::None;
            state.refresh_lists();
            state.notify(
                NoticeLevel::Success,
                format!("Saved '{}' to catalog.", saved.name),
            );
        }
        Err(err) => {
            form.error = Some(err.to_string());
            state.modal = Modal::AppForm(Box::new(form));
        }
    }
    None
}

fn handle_alias_modal_key(
    state: &mut TuiState,
    key: KeyEvent,
    clipboard: &mut dyn Clipboard,
) -> Option<AsyncJob> {
    let mut am = match &state.modal {
        Modal::AliasManager(a) => a.clone(),
        _ => return None,
    };

    let builtin = state
        .app
        .catalog
        .get(&am.app_id)
        .map(|e| e.aliases.clone())
        .unwrap_or_default();
    let effective = state.app.aliases.effective_aliases(&am.app_id, &builtin);

    match &am.input_mode {
        AliasInputMode::Browse => {
            if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
                state.should_quit = true;
                return None;
            }
            match key.code {
                KeyCode::Esc => {
                    state.modal = Modal::None;
                    return None;
                }
                KeyCode::Down | KeyCode::Char('j') => {
                    if !effective.is_empty() {
                        am.selected = (am.selected + 1) % effective.len();
                    }
                }
                KeyCode::Up | KeyCode::Char('k') => {
                    if !effective.is_empty() {
                        am.selected = if am.selected == 0 {
                            effective.len() - 1
                        } else {
                            am.selected - 1
                        };
                    }
                }
                KeyCode::Char('a') => {
                    am.input_mode = AliasInputMode::Adding;
                    am.input = TextInput::new("");
                    am.error = None;
                }
                KeyCode::Char('e') => {
                    if let Some(current) = effective.get(am.selected) {
                        am.input_mode = AliasInputMode::Editing {
                            original: current.clone(),
                        };
                        am.input = TextInput::new(current.clone());
                        am.error = None;
                    }
                }
                KeyCode::Char('d') => {
                    if let Some(current) = effective.get(am.selected) {
                        match state.app.remove_alias(&am.app_id, current) {
                            Ok(_) => {
                                am.error = None;
                                state.refresh_lists();
                                state.notify(
                                    NoticeLevel::Success,
                                    format!("Removed alias '{current}'."),
                                );
                            }
                            Err(e) => am.error = Some(e.to_string()),
                        }
                    }
                }
                _ => {}
            }
        }
        AliasInputMode::Adding => match key.code {
            KeyCode::Esc => {
                am.input_mode = AliasInputMode::Browse;
                am.input.clear();
            }
            KeyCode::Enter => {
                let candidate = am.input.value().to_string();
                match state.app.add_alias(&am.app_id, &candidate) {
                    Ok(added) => {
                        am.input_mode = AliasInputMode::Browse;
                        am.input = TextInput::new("");
                        am.error = None;
                        state.refresh_lists();
                        let msg = if added {
                            format!("Added custom alias '{candidate}'.")
                        } else {
                            format!("Alias '{candidate}' already exists.")
                        };
                        state.notify(NoticeLevel::Success, msg);
                    }
                    Err(e) => am.error = Some(e.to_string()),
                }
            }
            _ => match am.input.handle_key(key, clipboard) {
                InputOutcome::Changed => am.error = None,
                InputOutcome::Copied => state.notify(NoticeLevel::Info, "Copied to clipboard."),
                InputOutcome::Consumed => {}
                InputOutcome::Unhandled => {
                    if key.modifiers.contains(KeyModifiers::CONTROL)
                        && key.code == KeyCode::Char('c')
                    {
                        state.should_quit = true;
                        return None;
                    }
                }
            },
        },
        AliasInputMode::Editing { original } => {
            let orig = original.clone();
            match key.code {
                KeyCode::Esc => {
                    am.input_mode = AliasInputMode::Browse;
                    am.input = TextInput::new("");
                }
                KeyCode::Enter => {
                    let replacement = am.input.value().to_string();
                    match state.app.edit_alias(&am.app_id, &orig, &replacement) {
                        Ok(()) => {
                            am.input_mode = AliasInputMode::Browse;
                            am.input = TextInput::new("");
                            am.error = None;
                            state.refresh_lists();
                            state.notify(
                                NoticeLevel::Success,
                                format!("Updated alias '{orig}' -> '{replacement}'."),
                            );
                        }
                        Err(e) => am.error = Some(e.to_string()),
                    }
                }
                _ => match am.input.handle_key(key, clipboard) {
                    InputOutcome::Changed => am.error = None,
                    InputOutcome::Copied => state.notify(NoticeLevel::Info, "Copied to clipboard."),
                    InputOutcome::Consumed => {}
                    InputOutcome::Unhandled => {
                        if key.modifiers.contains(KeyModifiers::CONTROL)
                            && key.code == KeyCode::Char('c')
                        {
                            state.should_quit = true;
                            return None;
                        }
                    }
                },
            }
        }
    }

    state.modal = Modal::AliasManager(am);
    None
}

fn handle_settings_modal_key(state: &mut TuiState, key: KeyEvent) -> Option<AsyncJob> {
    if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
        state.should_quit = true;
        return None;
    }
    let mut settings = match &state.modal {
        Modal::Settings(s) => s.clone(),
        _ => return None,
    };

    match key.code {
        KeyCode::Esc => {
            state.modal = Modal::None;
            return None;
        }
        KeyCode::Tab | KeyCode::BackTab => {
            settings.tab = 1 - settings.tab;
        }
        KeyCode::Char('1') => settings.tab = 0,
        KeyCode::Char('2') => settings.tab = 1,
        KeyCode::Down | KeyCode::Char('j') if settings.tab == 0 => {
            settings.selected = (settings.selected + 1) % 5;
        }
        KeyCode::Up | KeyCode::Char('k') if settings.tab == 0 => {
            settings.selected = if settings.selected == 0 {
                4
            } else {
                settings.selected - 1
            };
        }
        KeyCode::Enter | KeyCode::Char(' ') | KeyCode::Right | KeyCode::Left
            if settings.tab == 0 =>
        {
            let dir: isize = if key.code == KeyCode::Left { -1 } else { 1 };
            match settings.selected {
                0 => {
                    // Cycle terminal-native palette mode live.
                    let idx = THEME_PRESETS
                        .iter()
                        .position(|p| *p == state.theme.name)
                        .unwrap_or(0) as isize;
                    let next = (idx + dir).rem_euclid(THEME_PRESETS.len() as isize) as usize;
                    state.app.config.theme.preset = THEME_PRESETS[next].to_string();
                    state.reload_theme();
                    let _ = state.app.config.save(&state.app.xdg.config_file());
                }
                1 => {
                    // Cycle default browser: None -> detected browsers...
                    let mut choices: Vec<Option<String>> = vec![None];
                    choices.extend(state.app.browsers.iter().map(|b| Some(b.id().to_string())));
                    let idx = choices
                        .iter()
                        .position(|c| *c == state.app.config.browser.default)
                        .unwrap_or(0) as isize;
                    let next = (idx + dir).rem_euclid(choices.len() as isize) as usize;
                    let _ = state.app.set_default_browser(choices[next].clone());
                }
                2 => {
                    state.app.config.browser.use_isolated_profiles =
                        !state.app.config.browser.use_isolated_profiles;
                    let _ = state.app.config.save(&state.app.xdg.config_file());
                }
                3 => {
                    let delta = if dir > 0 { 0.05 } else { -0.05 };
                    state.app.config.search.fuzzy_threshold =
                        (state.app.config.search.fuzzy_threshold + delta).clamp(0.30, 0.90);
                    let _ = state.app.config.save(&state.app.xdg.config_file());
                    state.refresh_lists();
                }
                4 if matches!(key.code, KeyCode::Enter | KeyCode::Char(' ')) => {
                    let count = state.app.registry.apps.len();
                    if count == 0 {
                        state.notify(NoticeLevel::Info, "No installed SitePier apps to remove.");
                    } else {
                        state.modal = Modal::RemoveAllConfirm { count };
                        return None;
                    }
                }
                _ => {}
            }
        }
        _ => {}
    }

    state.modal = Modal::Settings(settings);
    None
}

fn move_selection(state: &mut TuiState, delta: isize) {
    match state.focus {
        FocusPane::Catalog | FocusPane::Search => {
            if !state.catalog_rows.is_empty() {
                let len = state.catalog_rows.len() as isize;
                state.catalog_selected =
                    (state.catalog_selected as isize + delta).rem_euclid(len) as usize;
            }
        }
        FocusPane::Installed => {
            if !state.installed_ids.is_empty() {
                let len = state.installed_ids.len() as isize;
                state.installed_selected =
                    (state.installed_selected as isize + delta).rem_euclid(len) as usize;
            }
        }
    }
}

fn launch_app_with_notice(state: &mut TuiState, app_id: &str) {
    if !state.app.registry.is_installed(app_id) {
        state.notify(
            NoticeLevel::Warning,
            "Install this application first (press 'i') before launching.",
        );
        return;
    }
    match state.app.launch_by_id(app_id) {
        Ok(()) => {
            let name = state
                .app
                .registry
                .get(app_id)
                .map(|a| a.name.clone())
                .unwrap_or_else(|| app_id.to_string());
            state.notify(NoticeLevel::Success, format!("Launched '{name}'."));
        }
        Err(err) => {
            state.notify(NoticeLevel::Error, format!("Launch failed: {err}"));
        }
    }
}
