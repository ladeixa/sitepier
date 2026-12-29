use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use crate::browser::detect::find_executable_in_dirs;
use crate::browser::launch::LaunchCommand;
use crate::errors::{Result, SitePierError};
use crate::installer::desktop::{escape_string_value, format_exec_field};
use crate::installer::icons::convert_svg_to_png;
use crate::utils::validation::{atomic_write, ensure_within_dir};
use crate::utils::xdg::XdgPaths;

/// Dedicated Wayland `app_id` / X11 `WM_CLASS` used by SitePier's own TUI window.
pub const SITEPIER_WM_CLASS: &str = "sitepier";

/// Freedesktop desktop entry filename for SitePier itself (`DesktopEntries.byId("sitepier")`).
pub const SITEPIER_DESKTOP_FILENAME: &str = "sitepier.desktop";

/// Ownership marker written into SitePier's own desktop entry so removal is always safe.
pub const SITEPIER_SELF_MANAGED_KEY: &str = "X-SitePier-Self=true";

/// Embedded official SitePier brand SVG icon (pure vector geometry, zero font dependencies).
pub const SITEPIER_ICON_SVG: &str = include_str!("../../assets/sitepier.svg");

/// Supported terminal emulators capable of launching SitePier's TUI with a dedicated window class.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalKind {
    Kitty,
    Foot,
    Alacritty,
    Ghostty,
    WezTerm,
    GnomeTerminal,
    Konsole,
    Xfce4Terminal,
    Xterm,
}

impl TerminalKind {
    pub fn id(&self) -> &'static str {
        match self {
            TerminalKind::Kitty => "kitty",
            TerminalKind::Foot => "foot",
            TerminalKind::Alacritty => "alacritty",
            TerminalKind::Ghostty => "ghostty",
            TerminalKind::WezTerm => "wezterm",
            TerminalKind::GnomeTerminal => "gnome-terminal",
            TerminalKind::Konsole => "konsole",
            TerminalKind::Xfce4Terminal => "xfce4-terminal",
            TerminalKind::Xterm => "xterm",
        }
    }

    pub fn supports_dedicated_class(&self) -> bool {
        matches!(
            self,
            TerminalKind::Kitty
                | TerminalKind::Foot
                | TerminalKind::Alacritty
                | TerminalKind::Ghostty
                | TerminalKind::WezTerm
                | TerminalKind::GnomeTerminal
                | TerminalKind::Xterm
        )
    }

    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "kitty" => Some(TerminalKind::Kitty),
            "foot" => Some(TerminalKind::Foot),
            "alacritty" => Some(TerminalKind::Alacritty),
            "ghostty" => Some(TerminalKind::Ghostty),
            "wezterm" => Some(TerminalKind::WezTerm),
            "gnome-terminal" => Some(TerminalKind::GnomeTerminal),
            "konsole" => Some(TerminalKind::Konsole),
            "xfce4-terminal" => Some(TerminalKind::Xfce4Terminal),
            "xterm" => Some(TerminalKind::Xterm),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetectedTerminal {
    pub kind: TerminalKind,
    pub binary: PathBuf,
}

/// Detect the preferred installed terminal emulator on `PATH` (preferring Kitty first).
pub fn detect_terminal(preferred: Option<&str>) -> Option<DetectedTerminal> {
    let dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    detect_terminal_in_dirs(&dirs, preferred)
}

/// Detect terminal emulators within specific directories (testable without mutating `PATH`).
pub fn detect_terminal_in_dirs(
    dirs: &[PathBuf],
    preferred: Option<&str>,
) -> Option<DetectedTerminal> {
    if let Some(pref) = preferred {
        if let Some(kind) = TerminalKind::from_name(pref) {
            if let Some(bin) = find_executable_in_dirs(kind.id(), dirs) {
                return Some(DetectedTerminal { kind, binary: bin });
            }
        }
    }

    const PRIORITY: &[TerminalKind] = &[
        TerminalKind::Kitty,
        TerminalKind::Foot,
        TerminalKind::Alacritty,
        TerminalKind::Ghostty,
        TerminalKind::WezTerm,
        TerminalKind::GnomeTerminal,
        TerminalKind::Konsole,
        TerminalKind::Xfce4Terminal,
        TerminalKind::Xterm,
    ];

    for &kind in PRIORITY {
        if let Some(bin) = find_executable_in_dirs(kind.id(), dirs) {
            return Some(DetectedTerminal { kind, binary: bin });
        }
    }
    None
}

