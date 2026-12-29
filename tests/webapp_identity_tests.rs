use std::fs;
use std::path::PathBuf;
use std::process::Command;

use tempfile::tempdir;

use sitepier::app::SitePierApp;
use sitepier::browser::detect::find_in_path;
use sitepier::browser::launch::{
    build_launch_command, logical_desktop_id, resolve_runtime_wm_class,
};
use sitepier::browser::{AppModeCapability, BrowserInstallation, BrowserKind, DetectedBrowser};
use sitepier::catalog::{CatalogEntry, CatalogOrigin, IconSource};
use sitepier::installer::desktop::{
    verify_sitepier_desktop_ownership, SITEPIER_MANAGED_KEY, SITEPIER_WINDOW_CLASS_ALIAS_KEY,
};
use sitepier::installer::manager::InstallManager;
use sitepier::installer::InstallOptions;
use sitepier::utils::xdg::XdgPaths;

fn mock_chrome() -> DetectedBrowser {
    DetectedBrowser {
        kind: BrowserKind::GoogleChrome,
        installation: BrowserInstallation::NativeBinary(PathBuf::from(
            "/usr/bin/google-chrome-stable",
        )),
        capability: AppModeCapability::ChromiumAppMode,
        notes: None,
    }
}

fn mock_firefox() -> DetectedBrowser {
    DetectedBrowser {
        kind: BrowserKind::Firefox,
        installation: BrowserInstallation::NativeBinary(PathBuf::from("/usr/bin/firefox")),
        capability: AppModeCapability::NewWindowFallback,
        notes: None,
    }
}

#[test]
fn unique_identity_and_runtime_wm_class_across_browsers_and_urls() {
    // Predefined apps on Google Chrome / Chromium
    assert_eq!(
        resolve_runtime_wm_class(
            BrowserKind::GoogleChrome,
            "youtube",
            "https://www.youtube.com"
        )
        .unwrap(),
        "chrome-www.youtube.com__-Default"
    );
    assert_eq!(
        resolve_runtime_wm_class(
            BrowserKind::GoogleChrome,
            "youtube-music",
            "https://music.youtube.com"
        )
        .unwrap(),
        "chrome-music.youtube.com__-Default"
    );
    assert_eq!(
        resolve_runtime_wm_class(
            BrowserKind::Chromium,
            "whatsapp",
            "https://web.whatsapp.com"
        )
        .unwrap(),
        "chrome-web.whatsapp.com__-Default"
    );
    assert_eq!(
        resolve_runtime_wm_class(
            BrowserKind::GoogleChrome,
            "outlook",
            "https://outlook.live.com"
        )
        .unwrap(),
        "chrome-outlook.live.com__-Default"
    );
    assert_eq!(
        resolve_runtime_wm_class(
            BrowserKind::GoogleChrome,
            "monkeytype",
            "https://monkeytype.com"
        )
        .unwrap(),
        "chrome-monkeytype.com__-Default"
    );

    // Custom URL with path, port, and query string matches Chromium GURL::host() + GURL::path()
    assert_eq!(
        resolve_runtime_wm_class(
            BrowserKind::GoogleChrome,
            "custom-docs",
            "https://example.com:443/foo/bar?tab=1#top"
        )
        .unwrap(),
        "chrome-example.com__foo_bar-Default"
    );

    // Other Chromium-based browser prefixes
    assert_eq!(
        resolve_runtime_wm_class(BrowserKind::Brave, "youtube", "https://www.youtube.com").unwrap(),
        "brave-www.youtube.com__-Default"
    );
    assert_eq!(
        resolve_runtime_wm_class(
            BrowserKind::MicrosoftEdge,
            "outlook",
            "https://outlook.live.com"
        )
        .unwrap(),
        "msedge-outlook.live.com__-Default"
    );
    assert_eq!(
        resolve_runtime_wm_class(BrowserKind::Vivaldi, "monkeytype", "https://monkeytype.com")
            .unwrap(),
        "vivaldi-monkeytype.com__-Default"
    );

    // Firefox / LibreWolf honor --class / --name directly with logical SitePier ID
    assert_eq!(
        resolve_runtime_wm_class(BrowserKind::Firefox, "youtube", "https://www.youtube.com")
            .unwrap(),
        logical_desktop_id("youtube")
    );
    assert_eq!(
        resolve_runtime_wm_class(BrowserKind::LibreWolf, "custom-app", "https://docs.rs").unwrap(),
        "sitepier-custom-app"
    );
}

