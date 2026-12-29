use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::catalog::{CatalogEntry, CatalogOrigin};
use crate::errors::{Result, SitePierError};
use crate::utils::validation::atomic_write;

#[derive(Debug, Default, Serialize, Deserialize)]
struct CustomCatalogFile {
    #[serde(default)]
    apps: Vec<CatalogEntry>,
}

/// Load user-defined custom web applications from `custom_apps.toml`.
pub fn load_custom_apps(path: &Path) -> Result<Vec<CatalogEntry>> {
    if !path.exists() {
        return Ok(Vec::new());
    }
    let raw = fs::read_to_string(path).map_err(|source| SitePierError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let parsed: CustomCatalogFile =
        toml::from_str(&raw).map_err(|e| SitePierError::Config(e.to_string()))?;

    Ok(parsed
        .apps
        .into_iter()
        .map(|mut a| {
            a.origin = CatalogOrigin::Custom;
            a
        })
        .collect())
}

/// Persist user-defined custom web applications atomically.
pub fn save_custom_apps(path: &Path, apps: &[CatalogEntry]) -> Result<()> {
    let payload = CustomCatalogFile {
        apps: apps.to_vec(),
    };
    let serialized =
        toml::to_string_pretty(&payload).map_err(|e| SitePierError::Config(e.to_string()))?;
    atomic_write(path, serialized.as_bytes())
}
