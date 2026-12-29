use std::path::Path;
use std::process::{Command, Stdio};

use crate::browser::{AppModeCapability, BrowserInstallation, BrowserKind, DetectedBrowser};
use crate::errors::{Result, SitePierError};
use crate::utils::validation::{validate_app_id, validate_url};

/// Safe, structured command representation (executable + argument vector).
///
/// Never uses shell interpolation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LaunchCommand {
    pub program: String,
    pub args: Vec<String>,
}

impl LaunchCommand {
    /// Return all tokens `[program, arg1, arg2, ...]`.
    pub fn argv(&self) -> Vec<String> {
        let mut all = Vec::with_capacity(1 + self.args.len());
        all.push(self.program.clone());
        all.extend(self.args.iter().cloned());
        all
    }
}

/// Return SitePier's canonical logical desktop ID (`sitepier-<app_id>`).
pub fn logical_desktop_id(app_id: &str) -> String {
    format!("sitepier-{app_id}")
}

/// Compute the deterministic runtime Wayland `app_id` / X11 `WM_CLASS` emitted by `browser`
/// for a managed web application.
///
/// On Wayland (`Ozone/Wayland`), Chromium-based browsers ignore `--class=` for `--app=<URL>`
/// windows and deterministically derive `xdg_toplevel.app_id` from Chromium's
/// `GenerateApplicationNameFromURL(GURL)`:
/// `<prefix>-<host>_<sanitized_path>-Default`
/// (e.g. `https://www.youtube.com/` -> `chrome-www.youtube.com__-Default`,
/// `https://example.com/foo/bar` -> `chrome-example.com__foo_bar-Default`).
///
/// Passing this exact same value via `--class=<wm_class>` ensures both Wayland and X11
/// report the identical window class matching `StartupWMClass` and the window-class binding entry.
///
/// Firefox and LibreWolf honor `--class` / `--name`, so they use `sitepier-<app_id>`.
pub fn resolve_runtime_wm_class(browser: BrowserKind, app_id: &str, url: &str) -> Result<String> {
    validate_app_id(app_id)?;
    let validated = validate_url(url)?;

    if browser.is_chromium_based() {
        let prefix = chromium_wm_class_prefix(browser);
        let app_name = chromium_url_app_name(&validated);
        Ok(format!("{prefix}-{app_name}-Default"))
    } else {
        Ok(logical_desktop_id(app_id))
    }
}

fn chromium_wm_class_prefix(browser: BrowserKind) -> &'static str {
    match browser {
        BrowserKind::GoogleChrome | BrowserKind::Chromium => "chrome",
        BrowserKind::Brave => "brave",
        BrowserKind::MicrosoftEdge => "msedge",
        BrowserKind::Vivaldi => "vivaldi",
        BrowserKind::Firefox | BrowserKind::LibreWolf => "sitepier",
    }
}

/// Replicates Chromium's `web_app::GenerateApplicationNameFromURL` + Linux path sanitization:
/// `url.host() + "_" + url.path()` with path-illegal characters (notably `/`) replaced by `_`.
/// Query strings, fragments, and ports are excluded, matching Chromium `GURL::host()` + `GURL::path()`.
fn chromium_url_app_name(url: &url::Url) -> String {
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    let path = url.path();
    let raw = if path.is_empty() {
        format!("{host}_/")
    } else {
        format!("{host}_{path}")
    };

    let mut sanitized = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
            sanitized.push(ch);
        } else {
            sanitized.push('_');
        }
    }
    sanitized
}

/// Build the browser-specific launch command for a web application.
pub fn build_launch_command(
    browser: &DetectedBrowser,
    url: &str,
    wm_class: &str,
    isolated_profile_dir: Option<&Path>,
) -> Result<LaunchCommand> {
    let validated = validate_url(url)?;
    let url_str = validated.as_str();

    let (program, mut args) = match &browser.installation {
        BrowserInstallation::NativeBinary(bin) => (bin.display().to_string(), Vec::new()),
        BrowserInstallation::Flatpak {
            flatpak_bin,
            app_id,
        } => (
            flatpak_bin.display().to_string(),
            vec!["run".to_string(), app_id.clone()],
        ),
    };

    match browser.capability {
        AppModeCapability::ChromiumAppMode => {
            args.push(format!("--app={url_str}"));
            if !wm_class.is_empty() {
                args.push(format!("--class={wm_class}"));
            }
            if let Some(profile_dir) = isolated_profile_dir {
                args.push(format!("--user-data-dir={}", profile_dir.display()));
            }
        }
        AppModeCapability::FirefoxSsb => {
            if !wm_class.is_empty() {
                args.push("--class".to_string());
                args.push(wm_class.to_string());
                args.push("--name".to_string());
                args.push(wm_class.to_string());
            }
            args.push("--ssb".to_string());
            args.push(url_str.to_string());
        }
        AppModeCapability::NewWindowFallback => {
            if !wm_class.is_empty() {
                args.push("--class".to_string());
                args.push(wm_class.to_string());
                args.push("--name".to_string());
                args.push(wm_class.to_string());
            }
            args.push("--new-window".to_string());
            args.push(url_str.to_string());
        }
    }

    Ok(LaunchCommand { program, args })
}

/// Spawn the launch command detached from the terminal's stdio so the TUI or CLI remains clean.
pub fn spawn_detached(cmd: &LaunchCommand) -> Result<()> {
    Command::new(&cmd.program)
        .args(&cmd.args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|source| SitePierError::Io {
            path: cmd.program.clone().into(),
            source,
        })?;
    Ok(())
}
