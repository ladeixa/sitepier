use std::env;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::browser::{AppModeCapability, BrowserInstallation, BrowserKind, DetectedBrowser};

struct BrowserProbeSpec {
    kind: BrowserKind,
    binary_names: &'static [&'static str],
    flatpak_ids: &'static [&'static str],
}

const BROWSER_SPECS: &[BrowserProbeSpec] = &[
    BrowserProbeSpec {
        kind: BrowserKind::Chromium,
        binary_names: &["chromium", "chromium-browser"],
        flatpak_ids: &["org.chromium.Chromium"],
    },
    BrowserProbeSpec {
        kind: BrowserKind::GoogleChrome,
        binary_names: &["google-chrome-stable", "google-chrome"],
        flatpak_ids: &["com.google.Chrome"],
    },
    BrowserProbeSpec {
        kind: BrowserKind::Brave,
        binary_names: &["brave", "brave-browser", "brave-browser-stable"],
        flatpak_ids: &["com.brave.Browser"],
    },
    BrowserProbeSpec {
        kind: BrowserKind::MicrosoftEdge,
        binary_names: &["microsoft-edge-stable", "microsoft-edge"],
        flatpak_ids: &["com.microsoft.Edge"],
    },
    BrowserProbeSpec {
        kind: BrowserKind::Vivaldi,
        binary_names: &["vivaldi-stable", "vivaldi"],
        flatpak_ids: &["com.vivaldi.Vivaldi"],
    },
    BrowserProbeSpec {
        kind: BrowserKind::Firefox,
        binary_names: &["firefox", "firefox-esr"],
        flatpak_ids: &["org.mozilla.firefox"],
    },
    BrowserProbeSpec {
        kind: BrowserKind::LibreWolf,
        binary_names: &["librewolf"],
        flatpak_ids: &["io.gitlab.librewolf-community"],
    },
];

/// Detect all supported browsers installed on the current system via `PATH` and optional Flatpak.
pub fn detect_browsers() -> Vec<DetectedBrowser> {
    let path_dirs: Vec<PathBuf> = env::var_os("PATH")
        .map(|p| env::split_paths(&p).collect())
        .unwrap_or_default();

    detect_browsers_in_dirs(&path_dirs, true)
}

/// Detect browsers searching specific directories (testable without mutating process `PATH`).
pub fn detect_browsers_in_dirs(
    search_dirs: &[PathBuf],
    check_flatpak: bool,
) -> Vec<DetectedBrowser> {
    let mut detected = Vec::new();
    let flatpak_bin = if check_flatpak {
        find_executable_in_dirs("flatpak", search_dirs)
    } else {
        None
    };
    let installed_flatpaks = flatpak_bin
        .as_deref()
        .map(list_installed_flatpak_apps)
        .unwrap_or_default();

    for spec in BROWSER_SPECS {
        let mut found_native = None;
        for bin in spec.binary_names {
            if let Some(path) = find_executable_in_dirs(bin, search_dirs) {
                found_native = Some(path);
                break;
            }
        }

        if let Some(bin_path) = found_native {
            let (capability, notes) = probe_capabilities(spec.kind, Some(&bin_path));
            detected.push(DetectedBrowser {
                kind: spec.kind,
                installation: BrowserInstallation::NativeBinary(bin_path),
                capability,
                notes,
            });
            continue;
        }

        if let Some(fp_bin) = &flatpak_bin {
            for fp_id in spec.flatpak_ids {
                if installed_flatpaks.iter().any(|id| id == fp_id) {
                    let (capability, notes) = probe_capabilities(spec.kind, None);
                    detected.push(DetectedBrowser {
                        kind: spec.kind,
                        installation: BrowserInstallation::Flatpak {
                            flatpak_bin: fp_bin.clone(),
                            app_id: (*fp_id).to_string(),
                        },
                        capability,
                        notes,
                    });
                    break;
                }
            }
        }
    }

    detected
}

/// Find an executable binary by name in a list of directories.
pub fn find_executable_in_dirs(binary: &str, dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        let candidate = dir.join(binary);
        if is_executable(&candidate) {
            return Some(candidate);
        }
    }
    None
}

/// Check if an executable exists on the current process `PATH`.
pub fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_dirs: Vec<PathBuf> = env::var_os("PATH")
        .map(|p| env::split_paths(&p).collect())
        .unwrap_or_default();
    find_executable_in_dirs(binary, &path_dirs)
}

fn is_executable(path: &Path) -> bool {
    if let Ok(meta) = fs::metadata(path) {
        meta.is_file() && (meta.permissions().mode() & 0o111 != 0)
    } else {
        false
    }
}

/// Probe actual browser capabilities instead of blindly assuming flags.
fn probe_capabilities(
    kind: BrowserKind,
    binary: Option<&Path>,
) -> (AppModeCapability, Option<String>) {
    if kind.is_chromium_based() {
        return (AppModeCapability::ChromiumAppMode, None);
    }

    // Firefox / LibreWolf: verify whether `--ssb` is actually supported by this build.
    if let Some(bin) = binary {
        if probe_firefox_supports_ssb(bin) {
            return (
                AppModeCapability::FirefoxSsb,
                Some("Detected native --ssb support on this Firefox build".to_string()),
            );
        }
    }

    (
        AppModeCapability::NewWindowFallback,
        Some(
            "Modern Firefox/LibreWolf builds removed native --ssb; SitePier opens a dedicated window via --new-window. For chromeless standalone windows, select a Chromium-based browser."
                .to_string(),
        ),
    )
}

fn probe_firefox_supports_ssb(binary: &Path) -> bool {
    // Only probe `--help` (safe, read-only, exits immediately).
    match Command::new(binary).arg("--help").output() {
        Ok(out) => {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let stderr = String::from_utf8_lossy(&out.stderr);
            stdout.contains("--ssb") || stderr.contains("--ssb")
        }
        Err(_) => false,
    }
}

fn list_installed_flatpak_apps(flatpak_bin: &Path) -> Vec<String> {
    match Command::new(flatpak_bin)
        .args(["list", "--app", "--columns=application"])
        .output()
    {
        Ok(out) if out.status.success() => String::from_utf8_lossy(&out.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => Vec::new(),
    }
}

/// Pick the best browser according to per-app override -> default browser -> best detected browser.
pub fn resolve_browser<'a>(
    detected: &'a [DetectedBrowser],
    per_app_override: Option<&str>,
    default_browser: Option<&str>,
) -> Option<&'a DetectedBrowser> {
    if let Some(wanted) = per_app_override {
        if let Some(found) = find_matching_browser(detected, wanted) {
            return Some(found);
        }
    }
    if let Some(wanted) = default_browser {
        if let Some(found) = find_matching_browser(detected, wanted) {
            return Some(found);
        }
    }

    // Prefer browsers with native standalone app mode first.
    detected
        .iter()
        .find(|b| b.capability.is_standalone())
        .or_else(|| detected.first())
}

pub fn find_matching_browser<'a>(
    detected: &'a [DetectedBrowser],
    id_or_name: &str,
) -> Option<&'a DetectedBrowser> {
    if let Some(kind) = BrowserKind::from_id(id_or_name) {
        if let Some(b) = detected.iter().find(|b| b.kind == kind) {
            return Some(b);
        }
    }
    let lowered = id_or_name.trim().to_ascii_lowercase();
    detected
        .iter()
        .find(|b| b.id() == lowered || b.display_name().to_ascii_lowercase() == lowered)
}
