use std::time::{Duration, Instant};

use crate::app::SitePierApp;
use crate::catalog::CatalogEntry;
use crate::installer::icons::{inspect_icon_input, IconInputPreview};
use crate::tui::input::TextInput;
use crate::tui::theme::Theme;

/// Which main dashboard section currently holds keyboard focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusPane {
    Search,
    Catalog,
    Installed,
}

/// Notification severity for the toast banner.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoticeLevel {
    Info,
    Success,
    Warning,
    Error,
}

#[derive(Debug, Clone)]
pub struct Notification {
    pub level: NoticeLevel,
    pub message: String,
    pub created_at: Instant,
}

impl Notification {
    pub fn new(level: NoticeLevel, message: impl Into<String>) -> Self {
        Self {
            level,
            message: message.into(),
            created_at: Instant::now(),
        }
    }

    pub fn is_expired(&self) -> bool {
        let ttl = match self.level {
            NoticeLevel::Error | NoticeLevel::Warning => Duration::from_secs(10),
            NoticeLevel::Info | NoticeLevel::Success => Duration::from_secs(6),
        };
        self.created_at.elapsed() >= ttl
    }
}

/// Active modal dialog overlay.
#[derive(Debug, Clone)]
pub enum Modal {
    None,
    Details {
        app_id: String,
    },
    InstallConfirm {
        app_id: String,
        browser_idx: usize,
        refresh_icon: bool,
        is_reinstall: bool,
    },
    RemoveConfirm {
        app_id: String,
    },
    RemoveAllConfirm {
        count: usize,
    },
    AppForm(Box<AppFormState>),
    AliasManager(AliasManagerState),
    Settings(SettingsState),
    Help,
}

/// Live icon-source validation state inside the Add / Edit Application modal.
#[derive(Debug, Clone)]
pub enum IconValidationState {
    Empty,
    Valid(IconInputPreview),
    Invalid(String),
}

/// Form state used for both "Add Custom Website" and "Edit Application".
#[derive(Debug, Clone)]
pub struct AppFormState {
    pub editing_id: Option<String>,
    pub name: TextInput,
    pub url: TextInput,
    pub description: TextInput,
    pub aliases: TextInput,
    pub icon_source: TextInput,
    pub icon_validation: IconValidationState,
    /// 0 = Default browser, 1..=N = specific detected browser index (idx - 1)
    pub browser_choice: usize,
    pub install_after_save: bool,
    /// Active field index (0..=6)
    pub active_field: usize,
    pub error: Option<String>,
}

impl AppFormState {
    pub const FIELD_COUNT: usize = 7;

    pub fn new_custom() -> Self {
        Self {
            editing_id: None,
            name: TextInput::new(""),
            url: TextInput::new("https://"),
            description: TextInput::new(""),
            aliases: TextInput::new(""),
            icon_source: TextInput::new("").with_preserve_newlines(true),
            icon_validation: IconValidationState::Empty,
            browser_choice: 0,
            install_after_save: true,
            active_field: 0,
            error: None,
        }
    }

    pub fn edit_existing(app: &SitePierApp, entry: &CatalogEntry) -> Self {
        let custom_aliases = app.aliases.custom_aliases(&entry.id).join(", ");
        let icon_val = entry.icon.editable_source();

        let effective_pref = app
            .config
            .browser
            .per_app
            .get(&entry.id)
            .or(entry.preferred_browser.as_ref());
        let browser_choice = effective_pref
            .and_then(|pref| {
                app.browsers
                    .iter()
                    .position(|b| b.id().eq_ignore_ascii_case(pref))
                    .map(|idx| idx + 1)
            })
            .unwrap_or(0);

        let mut form = Self {
            editing_id: Some(entry.id.clone()),
            name: TextInput::new(entry.name.clone()),
            url: TextInput::new(entry.url.clone()),
            description: TextInput::new(entry.description.clone()),
            aliases: TextInput::new(custom_aliases),
            icon_source: TextInput::new(icon_val).with_preserve_newlines(true),
            icon_validation: IconValidationState::Empty,
            browser_choice,
            install_after_save: app.registry.is_installed(&entry.id),
            active_field: 0,
            error: None,
        };
        form.refresh_icon_validation();
        form
    }

    pub fn active_input_mut(&mut self) -> Option<&mut TextInput> {
        match self.active_field {
            0 => Some(&mut self.name),
            1 => Some(&mut self.url),
            2 => Some(&mut self.description),
            3 => Some(&mut self.aliases),
            4 => Some(&mut self.icon_source),
            _ => None,
        }
    }