/// Build the argv launch command that opens SitePier's TUI in a dedicated terminal window
/// with window class `sitepier`, without affecting other terminal windows or global config.
pub fn build_self_launch_command(
    terminal: &DetectedTerminal,
    sitepier_binary: &Path,
) -> LaunchCommand {
    let bin = sitepier_binary.display().to_string();
    let program = terminal.binary.display().to_string();
    let args = match terminal.kind {
        TerminalKind::Kitty => vec![
            format!("--class={SITEPIER_WM_CLASS}"),
            "--title=SitePier".to_string(),
            "--".to_string(),
            bin,
        ],
        TerminalKind::Foot => vec![
            format!("--app-id={SITEPIER_WM_CLASS}"),
            "--title=SitePier".to_string(),
            "--".to_string(),
            bin,
        ],
        TerminalKind::Alacritty => vec![
            "--class".to_string(),
            SITEPIER_WM_CLASS.to_string(),
            "--title".to_string(),
            "SitePier".to_string(),
            "-e".to_string(),
            bin,
        ],
        TerminalKind::Ghostty => vec![
            format!("--class={SITEPIER_WM_CLASS}"),
            "--title=SitePier".to_string(),
            "-e".to_string(),
            bin,
        ],
        TerminalKind::WezTerm => vec![
            "start".to_string(),
            "--class".to_string(),
            SITEPIER_WM_CLASS.to_string(),
            "--".to_string(),
            bin,
        ],
        TerminalKind::GnomeTerminal => vec![
            format!("--class={SITEPIER_WM_CLASS}"),
            "--title=SitePier".to_string(),
            "--".to_string(),
            bin,
        ],
        TerminalKind::Konsole => vec![
            "--qwindowtitle".to_string(),
            "SitePier".to_string(),
            "-e".to_string(),
            bin,
        ],
        TerminalKind::Xfce4Terminal => vec!["--title=SitePier".to_string(), "-x".to_string(), bin],
        TerminalKind::Xterm => vec![
            "-class".to_string(),
            SITEPIER_WM_CLASS.to_string(),
            "-T".to_string(),
            "SitePier".to_string(),
            "-e".to_string(),
            bin,
        ],
    };

    LaunchCommand { program, args }
}

/// Render SitePier's own freedesktop.org `.desktop` entry.
///
/// Uses `Terminal=false` together with an explicit terminal launcher command carrying
/// `--class=sitepier` (e.g. Kitty) and `StartupWMClass=sitepier` so desktop bars and
/// compositors (Hyprland + Quickshell, GNOME, KDE, Sway) bind the running window to
/// `sitepier.desktop` and its icon rather than the generic terminal icon.
pub fn render_self_desktop_entry(exec: &LaunchCommand, icon_path: &Path) -> Result<String> {
    let exec_line = format_exec_field(exec)?;
    let icon_line = escape_string_value(&icon_path.display().to_string());

    let mut out = String::new();
    out.push_str("[Desktop Entry]\n");
    out.push_str("Version=1.0\n");
    out.push_str("Type=Application\n");
    out.push_str("Name=SitePier\n");
    out.push_str("GenericName=Web App Manager\n");
    out.push_str("Comment=Cross-distribution interactive Linux TUI Web App Manager\n");
    out.push_str(&format!("Exec={exec_line}\n"));
    out.push_str(&format!("Icon={icon_line}\n"));
    out.push_str("Terminal=false\n");
    out.push_str("Categories=Utility;\n");
    out.push_str("Keywords=webapp;web;browser;tui;desktop;launcher;\n");
    out.push_str("StartupNotify=true\n");
    out.push_str(&format!("StartupWMClass={SITEPIER_WM_CLASS}\n"));
    out.push_str(&format!("{SITEPIER_SELF_MANAGED_KEY}\n"));
    Ok(out)
}

