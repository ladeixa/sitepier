use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;

use tempfile::tempdir;

use sitepier::app::SitePierApp;
use sitepier::browser::detect::detect_browsers_in_dirs;
use sitepier::browser::{AppModeCapability, BrowserInstallation, BrowserKind, DetectedBrowser};
use sitepier::errors::SitePierError;
use sitepier::installer::icons::{convert_svg_to_png, generate_fallback_svg};
use sitepier::installer::{IconOrigin, InstallOptions};
use sitepier::utils::validation::is_valid_png_bytes;
use sitepier::utils::xdg::XdgPaths;

fn mock_chromium() -> DetectedBrowser {
    DetectedBrowser {
        kind: BrowserKind::Chromium,
        installation: BrowserInstallation::NativeBinary(PathBuf::from("/usr/bin/chromium")),
        capability: AppModeCapability::ChromiumAppMode,
        notes: None,
    }
}

#[test]
fn xdg_directory_resolution_from_roots() {
    let tmp = tempdir().unwrap();
    let cfg = tmp.path().join("cfg");
    let data = tmp.path().join("data");
    let cache = tmp.path().join("cache");
    let xdg = XdgPaths::from_roots(cfg.clone(), data.clone(), cache.clone());
    xdg.ensure_dirs().unwrap();

    assert_eq!(xdg.config_dir, cfg.join("sitepier"));
    assert_eq!(xdg.data_dir, data.join("sitepier"));
    assert_eq!(xdg.cache_dir, cache.join("sitepier"));
    assert_eq!(xdg.applications_dir, data.join("applications"));
    assert!(xdg.config_dir.exists());
    assert!(xdg.applications_dir.exists());
    assert!(xdg.apps_dir.exists());
}

#[test]
fn browser_detection_and_capability_probing_in_temp_path() {
    let tmp = tempdir().unwrap();
    let bin_dir = tmp.path().join("bin");
    fs::create_dir_all(&bin_dir).unwrap();

    // Create mock chromium and mock firefox (without --ssb) executables.
    let chromium = bin_dir.join("chromium");
    fs::write(&chromium, "#!/bin/sh\necho chromium\n").unwrap();
    fs::set_permissions(&chromium, fs::Permissions::from_mode(0o755)).unwrap();

    let firefox = bin_dir.join("firefox");
    fs::write(
        &firefox,
        "#!/bin/sh\necho 'Usage: firefox --new-window URL'\n",
    )
    .unwrap();
    fs::set_permissions(&firefox, fs::Permissions::from_mode(0o755)).unwrap();

    let detected = detect_browsers_in_dirs(&[bin_dir], false);
    assert_eq!(detected.len(), 2);

    let cr = detected
        .iter()
        .find(|b| b.kind == BrowserKind::Chromium)
        .unwrap();
    assert_eq!(cr.capability, AppModeCapability::ChromiumAppMode);

    let ff = detected
        .iter()
        .find(|b| b.kind == BrowserKind::Firefox)
        .unwrap();
    assert_eq!(ff.capability, AppModeCapability::NewWindowFallback);
}

#[test]
fn missing_browser_returns_clear_error() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let mut app = SitePierApp::with_xdg(xdg, vec![]).unwrap();
    let err = app
        .install_by_id(
            "youtube",
            &InstallOptions {
                offline: true,
                ..InstallOptions::default()
            },
        )
        .unwrap_err();
    assert!(matches!(err, SitePierError::NoBrowserDetected));
}

#[test]
fn svg_to_png_conversion_and_icon_caching() {
    let svg = generate_fallback_svg("YouTube", "#FF0000");
    let (png_bytes, converter) = convert_svg_to_png(svg.as_bytes(), 128, "auto").unwrap();
    assert!(is_valid_png_bytes(&png_bytes));
    assert!(converter.contains("resvg"));

    // Verify cached official SVG is reused without hitting network.
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    let yt_cache = xdg.icon_cache_dir().join("youtube");
    fs::create_dir_all(&yt_cache).unwrap();
    let sample_official_svg = r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64"><rect width="64" height="64" rx="14" fill="#FF0000"/><polygon points="26,20 46,32 26,44" fill="#FFFFFF"/></svg>"##;
    fs::write(yt_cache.join("source.svg"), sample_official_svg).unwrap();
    fs::write(
        yt_cache.join("meta.toml"),
        r#"
origin = "official-remote"
source_url = "https://upload.wikimedia.org/wikipedia/commons/e/ef/YouTube_full-color_icon_%282024%29.svg"
source_label = "Official YouTube Brand Icon SVG"
format = "svg"
fetched_at = "2026-01-01T00:00:00Z"
"#,
    )
    .unwrap();

    let mut app = SitePierApp::with_xdg(xdg, vec![mock_chromium()]).unwrap();
    let report = app
        .install_by_id(
            "youtube",
            &InstallOptions {
                offline: true,
                ..InstallOptions::default()
            },
        )
        .unwrap();

    assert_eq!(report.app.icon_origin, IconOrigin::OfficialCached);
    assert!(report.app.icon_origin.is_official());
    assert!(report.app.icon_png_path.exists());
    assert!(is_valid_png_bytes(
        &fs::read(&report.app.icon_png_path).unwrap()
    ));
}

#[test]
fn full_install_fallback_metadata_and_safe_removal() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    xdg.ensure_dirs().unwrap();

    // Place an unrelated user desktop file in ~/.local/share/applications that must NEVER be touched.
    let unrelated_desktop = xdg.applications_dir.join("org.kde.dolphin.desktop");
    fs::write(&unrelated_desktop, "[Desktop Entry]\nName=Dolphin\n").unwrap();

    let mut app = SitePierApp::with_xdg(xdg.clone(), vec![mock_chromium()]).unwrap();

    // Install offline -> falls back gracefully to clearly marked unofficial icon.
    let report = app
        .install_by_id(
            "whatsapp",
            &InstallOptions {
                offline: true,
                ..InstallOptions::default()
            },
        )
        .unwrap();
    assert_eq!(report.app.id, "whatsapp");
    assert_eq!(report.app.icon_origin, IconOrigin::GeneratedFallback);
    assert!(!report.app.icon_origin.is_official());
    assert!(!report.warnings.is_empty());
    assert!(report.app.desktop_file.exists());
    assert!(report.app.app_dir.join("app.toml").exists());
    assert!(report.app.icon_png_path.exists());
    assert!(xdg.hicolor_icon_path("whatsapp", 256).exists());
    assert!(xdg.hicolor_icon_path("whatsapp", 64).exists());

    // Install second app (Outlook) and test safe removal of single app, then remove_all.
    app.install_by_id(
        "outlook",
        &InstallOptions {
            offline: true,
            ..InstallOptions::default()
        },
    )
    .unwrap();
    assert_eq!(app.registry.apps.len(), 2);

    // Remove WhatsApp safely.
    app.remove_by_id("whatsapp").unwrap();
    assert!(!report.app.desktop_file.exists());
    assert!(!report.app.app_dir.exists());
    assert!(!xdg.hicolor_icon_path("whatsapp", 256).exists());
    assert!(
        unrelated_desktop.exists(),
        "unrelated desktop file was harmed!"
    );
    assert_eq!(app.registry.apps.len(), 1);

    // Remove all remaining SitePier apps.
    let removed = app.remove_all().unwrap();
    assert_eq!(removed.len(), 1);
    assert!(app.registry.apps.is_empty());
    assert!(
        unrelated_desktop.exists(),
        "remove_all harmed unrelated desktop file!"
    );
}
