pub mod detect;
pub mod launch;

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

/// Supported browser families.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserKind {
    Chromium,
    GoogleChrome,
    Brave,
    MicrosoftEdge,
    Vivaldi,
    Firefox,
    LibreWolf,
}

impl BrowserKind {
    pub fn id(&self) -> &'static str {
        match self {
            BrowserKind::Chromium => "chromium",
            BrowserKind::GoogleChrome => "google-chrome",
            BrowserKind::Brave => "brave",
            BrowserKind::MicrosoftEdge => "microsoft-edge",
            BrowserKind::Vivaldi => "vivaldi",
            BrowserKind::Firefox => "firefox",
            BrowserKind::LibreWolf => "librewolf",
        }
    }

    pub fn display_name(&self) -> &'static str {
        match self {
            BrowserKind::Chromium => "Chromium",
            BrowserKind::GoogleChrome => "Google Chrome",
            BrowserKind::Brave => "Brave",
            BrowserKind::MicrosoftEdge => "Microsoft Edge",
            BrowserKind::Vivaldi => "Vivaldi",
            BrowserKind::Firefox => "Firefox",
            BrowserKind::LibreWolf => "LibreWolf",
        }
    }

    pub fn is_chromium_based(&self) -> bool {
        matches!(
            self,
            BrowserKind::Chromium
                | BrowserKind::GoogleChrome
                | BrowserKind::Brave
                | BrowserKind::MicrosoftEdge
                | BrowserKind::Vivaldi
        )
    }

    pub fn from_id(id: &str) -> Option<Self> {
        match id.trim().to_ascii_lowercase().as_str() {
            "chromium" | "chromium-browser" => Some(BrowserKind::Chromium),
            "google-chrome" | "google-chrome-stable" | "chrome" => Some(BrowserKind::GoogleChrome),
            "brave" | "brave-browser" => Some(BrowserKind::Brave),
            "microsoft-edge" | "microsoft-edge-stable" | "edge" => Some(BrowserKind::MicrosoftEdge),
            "vivaldi" | "vivaldi-stable" => Some(BrowserKind::Vivaldi),
            "firefox" | "firefox-esr" => Some(BrowserKind::Firefox),
            "librewolf" => Some(BrowserKind::LibreWolf),
            _ => None,
        }
    }

    pub fn all() -> &'static [BrowserKind] {
        &[
            BrowserKind::Chromium,
            BrowserKind::GoogleChrome,
            BrowserKind::Brave,
            BrowserKind::MicrosoftEdge,
            BrowserKind::Vivaldi,
            BrowserKind::Firefox,
            BrowserKind::LibreWolf,
        ]
    }
}

/// Detected standalone application-mode capability of a browser binary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum AppModeCapability {
    /// Chromium-based native standalone app window (`--app=<URL>`).
    ChromiumAppMode,
    /// Firefox-based native Site-Specific Browser flag (`--ssb <URL>`), only when verified on binary.
    FirefoxSsb,
    /// Browser does not advertise native standalone app mode; opens in a dedicated new window.
    NewWindowFallback,
}

impl AppModeCapability {
    pub fn description(&self) -> &'static str {
        match self {
            AppModeCapability::ChromiumAppMode => "Native standalone app window (--app)",
            AppModeCapability::FirefoxSsb => "Site-specific browser mode (--ssb)",
            AppModeCapability::NewWindowFallback => {
                "Dedicated browser window fallback (--new-window; standalone app mode unavailable)"
            }
        }
    }

    pub fn is_standalone(&self) -> bool {
        !matches!(self, AppModeCapability::NewWindowFallback)
    }
}

/// How the detected browser is invoked.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum BrowserInstallation {
    /// Native executable found on PATH.
    NativeBinary(PathBuf),
    /// Flatpak application (`flatpak run <app_id>`).
    Flatpak {
        flatpak_bin: PathBuf,
        app_id: String,
    },
}

/// Complete metadata for an installed browser detected on the host system.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DetectedBrowser {
    pub kind: BrowserKind,
    pub installation: BrowserInstallation,
    pub capability: AppModeCapability,
    pub notes: Option<String>,
}

impl DetectedBrowser {
    pub fn id(&self) -> &'static str {
        self.kind.id()
    }

    pub fn display_name(&self) -> String {
        match &self.installation {
            BrowserInstallation::NativeBinary(_) => self.kind.display_name().to_string(),
            BrowserInstallation::Flatpak { .. } => {
                format!("{} (Flatpak)", self.kind.display_name())
            }
        }
    }

    pub fn executable_summary(&self) -> String {
        match &self.installation {
            BrowserInstallation::NativeBinary(p) => p.display().to_string(),
            BrowserInstallation::Flatpak { app_id, .. } => format!("flatpak run {app_id}"),
        }
    }
}
