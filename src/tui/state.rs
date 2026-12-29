use std::time::{Duration, Instant};

use crate::app::SitePierApp;
use crate::catalog::CatalogEntry;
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
    AppForm(AppFormState),
    AliasManager(AliasManagerState),
    Settings(SettingsState),
    Help,
}

/// Form state used for both "Add Custom Website" and "Edit Application".
#[derive(Debug, Clone)]
pub struct AppFormState {
    pub editing_id: Option<String>,
    pub name: String,
    pub url: String,
    pub description: String,
    pub aliases: String,
    pub icon_source: String,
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
            name: String::new(),
            url: "https://".to_string(),
            description: String::new(),
            aliases: String::new(),
            icon_source: String::new(),
            browser_choice: 0,
            install_after_save: true,
            active_field: 0,
            error: None,
        }
    }

    pub fn edit_existing(app: &SitePierApp, entry: &CatalogEntry) -> Self {
        let custom_aliases = app.aliases.custom_aliases(&entry.id).join(", ");
        let icon_val = entry
            .icon
            .local_path
            .clone()
            .or_else(|| entry.icon.primary_url.clone())
            .unwrap_or_default();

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

        Self {
            editing_id: Some(entry.id.clone()),
            name: entry.name.clone(),
            url: entry.url.clone(),
            description: entry.description.clone(),
            aliases: custom_aliases,
            icon_source: icon_val,
            browser_choice,
            install_after_save: app.registry.is_installed(&entry.id),
            active_field: 0,
            error: None,
        }
    }

    pub fn active_text_mut(&mut self) -> Option<&mut String> {
        match self.active_field {
            0 => Some(&mut self.name),
            1 => Some(&mut self.url),
            2 => Some(&mut self.description),
            3 => Some(&mut self.aliases),
            4 => Some(&mut self.icon_source),
            _ => None,
        }
    }
}

/// Interactive alias management modal state.
#[derive(Debug, Clone)]
pub struct AliasManagerState {
    pub app_id: String,
    pub selected: usize,
    pub input_mode: AliasInputMode,
    pub input_buf: String,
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
    pub search_query: String,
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
            search_query: String::new(),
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

    /// Recompute visible catalog search results and installed applications list.
    pub fn refresh_lists(&mut self) {
        let results = self.app.search(&self.search_query);
        let searching = !self.search_query.trim().is_empty();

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
