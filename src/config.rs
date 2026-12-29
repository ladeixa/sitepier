use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};
use toml_edit::{DocumentMut, Item, Table};

use crate::errors::{Result, SitePierError};
use crate::utils::validation::atomic_write;

/// Full SitePier configuration stored in `$XDG_CONFIG_HOME/sitepier/config.toml`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeConfig,
    pub browser: BrowserConfig,
    pub search: SearchConfig,
    pub icons: IconConfig,
    pub keybindings: KeybindingsConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeConfig {
    /// Terminal-native palette mode:
    /// "terminal" (default, ANSI 0..=15 + Color::Reset),
    /// "terminal-material" (End4Dots Material 3 slots 243/244/245 + ANSI + Color::Reset),
    /// "terminal-minimal", "terminal-contrast"
    pub preset: String,
    pub primary: Option<String>,
    pub secondary: Option<String>,
    pub accent: Option<String>,
    pub background: Option<String>,
    pub surface: Option<String>,
    pub text: Option<String>,
    pub muted: Option<String>,
    pub success: Option<String>,
    pub warning: Option<String>,
    pub error: Option<String>,
    pub border: Option<String>,
}

impl Default for ThemeConfig {
    fn default() -> Self {
        Self {
            preset: "terminal".to_string(),
            primary: None,
            secondary: None,
            accent: None,
            background: None,
            surface: None,
            text: None,
            muted: None,
            success: None,
            warning: None,
            error: None,
            border: None,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct BrowserConfig {
    /// Preferred default browser ID (e.g. "chromium", "google-chrome", "brave", "firefox").
    pub default: Option<String>,
    /// Per-application browser overrides: app_id -> browser_id.
    pub per_app: BTreeMap<String, String>,
    /// Whether Chromium-based web apps should use an isolated SitePier-managed profile directory
    /// under `~/.local/share/sitepier/apps/<id>/profile` (opt-in; default false so existing
    /// browser profiles are never altered).
    pub use_isolated_profiles: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchConfig {
    /// Minimum fuzzy similarity score in [0.0, 1.0]. Lower values are more tolerant of typos.
    pub fuzzy_threshold: f64,
    /// Maximum results returned for search queries (0 = unlimited).
    pub max_results: usize,
    /// Include application descriptions when keyword matching.
    pub match_descriptions: bool,
}

impl Default for SearchConfig {
    fn default() -> Self {
        Self {
            fuzzy_threshold: 0.52,
            max_results: 50,
            match_descriptions: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct IconConfig {
    /// Primary PNG resolution generated for desktop entries.
    pub preferred_size: u32,
    /// Additional hicolor icon sizes generated.
    pub extra_sizes: Vec<u32>,
    /// Preferred SVG-to-PNG converter: "auto", "builtin", "rsvg-convert", "magick", "inkscape".
    pub converter: String,
    /// HTTP timeout in seconds when downloading official icons.
    pub download_timeout_secs: u64,
    /// Generate a clearly marked unofficial fallback icon when offline or upstream fails.
    pub allow_generated_fallback: bool,
}

impl Default for IconConfig {
    fn default() -> Self {
        Self {
            preferred_size: 256,
            extra_sizes: vec![64, 128],
            converter: "auto".to_string(),
            download_timeout_secs: 15,
            allow_generated_fallback: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct KeybindingsConfig {
    pub search: String,
    pub install: String,
    pub launch: String,
    pub remove: String,
    pub add: String,
    pub edit: String,
    pub settings: String,
    pub help: String,
    pub quit: String,
}

impl Default for KeybindingsConfig {
    fn default() -> Self {
        Self {
            search: "/".to_string(),
            install: "i".to_string(),
            launch: "l".to_string(),
            remove: "d".to_string(),
            add: "a".to_string(),
            edit: "e".to_string(),
            settings: "s".to_string(),
            help: "?".to_string(),
            quit: "q".to_string(),
        }
    }
}

impl Config {
    /// Load configuration from `path`. If the file does not exist, returns defaults.
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = fs::read_to_string(path).map_err(|source| SitePierError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let mut cfg: Config =
            toml::from_str(&raw).map_err(|e| SitePierError::Config(e.to_string()))?;
        cfg.sanitize();
        Ok(cfg)
    }

    /// Ensure configuration exists on disk (creating a clean default file if absent).
    pub fn load_or_create(path: &Path) -> Result<Self> {
        if !path.exists() {
            let cfg = Self::default();
            cfg.save(path)?;
            return Ok(cfg);
        }
        Self::load(path)
    }

    /// Save configuration while preserving any unknown user-defined keys, tables, and comments.
    pub fn save(&self, path: &Path) -> Result<()> {
        let mut doc = if path.exists() {
            let existing = fs::read_to_string(path).map_err(|source| SitePierError::Io {
                path: path.to_path_buf(),
                source,
            })?;
            existing
                .parse::<DocumentMut>()
                .unwrap_or_else(|_| DocumentMut::new())
        } else {
            let header = "# SitePier Configuration\n# Unknown keys and custom comments are preserved across updates.\n\n";
            header
                .parse::<DocumentMut>()
                .unwrap_or_else(|_| DocumentMut::new())
        };

        let serialized_str =
            toml::to_string_pretty(self).map_err(|e| SitePierError::Config(e.to_string()))?;
        let new_doc = serialized_str
            .parse::<DocumentMut>()
            .map_err(|e| SitePierError::Config(e.to_string()))?;

        merge_tables(doc.as_table_mut(), new_doc.as_table());

        atomic_write(path, doc.to_string().as_bytes())
    }

    fn sanitize(&mut self) {
        self.search.fuzzy_threshold = self.search.fuzzy_threshold.clamp(0.1, 1.0);
        if self.icons.preferred_size < 16 || self.icons.preferred_size > 1024 {
            self.icons.preferred_size = 256;
        }
        if self.icons.download_timeout_secs == 0 || self.icons.download_timeout_secs > 120 {
            self.icons.download_timeout_secs = 15;
        }
    }
}

/// Recursively merge `src` keys into `dst`, overwriting known keys while keeping unknown keys intact.
fn merge_tables(dst: &mut Table, src: &Table) {
    for (key, src_item) in src.iter() {
        match (dst.get_mut(key), src_item) {
            (Some(Item::Table(dst_sub)), Item::Table(src_sub)) => {
                merge_tables(dst_sub, src_sub);
            }
            _ => {
                dst.insert(key, src_item.clone());
            }
        }
    }
}
