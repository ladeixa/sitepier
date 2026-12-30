use std::fs;
use std::path::Path;

use serde::Deserialize;

use crate::catalog::{CatalogEntry, CatalogOrigin, IconSource};
use crate::errors::Result;
use crate::utils::validation::{validate_app_id, validate_app_name, validate_url};

/// Returns the initial built-in catalog of supported web applications with verified
/// official brand SVG/asset sources.
pub fn predefined_apps() -> Vec<CatalogEntry> {
    vec![
        CatalogEntry {
            id: "youtube".to_string(),
            name: "YouTube".to_string(),
            url: "https://www.youtube.com".to_string(),
            description: "Watch, upload, and stream videos on YouTube.".to_string(),
            aliases: vec![
                "yt".to_string(),
                "youtube".to_string(),
                "youtub".to_string(),
                "yuotube".to_string(),
                "youtbe".to_string(),
                "ytb".to_string(),
                "ytbube".to_string(),
                "you tube".to_string(),
                "you-tube".to_string(),
                "youtube web".to_string(),
            ],
            keywords: vec![
                "video".to_string(),
                "streaming".to_string(),
                "media".to_string(),
                "google".to_string(),
            ],
            icon: IconSource {
                primary_url: Some(
                    "https://upload.wikimedia.org/wikipedia/commons/e/ef/YouTube_full-color_icon_%282024%29.svg"
                        .to_string(),
                ),
                fallback_urls: vec![
                    "https://upload.wikimedia.org/wikipedia/commons/0/09/YouTube_full-color_icon_%282017%29.svg"
                        .to_string(),
                ],
                local_path: None,
                inline_source: None,
                source_label: "Official YouTube Brand Icon SVG (Wikimedia Commons)".to_string(),
                fallback_accent: "#FF0000".to_string(),
            },
            categories: vec!["AudioVideo".to_string(), "Video".to_string()],
            preferred_browser: None,
            origin: CatalogOrigin::Predefined,
        },
        CatalogEntry {
            id: "youtube-music".to_string(),
            name: "YouTube Music".to_string(),
            url: "https://music.youtube.com".to_string(),
            description: "Stream music, albums, and playlists on YouTube Music.".to_string(),
            aliases: vec![
                "ytm".to_string(),
                "ytmusic".to_string(),
                "yt music".to_string(),
                "youtube music".to_string(),
                "youtubemusic".to_string(),
                "yuotube music".to_string(),
                "yutbe music".to_string(),
                "youtube musc".to_string(),
                "yt-music".to_string(),
                "ytmusic web".to_string(),
            ],
            keywords: vec![
                "music".to_string(),
                "audio".to_string(),
                "songs".to_string(),
                "playlists".to_string(),
                "streaming".to_string(),
            ],
            icon: IconSource {
                primary_url: Some(
                    "https://upload.wikimedia.org/wikipedia/commons/6/6a/Youtube_Music_icon.svg"
                        .to_string(),
                ),
                fallback_urls: vec![],
                local_path: None,
                inline_source: None,
                source_label: "Official YouTube Music Icon SVG (Wikimedia Commons)".to_string(),
                fallback_accent: "#FF0033".to_string(),
            },
            categories: vec![
                "AudioVideo".to_string(),
                "Audio".to_string(),
                "Music".to_string(),
            ],
            preferred_browser: None,
            origin: CatalogOrigin::Predefined,
        },
        CatalogEntry {
            id: "whatsapp".to_string(),
            name: "WhatsApp".to_string(),
            url: "https://web.whatsapp.com".to_string(),
            description: "Fast, private messaging and calling with WhatsApp Web.".to_string(),
            aliases: vec![
                "wa".to_string(),
                "whatsapp".to_string(),
                "whats app".to_string(),
                "whatsap".to_string(),
                "whatapp".to_string(),
                "watsapp".to_string(),
                "whatsapp web".to_string(),
                "wa web".to_string(),
            ],
            keywords: vec![
                "chat".to_string(),
                "messaging".to_string(),
                "messenger".to_string(),
                "instant".to_string(),
                "meta".to_string(),
            ],
            icon: IconSource {
                primary_url: Some(
                    "https://upload.wikimedia.org/wikipedia/commons/6/6b/WhatsApp.svg".to_string(),
                ),
                fallback_urls: vec![],
                local_path: None,
                inline_source: None,
                source_label: "Official WhatsApp Brand Icon SVG (Wikimedia Commons)".to_string(),
                fallback_accent: "#25D366".to_string(),
            },
            categories: vec![
                "Network".to_string(),
                "InstantMessaging".to_string(),
                "Chat".to_string(),
            ],
            preferred_browser: None,
            origin: CatalogOrigin::Predefined,
        },
        CatalogEntry {
            id: "outlook".to_string(),
            name: "Outlook".to_string(),
            url: "https://outlook.live.com".to_string(),
            description: "Microsoft Outlook email, calendar, and contacts on the web.".to_string(),
            aliases: vec![
                "outlook".to_string(),
                "outlok".to_string(),
                "outllok".to_string(),
                "ms outlook".to_string(),
                "microsoft outlook".to_string(),
                "outlook web".to_string(),
                "mail outlook".to_string(),
            ],
            keywords: vec![
                "email".to_string(),
                "mail".to_string(),
                "calendar".to_string(),
                "microsoft".to_string(),
                "office".to_string(),
            ],
            icon: IconSource {
                primary_url: Some(
                    "https://res-1.cdn.office.net/files/fabric-cdn-prod_20251008.001/assets/brand-icons/product/svg/outlook_48x1.svg"
                        .to_string(),
                ),
                fallback_urls: vec![
                    "https://upload.wikimedia.org/wikipedia/commons/d/df/Microsoft_Office_Outlook_%282018%E2%80%93present%29.svg"
                        .to_string(),
                ],
                local_path: None,
                inline_source: None,
                source_label: "Official Microsoft Fluent UI Outlook Brand SVG (Office CDN)"
                    .to_string(),
                fallback_accent: "#0078D4".to_string(),
            },
            categories: vec!["Network".to_string(), "Email".to_string()],
            preferred_browser: None,
            origin: CatalogOrigin::Predefined,
        },
        CatalogEntry {
            id: "monkeytype".to_string(),
            name: "Monkeytype".to_string(),
            url: "https://monkeytype.com".to_string(),
            description: "Minimalist, customizable typing test and speed trainer.".to_string(),
            aliases: vec![
                "monkeytype".to_string(),
                "monkey type".to_string(),
                "monkey".to_string(),
                "monkeytyp".to_string(),
                "monkeytyep".to_string(),
                "monkey type web".to_string(),
            ],
            keywords: vec![
                "typing".to_string(),
                "keyboard".to_string(),
                "wpm".to_string(),
                "practice".to_string(),
                "speed".to_string(),
            ],
            icon: IconSource {
                primary_url: Some(
                    "https://raw.githubusercontent.com/monkeytype-hub/monkeytype-icon/master/monkeytype-icon/svg/serika_dark.svg"
                        .to_string(),
                ),
                fallback_urls: vec![
                    "https://raw.githubusercontent.com/monkeytypegame/monkeytype/master/frontend/static/images/favicon/android-chrome-512x512.png"
                        .to_string(),
                ],
                local_path: None,
                inline_source: None,
                source_label: "Monkeytype Official Brand Icon SVG (monkeytype-hub / monkeytypegame)"
                    .to_string(),
                fallback_accent: "#E2B714".to_string(),
            },
            categories: vec!["Utility".to_string()],
            preferred_browser: None,
            origin: CatalogOrigin::Predefined,
        },
    ]
}

