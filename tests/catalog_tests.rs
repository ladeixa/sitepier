use std::fs;

use tempfile::tempdir;

use sitepier::catalog::{CatalogEntry, CatalogManager, CatalogOrigin, IconSource};
use sitepier::config::Config;
use sitepier::utils::validation::{
    slugify_app_id, validate_app_id, validate_svg_bytes, validate_url,
};

#[test]
fn predefined_catalog_contains_all_required_apps() {
    let tmp = tempdir().unwrap();
    let catalog = CatalogManager::load(
        &tmp.path().join("custom_apps.toml"),
        &tmp.path().join("catalog.d"),
    )
    .unwrap();

    for expected_id in [
        "youtube",
        "youtube-music",
        "whatsapp",
        "outlook",
        "monkeytype",
    ] {
        let entry = catalog.get(expected_id).expect("missing predefined app");
        assert!(validate_url(&entry.url).is_ok());
        assert!(entry.icon.primary_url.is_some());
        assert!(!entry.aliases.is_empty());
    }
}

#[test]
fn external_drop_in_catalog_extends_without_core_changes() {
    let tmp = tempdir().unwrap();
    let extra_dir = tmp.path().join("catalog.d");
    fs::create_dir_all(&extra_dir).unwrap();

    let dropin = r##"
[[apps]]
id = "github"
name = "GitHub"
url = "https://github.com"
description = "Code hosting and collaboration."
aliases = ["gh", "github"]
keywords = ["git", "code"]
categories = ["Development", "Network"]

[apps.icon]
source_label = "GitHub Official"
fallback_accent = "#24292F"
"##;
    fs::write(extra_dir.join("dev.toml"), dropin).unwrap();

    let catalog = CatalogManager::load(&tmp.path().join("custom_apps.toml"), &extra_dir).unwrap();
    let gh = catalog.get("github").expect("external catalog app missing");
    assert_eq!(gh.name, "GitHub");
    assert_eq!(gh.origin, CatalogOrigin::ExternalCatalog);
}

#[test]
fn custom_catalog_persistence_and_validation() {
    let tmp = tempdir().unwrap();
    let custom_file = tmp.path().join("custom_apps.toml");
    let extra_dir = tmp.path().join("catalog.d");

    let mut catalog = CatalogManager::load(&custom_file, &extra_dir).unwrap();
    let entry = CatalogEntry {
        id: String::new(),
        name: "My Docs Site".to_string(),
        url: "https://docs.rs".to_string(),
        description: "Rust crate documentation".to_string(),
        aliases: vec!["docs".to_string()],
        keywords: vec!["rust".to_string()],
        icon: IconSource::default(),
        categories: vec!["Development".to_string()],
        preferred_browser: None,
        origin: CatalogOrigin::Custom,
    };

    let saved = catalog.upsert_custom(entry, &custom_file).unwrap();
    assert_eq!(saved.id, "my-docs-site");

    let reloaded = CatalogManager::load(&custom_file, &extra_dir).unwrap();
    let found = reloaded
        .get("my-docs-site")
        .expect("custom app not persisted");
    assert_eq!(found.name, "My Docs Site");
    assert_eq!(found.url, "https://docs.rs/");
}

#[test]
fn url_id_and_svg_security_validation() {
    assert!(validate_url("https://www.youtube.com").is_ok());
    assert!(validate_url("http://localhost:8080/app").is_ok());
    assert!(validate_url("javascript:alert(1)").is_err());
    assert!(validate_url("file:///etc/passwd").is_err());
    assert!(validate_url("ftp://example.com").is_err());
    assert!(validate_url("").is_err());
    assert!(validate_url("https://example.com/\nnewline").is_err());

    assert_eq!(slugify_app_id("My Cool App! 2026"), "my-cool-app-2026");
    assert!(validate_app_id("youtube-music").is_ok());
    assert!(validate_app_id("../evil").is_err());
    assert!(validate_app_id("bad/slash").is_err());
    assert!(validate_app_id("-leading-dash").is_err());

    let safe_svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="64" height="64"><circle cx="32" cy="32" r="28" fill="#ff0000"/></svg>"##;
    assert!(validate_svg_bytes(safe_svg).is_ok());

    let xss_svg = br#"<svg xmlns="http://www.w3.org/2000/svg"><script>alert(1)</script></svg>"#;
    assert!(validate_svg_bytes(xss_svg).is_err());

    let handler_svg = br#"<svg xmlns="http://www.w3.org/2000/svg" onload="evil()"></svg>"#;
    assert!(validate_svg_bytes(handler_svg).is_err());

    let not_svg = b"<html><body>Not an SVG</body></html>";
    assert!(validate_svg_bytes(not_svg).is_err());

    let xxe_svg = br#"<!DOCTYPE svg [<!ENTITY xxe SYSTEM "file:///etc/passwd">]><svg>&xxe;</svg>"#;
    assert!(validate_svg_bytes(xxe_svg).is_err());

    let illustrator_svg = br#"<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd" [<!ENTITY ns_svg "http://www.w3.org/2000/svg">]><svg xmlns="http://www.w3.org/2000/svg"></svg>"#;
    assert!(validate_svg_bytes(illustrator_svg).is_ok());
}

#[test]
fn config_preserves_unknown_user_keys_and_comments() {
    let tmp = tempdir().unwrap();
    let cfg_path = tmp.path().join("config.toml");

    let initial = r##"
# User custom comment
custom_top_level = "keep-me"

[theme]
preset = "catppuccin-mocha"
user_custom_color = "#123456"

[user_plugin]
enabled = true
"##;
    fs::write(&cfg_path, initial).unwrap();

    let mut cfg = Config::load(&cfg_path).unwrap();
    assert_eq!(cfg.theme.preset, "catppuccin-mocha");
    cfg.browser.default = Some("chromium".to_string());
    cfg.save(&cfg_path).unwrap();

    let saved_raw = fs::read_to_string(&cfg_path).unwrap();
    assert!(saved_raw.contains("custom_top_level = \"keep-me\""));
    assert!(saved_raw.contains("user_custom_color = \"#123456\""));
    assert!(saved_raw.contains("[user_plugin]"));
    assert!(saved_raw.contains("# User custom comment"));
    assert!(saved_raw.contains("default = \"chromium\""));
}
