use std::env;
use std::fs;
use std::path::{Path, PathBuf};

use crate::errors::{Result, SitePierError};

/// Resolved XDG Base Directory paths for SitePier.
///
/// Strictly follows the freedesktop.org XDG Base Directory Specification without
/// hardcoding `/home/...` or distribution-specific paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct XdgPaths {
    /// `~/.config/sitepier` (or `$XDG_CONFIG_HOME/sitepier`)
    pub config_dir: PathBuf,
    /// `~/.local/share/sitepier` (or `$XDG_DATA_HOME/sitepier`)
    pub data_dir: PathBuf,
    /// `~/.cache/sitepier` (or `$XDG_CACHE_HOME/sitepier`)
    pub cache_dir: PathBuf,
    /// `~/.local/share/applications` (or `$XDG_DATA_HOME/applications`)
    pub applications_dir: PathBuf,
    /// `~/.local/share/icons/hicolor` (or `$XDG_DATA_HOME/icons/hicolor`)
    pub icons_hicolor_dir: PathBuf,
    /// `~/.local/share/sitepier/icons`
    pub sitepier_icons_dir: PathBuf,
    /// `~/.local/share/sitepier/apps`
    pub apps_dir: PathBuf,
}

impl XdgPaths {
    /// Resolve XDG paths from the current process environment.
    pub fn from_env() -> Result<Self> {
        let home = env::var_os("HOME")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .ok_or_else(|| {
                SitePierError::XdgError(
                    "HOME environment variable is not set; cannot resolve XDG directories"
                        .to_string(),
                )
            })?;

        let xdg_config_home =
            resolve_xdg_var("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let xdg_data_home =
            resolve_xdg_var("XDG_DATA_HOME").unwrap_or_else(|| home.join(".local/share"));
        let xdg_cache_home =
            resolve_xdg_var("XDG_CACHE_HOME").unwrap_or_else(|| home.join(".cache"));

        Ok(Self::from_roots(
            xdg_config_home,
            xdg_data_home,
            xdg_cache_home,
        ))
    }

    /// Construct XDG paths from explicit root directories (useful for testing and sandboxing).
    pub fn from_roots(config_home: PathBuf, data_home: PathBuf, cache_home: PathBuf) -> Self {
        let data_dir = data_home.join("sitepier");
        Self {
            config_dir: config_home.join("sitepier"),
            applications_dir: data_home.join("applications"),
            icons_hicolor_dir: data_home.join("icons").join("hicolor"),
            sitepier_icons_dir: data_dir.join("icons"),
            apps_dir: data_dir.join("apps"),
            data_dir,
            cache_dir: cache_home.join("sitepier"),
        }
    }

    pub fn config_file(&self) -> PathBuf {
        self.config_dir.join("config.toml")
    }

    pub fn aliases_file(&self) -> PathBuf {
        self.config_dir.join("aliases.toml")
    }

    pub fn custom_catalog_file(&self) -> PathBuf {
        self.config_dir.join("custom_apps.toml")
    }

    pub fn extra_catalogs_dir(&self) -> PathBuf {
        self.config_dir.join("catalog.d")
    }

    pub fn registry_file(&self) -> PathBuf {
        self.data_dir.join("installed.toml")
    }

    pub fn icon_cache_dir(&self) -> PathBuf {
        self.cache_dir.join("icons")
    }

    pub fn app_dir(&self, app_id: &str) -> PathBuf {
        self.apps_dir.join(app_id)
    }

    pub fn desktop_file(&self, app_id: &str) -> PathBuf {
        self.applications_dir
            .join(format!("sitepier-{app_id}.desktop"))
    }

    pub fn window_class_desktop_file(&self, wm_class: &str) -> PathBuf {
        self.applications_dir.join(format!("{wm_class}.desktop"))
    }

    pub fn hicolor_icon_path(&self, app_id: &str, size: u32) -> PathBuf {
        self.hicolor_named_icon_path(&format!("sitepier-{app_id}"), size)
    }

    pub fn hicolor_named_icon_path(&self, icon_name: &str, size: u32) -> PathBuf {
        self.icons_hicolor_dir
            .join(format!("{size}x{size}"))
            .join("apps")
            .join(format!("{icon_name}.png"))
    }

    pub fn hicolor_svg_path(&self, app_id: &str) -> PathBuf {
        self.hicolor_named_svg_path(&format!("sitepier-{app_id}"))
    }

    pub fn hicolor_named_svg_path(&self, icon_name: &str) -> PathBuf {
        self.icons_hicolor_dir
            .join("scalable")
            .join("apps")
            .join(format!("{icon_name}.svg"))
    }

    /// Ensure all required SitePier directories exist.
    pub fn ensure_dirs(&self) -> Result<()> {
        for dir in [
            &self.config_dir,
            &self.data_dir,
            &self.cache_dir,
            &self.applications_dir,
            &self.sitepier_icons_dir,
            &self.apps_dir,
            &self.icon_cache_dir(),
            &self.extra_catalogs_dir(),
        ] {
            create_dir_all_checked(dir)?;
        }
        Ok(())
    }
}

/// Per XDG Base Directory Specification, relative paths in XDG_* variables must be ignored.
fn resolve_xdg_var(key: &str) -> Option<PathBuf> {
    let val = env::var_os(key)?;
    if val.is_empty() {
        return None;
    }
    let path = PathBuf::from(val);
    if path.is_absolute() {
        Some(path)
    } else {
        None
    }
}

pub fn create_dir_all_checked(path: &Path) -> Result<()> {
    fs::create_dir_all(path).map_err(|source| SitePierError::Io {
        path: path.to_path_buf(),
        source,
    })
}