/// Result returned when installing SitePier's own desktop launcher and icon.
#[derive(Debug, Clone)]
pub struct SelfDesktopInstallReport {
    pub desktop_file: PathBuf,
    pub icon_png: PathBuf,
    pub icon_svg: PathBuf,
    pub hicolor_files: Vec<PathBuf>,
    pub terminal: DetectedTerminal,
    pub exec_command: LaunchCommand,
    pub wm_class: String,
    pub warnings: Vec<String>,
}

/// Current status of SitePier's own desktop integration.
#[derive(Debug, Clone)]
pub struct SelfDesktopStatus {
    pub desktop_file: PathBuf,
    pub installed: bool,
    pub icon_png_present: bool,
    pub wm_class: Option<String>,
    pub exec_line: Option<String>,
    pub detected_terminal: Option<DetectedTerminal>,
}

/// Install SitePier's own application icon (SVG + multi-size PNGs) and `sitepier.desktop`
/// launcher configured with a dedicated window class (`sitepier`).
pub fn install_self_desktop(
    xdg: &XdgPaths,
    sitepier_binary: &Path,
    terminal_override: Option<&str>,
    converter: &str,
) -> Result<SelfDesktopInstallReport> {
    xdg.ensure_dirs()?;

    let terminal = detect_terminal(terminal_override).ok_or_else(|| {
        SitePierError::Config(
            "No supported terminal emulator found on PATH (looked for kitty, foot, alacritty, ghostty, wezterm, gnome-terminal, konsole, xfce4-terminal, xterm)."
                .to_string(),
        )
    })?;

    install_self_desktop_with_terminal(xdg, sitepier_binary, &terminal, converter)
}

/// Install SitePier's desktop integration using a specific detected terminal (ideal for testing).
pub fn install_self_desktop_with_terminal(
    xdg: &XdgPaths,
    sitepier_binary: &Path,
    terminal: &DetectedTerminal,
    converter: &str,
) -> Result<SelfDesktopInstallReport> {
    xdg.ensure_dirs()?;

    let desktop_file = ensure_within_dir(
        &xdg.applications_dir,
        &xdg.applications_dir.join(SITEPIER_DESKTOP_FILENAME),
    )?;
    verify_self_desktop_ownership(&desktop_file)?;

    // 1. Install SitePier's own SVG and multi-resolution PNG icons.
    let icon_svg = xdg.sitepier_icons_dir.join("sitepier.svg");
    let icon_png = xdg.sitepier_icons_dir.join("sitepier.png");
    let svg_bytes = SITEPIER_ICON_SVG.as_bytes();
    atomic_write(&icon_svg, svg_bytes)?;

    let (png_256, _) = convert_svg_to_png(svg_bytes, 256, converter)?;
    atomic_write(&icon_png, &png_256)?;

    let mut hicolor_files = Vec::new();
    let hicolor_svg = xdg
        .icons_hicolor_dir
        .join("scalable")
        .join("apps")
        .join("sitepier.svg");
    atomic_write(&hicolor_svg, svg_bytes)?;
    hicolor_files.push(hicolor_svg);

    for size in [64u32, 128, 256] {
        let png_bytes = if size == 256 {
            png_256.clone()
        } else {
            convert_svg_to_png(svg_bytes, size, converter)?.0
        };
        let path = xdg
            .icons_hicolor_dir
            .join(format!("{size}x{size}"))
            .join("apps")
            .join("sitepier.png");
        atomic_write(&path, &png_bytes)?;
        hicolor_files.push(path);
    }

    // 2. Render and atomically write `~/.local/share/applications/sitepier.desktop`.
    let exec_command = build_self_launch_command(terminal, sitepier_binary);
    let content = render_self_desktop_entry(&exec_command, &icon_png)?;
    atomic_write(&desktop_file, content.as_bytes())?;

    // 3. Opportunistically refresh freedesktop desktop/icon caches.
    refresh_caches(xdg);

    let mut warnings = Vec::new();
    if !terminal.kind.supports_dedicated_class() {
        warnings.push(format!(
            "Terminal '{}' does not support a dedicated window class flag; running-app icon matching may fall back to the terminal icon. Use kitty, foot, alacritty, ghostty, or wezterm for dedicated class matching.",
            terminal.kind.id()
        ));
    }

    Ok(SelfDesktopInstallReport {
        desktop_file,
        icon_png,
        icon_svg,
        hicolor_files,
        terminal: terminal.clone(),
        exec_command,
        wm_class: SITEPIER_WM_CLASS.to_string(),
        warnings,
    })
}