#[test]
fn browser_launch_arguments_match_browser_capabilities() {
    let chrome = mock_chrome();
    let chrome_cmd = build_launch_command(
        &chrome,
        "https://www.youtube.com/",
        "chrome-www.youtube.com__-Default",
        None,
    )
    .unwrap();
    assert_eq!(chrome_cmd.program, "/usr/bin/google-chrome-stable");
    assert_eq!(
        chrome_cmd.args,
        vec![
            "--app=https://www.youtube.com/",
            "--class=chrome-www.youtube.com__-Default",
        ]
    );

    let ff = mock_firefox();
    let ff_cmd =
        build_launch_command(&ff, "https://www.youtube.com/", "sitepier-youtube", None).unwrap();
    assert_eq!(ff_cmd.program, "/usr/bin/firefox");
    assert_eq!(
        ff_cmd.args,
        vec![
            "--class",
            "sitepier-youtube",
            "--name",
            "sitepier-youtube",
            "--new-window",
            "https://www.youtube.com/",
        ]
    );
}

#[test]
fn predefined_and_custom_apps_generate_valid_desktop_entries_icons_and_clean_removal() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );

    // Create a custom local SVG icon to verify custom user icons are preserved and bound.
    let custom_svg_path = tmp.path().join("my-custom.svg");
    fs::write(
        &custom_svg_path,
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 64 64" width="64" height="64"><rect width="64" height="64" rx="12" fill="#2A9D8F"/></svg>"##,
    )
    .unwrap();

    let mut app = SitePierApp::with_xdg(xdg.clone(), vec![mock_chrome(), mock_firefox()]).unwrap();

    // 1. Install a predefined app (YouTube) on Chrome.
    let yt = app
        .install_by_id(
            "youtube",
            &InstallOptions {
                browser_override: Some("google-chrome".to_string()),
                offline: true,
                ..InstallOptions::default()
            },
        )
        .unwrap();

    assert_eq!(yt.app.wm_class, "chrome-www.youtube.com__-Default");
    let yt_alias = yt
        .app
        .window_class_desktop_file
        .as_ref()
        .expect("Chrome app must create hidden window-class binding entry");
    assert_eq!(
        yt_alias.file_name().and_then(|s| s.to_str()),
        Some("chrome-www.youtube.com__-Default.desktop")
    );
    assert!(yt.app.desktop_file.exists());
    assert!(yt_alias.exists());

    // Primary is visible (no NoDisplay=true), alias has NoDisplay=true + ownership markers.
    let primary_raw = fs::read_to_string(&yt.app.desktop_file).unwrap();
    let alias_raw = fs::read_to_string(yt_alias).unwrap();
    assert!(!primary_raw.contains("NoDisplay=true"));
    assert!(primary_raw.contains("StartupWMClass=chrome-www.youtube.com__-Default"));
    assert!(primary_raw.contains(SITEPIER_MANAGED_KEY));
    assert!(alias_raw.contains("NoDisplay=true"));
    assert!(alias_raw.contains("StartupWMClass=chrome-www.youtube.com__-Default"));
    assert!(alias_raw.contains(SITEPIER_MANAGED_KEY));
    assert!(alias_raw.contains(SITEPIER_WINDOW_CLASS_ALIAS_KEY));

    // Hicolor icons exist under both `sitepier-youtube` and `chrome-www.youtube.com__-Default`.
    assert!(xdg.hicolor_icon_path("youtube", 256).exists());
    assert!(xdg
        .hicolor_named_icon_path("chrome-www.youtube.com__-Default", 256)
        .exists());

    // 2. Add and install a custom web app with a custom local SVG icon.
    let custom_entry = CatalogEntry {
        id: "my-portal".to_string(),
        name: "My Portal".to_string(),
        url: "https://portal.example.org/dashboard".to_string(),
        description: "Custom portal".to_string(),
        aliases: vec![],
        keywords: vec!["portal".to_string()],
        icon: IconSource {
            local_path: Some(custom_svg_path.display().to_string()),
            source_label: "User local SVG".to_string(),
            ..IconSource::default()
        },
        categories: vec!["Utility".to_string()],
        preferred_browser: Some("google-chrome".to_string()),
        origin: CatalogOrigin::Custom,
    };
    app.add_custom_app(custom_entry, vec!["portal".to_string()])
        .unwrap();
    let custom_rep = app
        .install_by_id(
            "my-portal",
            &InstallOptions {
                offline: true,
                ..InstallOptions::default()
            },
        )
        .unwrap();

    assert_eq!(
        custom_rep.app.wm_class,
        "chrome-portal.example.org__dashboard-Default"
    );
    let custom_alias = custom_rep
        .app
        .window_class_desktop_file
        .as_ref()
        .expect("Custom Chrome app must create window-class binding entry");
    assert!(custom_alias.exists());
    assert!(xdg
        .hicolor_named_icon_path("chrome-portal.example.org__dashboard-Default", 256)
        .exists());

    // Validate all generated desktop entries with `desktop-file-validate`.
    if let Some(validator) = find_in_path("desktop-file-validate") {
        for path in [
            &yt.app.desktop_file,
            yt_alias,
            &custom_rep.app.desktop_file,
            custom_alias,
        ] {
            let out = Command::new(&validator).arg(path).output().unwrap();
            assert!(
                out.status.success(),
                "desktop-file-validate failed for {:?}:\n{}",
                path,
                String::from_utf8_lossy(&out.stdout)
            );
        }
    }

    // 3. Repeated reinstall on Firefox cleans up Chrome alias file and uses `sitepier-youtube`.
    let yt_ff = app
        .install_by_id(
            "youtube",
            &InstallOptions {
                browser_override: Some("firefox".to_string()),
                allow_reinstall: true,
                offline: true,
                ..InstallOptions::default()
            },
        )
        .unwrap();
    assert_eq!(yt_ff.app.wm_class, "sitepier-youtube");
    assert!(yt_ff.app.window_class_desktop_file.is_none());
    assert!(
        !yt_alias.exists(),
        "stale Chrome alias desktop entry must be cleaned up when switching to Firefox"
    );

    // 4. Safe removal removes BOTH primary & alias desktop files and mirrored hicolor icons.
    let unrelated = xdg.applications_dir.join("google-chrome.desktop");
    fs::write(&unrelated, "[Desktop Entry]\nName=Google Chrome\n").unwrap();

    app.remove_by_id("my-portal").unwrap();
    assert!(!custom_rep.app.desktop_file.exists());
    assert!(!custom_alias.exists());
    assert!(!xdg
        .hicolor_named_icon_path("chrome-portal.example.org__dashboard-Default", 256)
        .exists());
    assert!(
        unrelated.exists(),
        "unrelated google-chrome.desktop must never be touched"
    );
}

