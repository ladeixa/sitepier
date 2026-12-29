use std::fs;
use std::path::PathBuf;
use std::process::Command;

use tempfile::tempdir;

use sitepier::app::SitePierApp;
use sitepier::browser::detect::find_in_path;
use sitepier::browser::{AppModeCapability, BrowserInstallation, BrowserKind, DetectedBrowser};
use sitepier::installer::desktop::{verify_sitepier_desktop_ownership, SITEPIER_MANAGED_KEY};
use sitepier::utils::migration::migrate_legacy_if_needed;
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
fn legacy_migration_is_safe_non_destructive_and_idempotent() {
    let tmp = tempdir().unwrap();
    let cfg_home = tmp.path().join("cfg");
    let data_home = tmp.path().join("data");
    let cache_home = tmp.path().join("cache");

    // Seed a simulated legacy pre-release layout.
    let legacy_cfg = cfg_home.join("webforge");
    let legacy_data = data_home.join("webforge");
    let legacy_cache = cache_home.join("webforge");
    let apps_dir = data_home.join("applications");
    fs::create_dir_all(&legacy_cfg).unwrap();
    fs::create_dir_all(legacy_data.join("apps/youtube")).unwrap();
    fs::create_dir_all(legacy_cache.join("icons/youtube")).unwrap();
    fs::create_dir_all(&apps_dir).unwrap();

    fs::write(
        legacy_cfg.join("config.toml"),
        "[theme]\npreset = \"catppuccin-mocha\"\n",
    )
    .unwrap();
    fs::write(
        legacy_cfg.join("aliases.toml"),
        "[custom]\nyoutube = [\"mylegacyyt\"]\n",
    )
    .unwrap();
    fs::write(
        legacy_data.join("apps/youtube/icon.png"),
        b"\x89PNG\r\n\x1a\n12345678901234567890",
    )
    .unwrap();
    fs::write(
        legacy_cache.join("icons/youtube/meta.toml"),
        "origin = \"official-remote\"\nsource_label = \"Official\"\nformat = \"svg\"\nfetched_at = \"2026-01-01T00:00:00Z\"\n",
    )
    .unwrap();

    let old_desktop = apps_dir.join("webforge-youtube.desktop");
    fs::write(
        &old_desktop,
        format!(
            "[Desktop Entry]\nVersion=1.0\nType=Application\nName=YouTube\nExec=/usr/bin/chromium --app=https://www.youtube.com/ --class=webforge-youtube\nIcon={}\nTerminal=false\nCategories=AudioVideo;Video;\nStartupNotify=true\nStartupWMClass=webforge-youtube\nX-WebForge-Managed=true\nX-WebForge-AppId=youtube\nX-WebForge-URL=https://www.youtube.com/\nX-WebForge-Browser=chromium\n",
            legacy_data.join("apps/youtube/icon.png").display()
        ),
    )
    .unwrap();

    // Also place an unrelated desktop file that MUST NEVER be modified or removed.
    let unrelated = apps_dir.join("org.gnome.Files.desktop");
    fs::write(&unrelated, "[Desktop Entry]\nName=Files\n").unwrap();

    fs::write(
        legacy_data.join("installed.toml"),
        format!(
            r#"
[apps.youtube]
id = "youtube"
name = "YouTube"
url = "https://www.youtube.com/"
description = "Watch videos"
browser_id = "chromium"
browser_name = "Chromium"
browser_executable = "/usr/bin/chromium"
capability = "chromium-app-mode"
wm_class = "webforge-youtube"
desktop_file = "{}"
app_dir = "{}"
icon_png_path = "{}"
icon_origin = "official-remote"
icon_source_label = "Official YouTube"
categories = ["AudioVideo", "Video"]
use_isolated_profile = false
owned_files = []
installed_at = "2026-01-01T00:00:00Z"
updated_at = "2026-01-01T00:00:00Z"
"#,
            old_desktop.display(),
            legacy_data.join("apps/youtube").display(),
            legacy_data.join("apps/youtube/icon.png").display(),
        ),
    )
    .unwrap();

    // Initialize SitePierApp -> automatically triggers one-time legacy migration.
    let xdg = XdgPaths::from_roots(cfg_home, data_home, cache_home);
    let app = SitePierApp::with_xdg(xdg.clone(), vec![mock_chromium()]).unwrap();

    assert_eq!(app.config.theme.preset, "catppuccin-mocha");
    assert_eq!(
        app.search("mylegacyyt")
            .first()
            .map(|r| r.entry.id.as_str()),
        Some("youtube")
    );
    let migrated = app
        .registry
        .get("youtube")
        .expect("youtube should be migrated");
    assert_eq!(migrated.wm_class, "chrome-www.youtube.com__-Default");
    assert_eq!(migrated.desktop_file, xdg.desktop_file("youtube"));
    assert!(migrated.desktop_file.exists());
    let alias_file = migrated
        .window_class_desktop_file
        .as_ref()
        .expect("chromium window-class binding desktop entry should be created");
    assert!(alias_file.exists());
    assert!(
        !old_desktop.exists(),
        "superseded legacy desktop entry should be replaced"
    );
    assert!(
        unrelated.exists(),
        "unrelated desktop entry must never be touched"
    );
    assert!(
        legacy_cfg.join("config.toml").exists(),
        "legacy config backup preserved"
    );

    verify_sitepier_desktop_ownership(&migrated.desktop_file).unwrap();
    verify_sitepier_desktop_ownership(alias_file).unwrap();
    let new_desktop_text = fs::read_to_string(&migrated.desktop_file).unwrap();
    assert!(new_desktop_text.contains(SITEPIER_MANAGED_KEY));
    assert!(new_desktop_text.contains("StartupWMClass=chrome-www.youtube.com__-Default"));
    assert!(new_desktop_text.contains("--class=chrome-www.youtube.com__-Default"));

    if let Some(validator) = find_in_path("desktop-file-validate") {
        let out = Command::new(validator)
            .arg(&migrated.desktop_file)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "migrated desktop entry failed validation: {}",
            String::from_utf8_lossy(&out.stdout)
        );
    }

    // Running migration a second time must be a complete no-op (idempotent).
    let second = migrate_legacy_if_needed(&xdg);
    assert!(!second.performed);
    assert_eq!(second.migrated_apps, 0);
}

#[test]
fn legacy_migration_never_overwrites_existing_sitepier_config() {
    let tmp = tempdir().unwrap();
    let cfg_home = tmp.path().join("cfg");
    let data_home = tmp.path().join("data");
    let cache_home = tmp.path().join("cache");

    // Pre-existing SitePier config AND legacy config both exist.
    fs::create_dir_all(cfg_home.join("webforge")).unwrap();
    fs::write(
        cfg_home.join("webforge/config.toml"),
        "[theme]\npreset = \"material-light\"\n",
    )
    .unwrap();

    fs::create_dir_all(cfg_home.join("sitepier")).unwrap();
    fs::write(
        cfg_home.join("sitepier/config.toml"),
        "[theme]\npreset = \"high-contrast\"\n",
    )
    .unwrap();

    let xdg = XdgPaths::from_roots(cfg_home, data_home, cache_home);
    let app = SitePierApp::with_xdg(xdg, vec![mock_chromium()]).unwrap();
    assert_eq!(
        app.config.theme.preset, "high-contrast",
        "existing SitePier config must never be overwritten by legacy migration"
    );
}
