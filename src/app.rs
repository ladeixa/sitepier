use std::path::PathBuf;

use crate::browser::detect::{detect_browsers, find_in_path, resolve_browser};
use crate::browser::DetectedBrowser;
use crate::catalog::{CatalogEntry, CatalogManager};
use crate::config::Config;
use crate::errors::{Result, SitePierError};
use crate::installer::icons::{detect_converters, ConverterDiagnostics};
use crate::installer::manager::{InstallManager, InstallReport};
use crate::installer::self_desktop::{inspect_self_desktop, SelfDesktopStatus};
use crate::installer::{InstallOptions, InstalledApp, InstalledRegistry};
use crate::search::aliases::AliasStore;
use crate::search::{SearchEngine, SearchResult};
use crate::utils::xdg::XdgPaths;

/// System health and compatibility diagnostic report returned by `sitepier doctor`.
#[derive(Debug, Clone)]
pub struct DoctorReport {
    pub xdg: XdgPaths,
    pub config_exists: bool,
    pub browsers: Vec<DetectedBrowser>,
    pub default_browser_resolved: Option<String>,
    pub converters: ConverterDiagnostics,
    pub update_desktop_database: Option<PathBuf>,
    pub gtk_update_icon_cache: Option<PathBuf>,
    pub desktop_file_validate: Option<PathBuf>,
    pub installed_count: usize,
    pub self_desktop: SelfDesktopStatus,
    pub health_issues: Vec<String>,
}

/// Core shared application service used identically by both the interactive TUI and CLI.
pub struct SitePierApp {
    pub xdg: XdgPaths,
    pub config: Config,
    pub catalog: CatalogManager,
    pub aliases: AliasStore,
    pub registry: InstalledRegistry,
    pub browsers: Vec<DetectedBrowser>,
}

impl SitePierApp {
    /// Initialize SitePier using environment XDG directories.
    pub fn from_env() -> Result<Self> {
        let xdg = XdgPaths::from_env()?;
        Self::with_xdg(xdg, detect_browsers())
    }

    /// Initialize SitePier with explicit XDG paths and detected browsers (ideal for testing).
    pub fn with_xdg(xdg: XdgPaths, browsers: Vec<DetectedBrowser>) -> Result<Self> {
        xdg.ensure_dirs()?;
        let _ = crate::utils::migration::migrate_legacy_if_needed(&xdg);
        let config = Config::load_or_create(&xdg.config_file())?;
        let catalog = CatalogManager::load(&xdg.custom_catalog_file(), &xdg.extra_catalogs_dir())?;
        let aliases = AliasStore::load(&xdg.aliases_file())?;
        let mut registry = InstalledRegistry::load(&xdg.registry_file())?;
        let sync = InstallManager::new(&xdg, &config)
            .sync_existing_installations(&browsers, &mut registry);
        if sync.updated_apps > 0 {
            tracing::info!(
                "Synchronized desktop window-class bindings for {} installed web app(s)",
                sync.updated_apps
            );
        }
        for warn in sync.warnings {
            tracing::warn!("Desktop sync notice: {}", warn);
        }

        Ok(Self {
            xdg,
            config,
            catalog,
            aliases,
            registry,
            browsers,
        })
    }

    /// Reload mutable state from disk (useful after background operations).
    pub fn reload_state(&mut self) -> Result<()> {
        self.config = Config::load(&self.xdg.config_file())?;
        self.catalog = CatalogManager::load(
            &self.xdg.custom_catalog_file(),
            &self.xdg.extra_catalogs_dir(),
        )?;
        self.aliases = AliasStore::load(&self.xdg.aliases_file())?;
        self.registry = InstalledRegistry::load(&self.xdg.registry_file())?;
        Ok(())
    }

    /// Refresh detected browsers from the host environment.
    pub fn refresh_browsers(&mut self) {
        self.browsers = detect_browsers();
    }