    pub fn refresh_icon_validation(&mut self) {
        self.icon_validation = match inspect_icon_input(self.icon_source.value()) {
            Ok(None) => IconValidationState::Empty,
            Ok(Some(preview)) => IconValidationState::Valid(preview),
            Err(err) => IconValidationState::Invalid(err.to_string()),
        };
    }
}

/// Interactive alias management modal state.
#[derive(Debug, Clone)]
pub struct AliasManagerState {
    pub app_id: String,
    pub selected: usize,
    pub input_mode: AliasInputMode,
    pub input: TextInput,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AliasInputMode {
    Browse,
    Adding,
    Editing { original: String },
}

/// Settings and system diagnostics modal state.
#[derive(Debug, Clone, Default)]
pub struct SettingsState {
    /// 0 = Preferences, 1 = System Doctor
    pub tab: usize,
    /// Selected row in Preferences (0..=4)
    pub selected: usize,
}

/// One row displayed in the Available Applications catalog pane.
#[derive(Debug, Clone)]
pub struct CatalogRow {
    /// `None` represents the synthetic `[+ Add Custom Website]` action item.
    pub app_id: Option<String>,
    pub match_badge: Option<String>,
}

/// Top-level interactive TUI state.
pub struct TuiState {
    pub app: SitePierApp,
    pub theme: Theme,
    pub focus: FocusPane,
    pub search_input: TextInput,
    pub catalog_rows: Vec<CatalogRow>,
    pub catalog_selected: usize,
    pub installed_ids: Vec<String>,
    pub installed_selected: usize,
    pub modal: Modal,
    pub notification: Option<Notification>,
    pub busy_message: Option<String>,
    pub should_quit: bool,
}

impl TuiState {
    pub fn new(app: SitePierApp) -> Self {
        let theme = Theme::from_config(&app.config.theme);
        let mut state = Self {
            app,
            theme,
            focus: FocusPane::Catalog,
            search_input: TextInput::new(""),
            catalog_rows: Vec::new(),
            catalog_selected: 0,
            installed_ids: Vec::new(),
            installed_selected: 0,
            modal: Modal::None,
            notification: None,
            busy_message: None,
            should_quit: false,
        };
        state.refresh_lists();
        state
    }

    pub fn search_query(&self) -> &str {
        self.search_input.value()
    }

    /// Recompute visible catalog search results and installed applications list.
    pub fn refresh_lists(&mut self) {
        let query = self.search_input.value();
        let results = self.app.search(query);
        let searching = !query.trim().is_empty();

        self.catalog_rows = results
            .into_iter()
            .map(|r| CatalogRow {
                app_id: Some(r.entry.id.clone()),
                match_badge: if searching {
                    Some(r.match_kind.label().to_string())
                } else {
                    None
                },
            })
            .collect();

        // Append the "+ Add Custom Website" action item at the bottom of the catalog list.
        self.catalog_rows.push(CatalogRow {
            app_id: None,
            match_badge: None,
        });

        if self.catalog_selected >= self.catalog_rows.len() {
            self.catalog_selected = self.catalog_rows.len().saturating_sub(1);
        }

        self.installed_ids = self
            .app
            .registry
            .list()
            .into_iter()
            .map(|a| a.id.clone())
            .collect();

        if self.installed_ids.is_empty() {
            self.installed_selected = 0;
        } else if self.installed_selected >= self.installed_ids.len() {
            self.installed_selected = self.installed_ids.len() - 1;
        }
    }

    /// Return the currently focused application ID (if any).
    pub fn active_app_id(&self) -> Option<String> {
        match self.focus {
            FocusPane::Installed => self.installed_ids.get(self.installed_selected).cloned(),
            FocusPane::Catalog | FocusPane::Search => self
                .catalog_rows
                .get(self.catalog_selected)
                .and_then(|r| r.app_id.clone()),
        }
    }

    /// Whether the currently selected catalog item is the synthetic `+ Add Custom Website` entry.
    pub fn is_add_custom_selected(&self) -> bool {
        matches!(self.focus, FocusPane::Catalog | FocusPane::Search)
            && self
                .catalog_rows
                .get(self.catalog_selected)
                .map(|r| r.app_id.is_none())
                .unwrap_or(false)
    }

    pub fn notify(&mut self, level: NoticeLevel, msg: impl Into<String>) {
        self.notification = Some(Notification::new(level, msg));
    }

    pub fn tick(&mut self) {
        if let Some(n) = &self.notification {
            if n.is_expired() {
                self.notification = None;
            }
        }
    }

    pub fn reload_theme(&mut self) {
        self.theme = Theme::from_config(&self.app.config.theme);
    }
}