#[derive(Debug, Deserialize)]
struct ExternalCatalogFile {
    #[serde(default)]
    apps: Vec<CatalogEntry>,
}

/// Load extensible third-party or user drop-in TOML catalog files from `$XDG_CONFIG_HOME/sitepier/catalog.d/*.toml`.
///
/// This allows adding more predefined web apps without modifying or recompiling SitePier.
pub fn load_external_catalogs(dir: &Path) -> Result<Vec<CatalogEntry>> {
    if !dir.exists() {
        return Ok(Vec::new());
    }

    let mut result = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(e) => e,
        Err(_) => return Ok(Vec::new()),
    };

    let mut files: Vec<_> = entries
        .filter_map(|e| e.ok().map(|de| de.path()))
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("toml"))
        .collect();
    files.sort();

    for file in files {
        let Ok(raw) = fs::read_to_string(&file) else {
            tracing::warn!("Could not read external catalog file {:?}", file);
            continue;
        };
        match toml::from_str::<ExternalCatalogFile>(&raw) {
            Ok(parsed) => {
                for mut app in parsed.apps {
                    if validate_app_id(&app.id).is_ok()
                        && validate_app_name(&app.name).is_ok()
                        && validate_url(&app.url).is_ok()
                    {
                        app.origin = CatalogOrigin::ExternalCatalog;
                        result.push(app);
                    } else {
                        tracing::warn!("Skipping invalid catalog entry '{}' in {:?}", app.id, file);
                    }
                }
            }
            Err(err) => {
                tracing::warn!("Skipping malformed external catalog {:?}: {}", file, err);
            }
        }
    }

    Ok(result)
}