/// Safely remove SitePier's own desktop entry and self icons without touching any managed web apps.
pub fn remove_self_desktop(xdg: &XdgPaths) -> Result<bool> {
    let desktop_file = xdg.applications_dir.join(SITEPIER_DESKTOP_FILENAME);
    let mut removed_any = false;

    if desktop_file.exists() {
        ensure_within_dir(&xdg.applications_dir, &desktop_file)?;
        verify_self_desktop_ownership(&desktop_file)?;
        fs::remove_file(&desktop_file).map_err(|source| SitePierError::Io {
            path: desktop_file,
            source,
        })?;
        removed_any = true;
    }

    let candidates = [
        xdg.sitepier_icons_dir.join("sitepier.svg"),
        xdg.sitepier_icons_dir.join("sitepier.png"),
        xdg.icons_hicolor_dir
            .join("scalable")
            .join("apps")
            .join("sitepier.svg"),
        xdg.icons_hicolor_dir
            .join("64x64")
            .join("apps")
            .join("sitepier.png"),
        xdg.icons_hicolor_dir
            .join("128x128")
            .join("apps")
            .join("sitepier.png"),
        xdg.icons_hicolor_dir
            .join("256x256")
            .join("apps")
            .join("sitepier.png"),
    ];

    for path in candidates {
        if path.is_file() && fs::remove_file(&path).is_ok() {
            removed_any = true;
        }
    }

    if removed_any {
        refresh_caches(xdg);
    }

    Ok(removed_any)
}

/// Inspect SitePier's own desktop entry installation status.
pub fn inspect_self_desktop(xdg: &XdgPaths) -> SelfDesktopStatus {
    let desktop_file = xdg.applications_dir.join(SITEPIER_DESKTOP_FILENAME);
    let icon_png_present = xdg.sitepier_icons_dir.join("sitepier.png").is_file();
    let detected_terminal = detect_terminal(None);

    let (installed, wm_class, exec_line) = if let Ok(raw) = fs::read_to_string(&desktop_file) {
        let managed = raw.lines().any(|l| l.trim() == SITEPIER_SELF_MANAGED_KEY);
        let wm = raw
            .lines()
            .find_map(|l| l.strip_prefix("StartupWMClass="))
            .map(|s| s.trim().to_string());
        let exec = raw
            .lines()
            .find_map(|l| l.strip_prefix("Exec="))
            .map(|s| s.trim().to_string());
        (managed, wm, exec)
    } else {
        (false, None, None)
    };

    SelfDesktopStatus {
        desktop_file,
        installed,
        icon_png_present,
        wm_class,
        exec_line,
        detected_terminal,
    }
}

/// Verify an existing `sitepier.desktop` is owned by SitePier before overwriting or removing it.
pub fn verify_self_desktop_ownership(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if name != SITEPIER_DESKTOP_FILENAME {
        return Err(SitePierError::UnownedFile(path.to_path_buf()));
    }
    let content = fs::read_to_string(path).map_err(|source| SitePierError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    if !content
        .lines()
        .any(|line| line.trim() == SITEPIER_SELF_MANAGED_KEY)
    {
        return Err(SitePierError::UnownedFile(path.to_path_buf()));
    }
    Ok(())
}

fn refresh_caches(xdg: &XdgPaths) {
    if let Some(bin) = crate::browser::detect::find_in_path("update-desktop-database") {
        let _ = Command::new(bin)
            .arg("-q")
            .arg(&xdg.applications_dir)
            .output();
    }
    if let Some(bin) = crate::browser::detect::find_in_path("gtk-update-icon-cache") {
        if xdg.icons_hicolor_dir.join("index.theme").exists() {
            let _ = Command::new(bin)
                .args(["-f", "-t", "-q"])
                .arg(&xdg.icons_hicolor_dir)
                .output();
        }
    }
}
