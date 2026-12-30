pub mod custom;
pub mod predefined;

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::errors::{Result, SitePierError};
use crate::utils::validation::{slugify_app_id, validate_app_id, validate_app_name, validate_url};

/// Origin classification for a catalog entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum CatalogOrigin {
    Predefined,
    ExternalCatalog,
    Custom,
}

/// Official or user-supplied icon source metadata for a web application.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IconSource {
    /// Primary remote URL (typically an official brand SVG).
    pub primary_url: Option<String>,
    /// Verified fallback URLs (official secondary SVG/PNG or repository assets).
    #[serde(default)]
    pub fallback_urls: Vec<String>,
    /// Optional local file path (used for custom websites with a user-chosen icon).
    pub local_path: Option<String>,
    /// Optional inline SVG markup or `data:image/...` URI supplied directly by the user.
    #[serde(default)]
    pub inline_source: Option<String>,
    /// Human-readable attribution / source description.
    #[serde(default)]
    pub source_label: String,
    /// Accent color hex (e.g. "#FF0000") used only for clearly marked generated fallback icons.
    #[serde(default = "default_accent")]
    pub fallback_accent: String,
}

impl IconSource {
    /// Return the editable user-facing representation of this icon source for forms.
    pub fn editable_source(&self) -> String {
        self.inline_source
            .clone()
            .or_else(|| self.local_path.clone())
            .or_else(|| self.primary_url.clone())
            .unwrap_or_default()
    }
}

fn default_accent() -> String {
    "#3F51B5".to_string()
}

impl Default for IconSource {
    fn default() -> Self {
        Self {
            primary_url: None,
            fallback_urls: Vec::new(),
            local_path: None,
            inline_source: None,
            source_label: "Custom / Generated fallback".to_string(),
            fallback_accent: default_accent(),
        }
    }
}

/// A web application definition in the SitePier catalog.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub id: String,
    pub name: String,
    pub url: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub icon: IconSource,
    #[serde(default = "default_categories")]
    pub categories: Vec<String>,
    #[serde(default)]
    pub preferred_browser: Option<String>,
    #[serde(default = "default_origin")]
    pub origin: CatalogOrigin,
}

fn default_categories() -> Vec<String> {
    vec!["Network".to_string(), "WebBrowser".to_string()]
}

fn default_origin() -> CatalogOrigin {
    CatalogOrigin::Custom
}

/// Manages the merged application catalog from predefined apps, drop-in TOML files
/// in `~/.config/sitepier/catalog.d/*.toml`, and user custom websites.
#[derive(Debug, Clone)]
pub struct CatalogManager {
    entries: BTreeMap<String, CatalogEntry>,
}

impl CatalogManager {
    /// Build a catalog from predefined apps, optional external TOML catalogs, and custom apps.
    pub fn load(custom_file: &Path, extra_dir: &Path) -> Result<Self> {
        let mut entries = BTreeMap::new();

        for app in predefined::predefined_apps() {
            entries.insert(app.id.clone(), app);
        }

        for app in predefined::load_external_catalogs(extra_dir)? {
            entries.insert(app.id.clone(), app);
        }

        for app in custom::load_custom_apps(custom_file)? {
            entries.insert(app.id.clone(), app);
        }

        Ok(Self { entries })
    }

    /// Return all catalog entries sorted with predefined apps first, then alphabetically.
    pub fn all(&self) -> Vec<&CatalogEntry> {
        let mut list: Vec<&CatalogEntry> = self.entries.values().collect();
        list.sort_by(|a, b| {
            let order_a = match a.origin {
                CatalogOrigin::Predefined => 0,
                CatalogOrigin::ExternalCatalog => 1,
                CatalogOrigin::Custom => 2,
            };
            let order_b = match b.origin {
                CatalogOrigin::Predefined => 0,
                CatalogOrigin::ExternalCatalog => 1,
                CatalogOrigin::Custom => 2,
            };
            order_a
                .cmp(&order_b)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        list
    }

    pub fn get(&self, id: &str) -> Option<&CatalogEntry> {
        self.entries.get(id)
    }

    /// Add or update a custom application entry and persist custom apps to disk.
    pub fn upsert_custom(
        &mut self,
        mut entry: CatalogEntry,
        custom_file: &Path,
    ) -> Result<CatalogEntry> {
        entry.name = validate_app_name(&entry.name)?;
        let validated_url = validate_url(&entry.url)?;
        entry.url = validated_url.to_string();

        if entry.id.trim().is_empty() {
            entry.id = slugify_app_id(&entry.name);
        }
        validate_app_id(&entry.id)?;

        if entry.categories.is_empty() {
            entry.categories = default_categories();
        }
        entry.origin = CatalogOrigin::Custom;

        self.entries.insert(entry.id.clone(), entry.clone());
        self.persist_custom(custom_file)?;
        Ok(entry)
    }

    /// Update an existing catalog entry (works for both custom entries and overriding metadata
    /// of predefined entries by persisting user overrides in `custom_apps.toml`).
    pub fn update_entry(
        &mut self,
        mut entry: CatalogEntry,
        custom_file: &Path,
    ) -> Result<CatalogEntry> {
        entry.name = validate_app_name(&entry.name)?;
        let validated_url = validate_url(&entry.url)?;
        entry.url = validated_url.to_string();
        validate_app_id(&entry.id)?;

        if !self.entries.contains_key(&entry.id) {
            return Err(SitePierError::AppNotFound(entry.id));
        }

        // Preserve origin if it was predefined, or mark as custom so edits persist.
        let mut to_store = entry.clone();
        to_store.origin = CatalogOrigin::Custom;
        self.entries.insert(entry.id.clone(), to_store.clone());
        self.persist_custom(custom_file)?;
        Ok(to_store)
    }

    /// Remove a custom catalog entry (predefined entries cannot be deleted from catalog,
    /// though their user overrides can be reset).
    pub fn remove_custom(&mut self, id: &str, custom_file: &Path) -> Result<()> {
        let existing = self
            .entries
            .get(id)
            .ok_or_else(|| SitePierError::AppNotFound(id.to_string()))?;
        if existing.origin != CatalogOrigin::Custom {
            return Err(SitePierError::Config(format!(
                "Cannot delete built-in catalog entry '{id}'"
            )));
        }
        self.entries.remove(id);
        // Restore predefined entry if this was an override of one.
        if let Some(builtin) = predefined::predefined_apps()
            .into_iter()
            .find(|a| a.id == id)
        {
            self.entries.insert(builtin.id.clone(), builtin);
        }
        self.persist_custom(custom_file)?;
        Ok(())
    }

    fn persist_custom(&self, custom_file: &Path) -> Result<()> {
        let customs: Vec<CatalogEntry> = self
            .entries
            .values()
            .filter(|e| e.origin == CatalogOrigin::Custom)
            .cloned()
            .collect();
        custom::save_custom_apps(custom_file, &customs)
    }
}