    /// Search all catalog entries using SitePier's multi-strategy alias & fuzzy engine.
    pub fn search(&self, query: &str) -> Vec<SearchResult<'_>> {
        let entries = self.catalog.all();
        SearchEngine::search(query, &entries, &self.aliases, &self.config.search)
    }

    /// Resolve a user query (exact ID, name, alias, or typo) to the top matching catalog entry.
    pub fn resolve_entry(&self, query: &str) -> Result<&CatalogEntry> {
        if let Some(exact) = self.catalog.get(query.trim()) {
            return Ok(exact);
        }
        let results = self.search(query);
        results
            .first()
            .map(|r| r.entry)
            .ok_or_else(|| SitePierError::AppNotFound(query.to_string()))
    }

    /// Resolve a user query against currently installed applications.
    pub fn resolve_installed(&self, query: &str) -> Result<&InstalledApp> {
        if let Some(exact) = self.registry.get(query.trim()) {
            return Ok(exact);
        }
        let results = self.search(query);
        for res in results {
            if let Some(app) = self.registry.get(&res.entry.id) {
                return Ok(app);
            }
        }
        Err(SitePierError::NotInstalled(query.to_string()))
    }

    /// Install or reinstall an application by catalog ID.
    pub fn install_by_id(
        &mut self,
        app_id: &str,
        options: &InstallOptions,
    ) -> Result<InstallReport> {
        let entry = self
            .catalog
            .get(app_id)
            .cloned()
            .ok_or_else(|| SitePierError::AppNotFound(app_id.to_string()))?;

        let manager = InstallManager::new(&self.xdg, &self.config);
        manager.install(&entry, &self.browsers, &mut self.registry, options)
    }

    /// Launch an installed application by ID.
    pub fn launch_by_id(&self, app_id: &str) -> Result<()> {
        let app = self
            .registry
            .get(app_id)
            .ok_or_else(|| SitePierError::NotInstalled(app_id.to_string()))?;
        let manager = InstallManager::new(&self.xdg, &self.config);
        manager.launch(app, &self.browsers)
    }

    /// Safely remove a single installed application by ID.
    pub fn remove_by_id(&mut self, app_id: &str) -> Result<InstalledApp> {
        let manager = InstallManager::new(&self.xdg, &self.config);
        manager.remove(app_id, &mut self.registry)
    }

    /// Safely remove all SitePier-managed applications.
    pub fn remove_all(&mut self) -> Result<Vec<InstalledApp>> {
        let manager = InstallManager::new(&self.xdg, &self.config);
        manager.remove_all(&mut self.registry)
    }

    /// Create a new custom web application and persist its custom aliases.
    pub fn add_custom_app(
        &mut self,
        entry: CatalogEntry,
        custom_aliases: Vec<String>,
    ) -> Result<CatalogEntry> {
        let saved = self
            .catalog
            .upsert_custom(entry, &self.xdg.custom_catalog_file())?;
        if !custom_aliases.is_empty() {
            self.aliases
                .set_custom_aliases(&saved.id, custom_aliases, &self.xdg.aliases_file())?;
        }
        if let Some(browser) = &saved.preferred_browser {
            self.config
                .browser
                .per_app
                .insert(saved.id.clone(), browser.clone());
            self.config.save(&self.xdg.config_file())?;
        }
        Ok(saved)
    }

    /// Update metadata for an existing application (name, URL, description, icon, browser).
    /// If the application is currently installed, regenerates its desktop entry and metadata.
    pub fn update_app(
        &mut self,
        entry: CatalogEntry,
        refresh_icon: bool,
        offline: bool,
    ) -> Result<(CatalogEntry, Option<InstallReport>)> {
        let saved = self
            .catalog
            .update_entry(entry, &self.xdg.custom_catalog_file())?;

        if let Some(browser) = &saved.preferred_browser {
            self.config
                .browser
                .per_app
                .insert(saved.id.clone(), browser.clone());
        } else {
            self.config.browser.per_app.remove(&saved.id);
        }
        self.config.save(&self.xdg.config_file())?;

        let report = if self.registry.is_installed(&saved.id) {
            let opts = InstallOptions {
                browser_override: saved.preferred_browser.clone(),
                refresh_icon,
                allow_reinstall: true,
                offline,
            };
            Some(self.install_by_id(&saved.id, &opts)?)
        } else {
            None
        };

        Ok((saved, report))
    }

    pub fn set_default_browser(&mut self, browser_id: Option<String>) -> Result<()> {
        self.config.browser.default = browser_id;
        self.config.save(&self.xdg.config_file())
    }

    pub fn set_app_browser(
        &mut self,
        app_id: &str,
        browser_id: Option<String>,
        offline: bool,
    ) -> Result<Option<InstallReport>> {
        if let Some(bid) = browser_id.clone() {
            self.config.browser.per_app.insert(app_id.to_string(), bid);
        } else {
            self.config.browser.per_app.remove(app_id);
        }
        self.config.save(&self.xdg.config_file())?;

        if self.registry.is_installed(app_id) {
            let opts = InstallOptions {
                browser_override: browser_id,
                refresh_icon: false,
                allow_reinstall: true,
                offline,
            };
            Ok(Some(self.install_by_id(app_id, &opts)?))
        } else {
            Ok(None)
        }
    }

    pub fn add_alias(&mut self, app_id: &str, alias: &str) -> Result<bool> {
        if self.catalog.get(app_id).is_none() {
            return Err(SitePierError::AppNotFound(app_id.to_string()));
        }
        self.aliases
            .add_alias(app_id, alias, &self.xdg.aliases_file())
    }

    pub fn remove_alias(&mut self, app_id: &str, alias: &str) -> Result<bool> {
        let entry = self
            .catalog
            .get(app_id)
            .ok_or_else(|| SitePierError::AppNotFound(app_id.to_string()))?;
        self.aliases
            .remove_alias(app_id, alias, &entry.aliases, &self.xdg.aliases_file())
    }

    pub fn edit_alias(&mut self, app_id: &str, old_alias: &str, new_alias: &str) -> Result<()> {
        let entry = self
            .catalog
            .get(app_id)
            .ok_or_else(|| SitePierError::AppNotFound(app_id.to_string()))?;
        self.aliases.edit_alias(
            app_id,
            old_alias,
            new_alias,
            &entry.aliases,
            &self.xdg.aliases_file(),
        )
    }

    /// Return the effective browser that would be used for `app_id`.
    pub fn effective_browser_for(&self, app_id: &str) -> Option<&DetectedBrowser> {
        let per_app = self
            .config
            .browser
            .per_app
            .get(app_id)
            .map(String::as_str)
            .or_else(|| {
                self.catalog
                    .get(app_id)
                    .and_then(|e| e.preferred_browser.as_deref())
            });
        resolve_browser(
            &self.browsers,
            per_app,
            self.config.browser.default.as_deref(),
        )
    }

    /// Run comprehensive cross-distro diagnostics on environment, browsers, icons, and installed apps.
    pub fn doctor(&self) -> DoctorReport {
        let mut issues = Vec::new();

        if self.browsers.is_empty() {
            issues.push(
                "No supported browser detected in PATH or Flatpak (Chromium, Chrome, Brave, Edge, Vivaldi, Firefox, LibreWolf)."
                    .to_string(),
            );
        } else if !self.browsers.iter().any(|b| b.capability.is_standalone()) {
            issues.push(
                "Only window-fallback browsers detected; install a Chromium-based browser for chromeless standalone app windows."
                    .to_string(),
            );
        }

        if let Some(def) = &self.config.browser.default {
            if crate::browser::detect::find_matching_browser(&self.browsers, def).is_none() {
                issues.push(format!(
                    "Configured default browser '{def}' was not found on this system."
                ));
            }
        }

        for app in self.registry.list() {
            if !app.desktop_file.exists() {
                issues.push(format!(
                    "Installed app '{}' is missing its desktop entry at {}",
                    app.name,
                    app.desktop_file.display()
                ));
            }
            if !app.icon_png_path.exists() {
                issues.push(format!(
                    "Installed app '{}' is missing its PNG icon at {}",
                    app.name,
                    app.icon_png_path.display()
                ));
            }
            if !app.icon_origin.is_official() {
                issues.push(format!(
                    "Installed app '{}' is using a non-official icon ({})",
                    app.name,
                    app.icon_origin.label()
                ));
            }
            if let Some(kind) = crate::browser::BrowserKind::from_id(&app.browser_id) {
                if let Ok(expected_wm) =
                    crate::browser::launch::resolve_runtime_wm_class(kind, &app.id, &app.url)
                {
                    if app.wm_class != expected_wm {
                        issues.push(format!(
                            "Installed app '{}' has wm_class '{}' (expected '{}'); reinstall to refresh desktop bindings.",
                            app.name, app.wm_class, expected_wm
                        ));
                    }
                    if expected_wm != crate::browser::launch::logical_desktop_id(&app.id) {
                        let alias_present = app
                            .window_class_desktop_file
                            .as_ref()
                            .map(|p| p.is_file())
                            .unwrap_or(false);
                        if !alias_present {
                            issues.push(format!(
                                "Installed app '{}' is missing its window-class binding entry '{}.desktop'.",
                                app.name, expected_wm
                            ));
                        }
                    }
                }
            }
        }

        let resolved_default =
            resolve_browser(&self.browsers, None, self.config.browser.default.as_deref())
                .map(|b| format!("{} ({})", b.display_name(), b.executable_summary()));

        let self_desktop = inspect_self_desktop(&self.xdg);
        if self_desktop.installed && self_desktop.wm_class.as_deref() != Some("sitepier") {
            issues.push(
                "SitePier's own desktop entry has a mismatched StartupWMClass (expected 'sitepier'); run `sitepier desktop install`."
                    .to_string(),
            );
        }

        DoctorReport {
            xdg: self.xdg.clone(),
            config_exists: self.xdg.config_file().exists(),
            browsers: self.browsers.clone(),
            default_browser_resolved: resolved_default,
            converters: detect_converters(),
            update_desktop_database: find_in_path("update-desktop-database"),
            gtk_update_icon_cache: find_in_path("gtk-update-icon-cache"),
            desktop_file_validate: find_in_path("desktop-file-validate"),
            installed_count: self.registry.apps.len(),
            self_desktop,
            health_issues: issues,
        }
    }
}