#[test]
fn existing_installation_migration_updates_wm_class_preserves_custom_icon_and_is_idempotent() {
    let tmp = tempdir().unwrap();
    let xdg = XdgPaths::from_roots(
        tmp.path().join("cfg"),
        tmp.path().join("data"),
        tmp.path().join("cache"),
    );
    xdg.ensure_dirs().unwrap();

    // Seed an older SitePier installation (pre-fix) with `wm_class = "sitepier-whatsapp"`,
    // NO window_class_desktop_file, and a distinctive custom PNG icon.
    let app_dir = xdg.app_dir("whatsapp");
    fs::create_dir_all(&app_dir).unwrap();
    let custom_png_bytes = b"\x89PNG\r\n\x1a\nCUSTOM_USER_ICON_MARKER_BYTES";
    let icon_png = app_dir.join("icon.png");
    fs::write(&icon_png, custom_png_bytes).unwrap();

    let old_desktop = xdg.desktop_file("whatsapp");
    fs::write(
        &old_desktop,
        format!(
            "[Desktop Entry]\nVersion=1.0\nType=Application\nName=WhatsApp\nExec=/usr/bin/google-chrome-stable --app=https://web.whatsapp.com/ --class=sitepier-whatsapp\nIcon={}\nTerminal=false\nCategories=Network;InstantMessaging;Chat;\nStartupNotify=true\nStartupWMClass=sitepier-whatsapp\nX-SitePier-Managed=true\nX-SitePier-AppId=whatsapp\nX-SitePier-URL=https://web.whatsapp.com/\nX-SitePier-Browser=google-chrome\n",
            icon_png.display()
        ),
    )
    .unwrap();

    let unrelated = xdg.applications_dir.join("org.kde.konsole.desktop");
    fs::write(&unrelated, "[Desktop Entry]\nName=Konsole\n").unwrap();

    fs::write(
        xdg.registry_file(),
        format!(
            r#"
[apps.whatsapp]
id = "whatsapp"
name = "WhatsApp"
url = "https://web.whatsapp.com/"
description = "WhatsApp Web"
browser_id = "google-chrome"
browser_name = "Google Chrome"
browser_executable = "/usr/bin/google-chrome-stable"
capability = "chromium-app-mode"
wm_class = "sitepier-whatsapp"
desktop_file = "{}"
app_dir = "{}"
icon_png_path = "{}"
icon_origin = "user-local"
icon_source_label = "Custom local icon"
categories = ["Network", "InstantMessaging", "Chat"]
use_isolated_profile = false
owned_files = ["{}"]
installed_at = "2026-01-01T00:00:00Z"
updated_at = "2026-01-01T00:00:00Z"
"#,
            old_desktop.display(),
            app_dir.display(),
            icon_png.display(),
            old_desktop.display(),
        ),
    )
    .unwrap();

    // Opening SitePierApp automatically upgrades the existing installation cleanly.
    let mut app = SitePierApp::with_xdg(xdg.clone(), vec![mock_chrome()]).unwrap();
    let wa = app.registry.get("whatsapp").unwrap();
    assert_eq!(wa.wm_class, "chrome-web.whatsapp.com__-Default");
    let alias_file = wa
        .window_class_desktop_file
        .as_ref()
        .expect("migration must generate hidden window-class binding desktop file");
    assert!(alias_file.is_file());
    verify_sitepier_desktop_ownership(&wa.desktop_file).unwrap();
    verify_sitepier_desktop_ownership(alias_file).unwrap();

    let updated_primary = fs::read_to_string(&wa.desktop_file).unwrap();
    assert!(updated_primary.contains("StartupWMClass=chrome-web.whatsapp.com__-Default"));
    assert!(updated_primary.contains("--class=chrome-web.whatsapp.com__-Default"));

    // Custom icon bytes must be preserved untouched and mirrored to hicolor.
    assert_eq!(fs::read(&icon_png).unwrap(), custom_png_bytes);
    assert!(xdg
        .hicolor_named_icon_path("chrome-web.whatsapp.com__-Default", 256)
        .is_file());
    assert!(unrelated.is_file());

    // Running sync a second time must be a complete no-op (idempotent).
    let second = InstallManager::new(&xdg, &app.config)
        .sync_existing_installations(&app.browsers, &mut app.registry);
    assert_eq!(second.updated_apps, 0);
}
