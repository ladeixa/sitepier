use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::errors::{Result, SitePierError};
use crate::search::fuzzy::normalize;
use crate::utils::validation::atomic_write;

/// Persistent user-defined alias store (`$XDG_CONFIG_HOME/sitepier/aliases.toml`).
///
/// User aliases are stored separately from built-in catalog aliases so application updates
/// never overwrite or lose user customizations.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AliasStore {
    /// Map of app_id -> list of user-defined custom aliases.
    #[serde(default)]
    pub custom: BTreeMap<String, Vec<String>>,
    /// Map of app_id -> list of built-in aliases explicitly suppressed by the user.
    #[serde(default)]
    pub suppressed: BTreeMap<String, Vec<String>>,
}

impl AliasStore {
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|source| SitePierError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        toml::from_str(&raw).map_err(|e| SitePierError::Config(e.to_string()))
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let serialized =
            toml::to_string_pretty(self).map_err(|e| SitePierError::Config(e.to_string()))?;
        let header = "# SitePier Custom Aliases\n# Managed independently from built-in definitions so updates preserve your aliases.\n\n";
        let full = format!("{header}{serialized}");
        atomic_write(path, full.as_bytes())
    }

    /// Return all effective aliases for an app (built-in minus suppressed + user custom).
    pub fn effective_aliases(&self, app_id: &str, builtin: &[String]) -> Vec<String> {
        let suppressed_norm: Vec<String> = self
            .suppressed
            .get(app_id)
            .map(|v| v.iter().map(|s| normalize(s)).collect())
            .unwrap_or_default();

        let mut merged = Vec::new();
        let mut seen = std::collections::BTreeSet::new();

        // User custom aliases first so they are easy to identify and inspect.
        if let Some(custom_list) = self.custom.get(app_id) {
            for alias in custom_list {
                let norm = normalize(alias);
                if !norm.is_empty() && seen.insert(norm) {
                    merged.push(alias.clone());
                }
            }
        }

        for alias in builtin {
            let norm = normalize(alias);
            if !norm.is_empty() && !suppressed_norm.contains(&norm) && seen.insert(norm) {
                merged.push(alias.clone());
            }
        }

        merged
    }

    /// Return only user-defined aliases for `app_id`.
    pub fn custom_aliases(&self, app_id: &str) -> &[String] {
        self.custom.get(app_id).map(|v| v.as_slice()).unwrap_or(&[])
    }

    /// Add a custom alias for `app_id`. Multiple aliases may point to the same app.
    pub fn add_alias(&mut self, app_id: &str, alias: &str, path: &Path) -> Result<bool> {
        let cleaned = alias.trim();
        let norm = normalize(cleaned);
        if norm.is_empty() {
            return Err(SitePierError::Config(
                "Alias cannot be empty or punctuation-only".to_string(),
            ));
        }

        // If this alias was previously suppressed, un-suppress it.
        if let Some(sup) = self.suppressed.get_mut(app_id) {
            sup.retain(|s| normalize(s) != norm);
            if sup.is_empty() {
                self.suppressed.remove(app_id);
            }
        }

        let list = self.custom.entry(app_id.to_string()).or_default();
        if list.iter().any(|existing| normalize(existing) == norm) {
            return Ok(false);
        }
        list.push(cleaned.to_string());
        self.save(path)?;
        Ok(true)
    }

    /// Remove an alias (removes from custom list, or suppresses if it was a built-in alias).
    pub fn remove_alias(
        &mut self,
        app_id: &str,
        alias: &str,
        builtin: &[String],
        path: &Path,
    ) -> Result<bool> {
        let norm = normalize(alias);
        if norm.is_empty() {
            return Ok(false);
        }

        let mut changed = false;
        if let Some(list) = self.custom.get_mut(app_id) {
            let before = list.len();
            list.retain(|existing| normalize(existing) != norm);
            if list.len() != before {
                changed = true;
            }
            if list.is_empty() {
                self.custom.remove(app_id);
            }
        }

        if builtin.iter().any(|b| normalize(b) == norm) {
            let sup = self.suppressed.entry(app_id.to_string()).or_default();
            if !sup.iter().any(|s| normalize(s) == norm) {
                sup.push(alias.trim().to_string());
                changed = true;
            }
        }

        if changed {
            self.save(path)?;
        }
        Ok(changed)
    }

    /// Edit an existing alias by replacing `old_alias` with `new_alias`.
    pub fn edit_alias(
        &mut self,
        app_id: &str,
        old_alias: &str,
        new_alias: &str,
        builtin: &[String],
        path: &Path,
    ) -> Result<()> {
        let new_norm = normalize(new_alias);
        if new_norm.is_empty() {
            return Err(SitePierError::Config(
                "Replacement alias cannot be empty".to_string(),
            ));
        }
        self.remove_alias(app_id, old_alias, builtin, path)?;
        self.add_alias(app_id, new_alias, path)?;
        Ok(())
    }

    /// Replace all user-defined aliases for a custom app (used when creating/editing custom apps).
    pub fn set_custom_aliases(
        &mut self,
        app_id: &str,
        aliases: Vec<String>,
        path: &Path,
    ) -> Result<()> {
        let mut deduped = Vec::new();
        let mut seen = std::collections::BTreeSet::new();
        for a in aliases {
            let trimmed = a.trim().to_string();
            let norm = normalize(&trimmed);
            if !norm.is_empty() && seen.insert(norm) {
                deduped.push(trimmed);
            }
        }
        if deduped.is_empty() {
            self.custom.remove(app_id);
        } else {
            self.custom.insert(app_id.to_string(), deduped);
        }
        self.save(path)
    }
}
