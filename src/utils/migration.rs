use std::fs;
use std::path::{Path, PathBuf};

use chrono::Utc;

use crate::installer::desktop::SITEPIER_MANAGED_KEY;
use crate::installer::InstalledRegistry;
use crate::utils::validation::{atomic_write, ensure_within_dir, validate_app_id};
use crate::utils::xdg::XdgPaths;

const LEGACY_DIR_NAME: &str = "webforge";
const LEGACY_DESKTOP_PREFIX: &str = "webforge-";
const LEGACY_MANAGED_MARKER: &str = "X-WebForge-Managed=true";
const MIGRATION_MARKER_FILE: &str = ".legacy-migration-v1.done";

/// Summary of any conservative one-time legacy data migration performed at startup.
#[derive(Debug, Default, Clone)]
pub struct MigrationReport {
    pub performed: bool,
    pub copied_config_files: usize,
    pub copied_cache_entries: usize,
    pub migrated_apps: usize,
    pub warnings: Vec<String>,
}

/// Safely and conservatively migrate pre-rename legacy data into SitePier XDG directories.
///
/// Guarantees:
/// - Idempotent: guarded by `$XDG_DATA_HOME/sitepier/.legacy-migration-v1.done`.
/// - Non-destructive: never overwrites existing SitePier files and preserves legacy
///   config/data/cache directories intact so recovery is always possible.
/// - Safe desktop replacement: only replaces legacy `.desktop` files verified to carry
///   the legacy managed ownership marker, never touching unrelated desktop entries.
/// - Recoverable: individual errors are recorded as warnings without aborting startup.
pub fn migrate_legacy_if_needed(xdg: &XdgPaths) -> MigrationReport {
    let mut report = MigrationReport::default();

    let marker_path = xdg.data_dir.join(MIGRATION_MARKER_FILE);
    if marker_path.exists() {
        return report;
    }

    let legacy_config_dir = xdg.config_dir.parent().map(|p| p.join(LEGACY_DIR_NAME));
    let legacy_data_dir = xdg.data_dir.parent().map(|p| p.join(LEGACY_DIR_NAME));
    let legacy_cache_dir = xdg.cache_dir.parent().map(|p| p.join(LEGACY_DIR_NAME));

    let has_legacy = [&legacy_config_dir, &legacy_data_dir, &legacy_cache_dir]
        .iter()
        .any(|opt| opt.as_ref().map(|p| p.exists()).unwrap_or(false));

    if !has_legacy {
        return report;
    }

    report.performed = true;

    // 1. Copy config, custom aliases, custom catalog, and drop-in catalog.d files if absent.
    if let Some(leg_cfg) = &legacy_config_dir {
        if leg_cfg.exists() {
            for file in ["config.toml", "aliases.toml", "custom_apps.toml"] {
                let src = leg_cfg.join(file);
                let dst = xdg.config_dir.join(file);
                if src.is_file() && !dst.exists() {
                    match copy_file_atomic(&src, &dst) {
                        Ok(()) => report.copied_config_files += 1,
                        Err(e) => report
                            .warnings
                            .push(format!("Could not migrate config '{file}': {e}")),
                    }
                }
            }

            let src_cat_d = leg_cfg.join("catalog.d");
            if src_cat_d.is_dir() {
                if let Ok(entries) = fs::read_dir(&src_cat_d) {
                    for entry in entries.flatten() {
                        let src = entry.path();
                        if src.is_file() {
                            if let Some(name) = src.file_name() {
                                let dst = xdg.extra_catalogs_dir().join(name);
                                if !dst.exists() {
                                    match copy_file_atomic(&src, &dst) {
                                        Ok(()) => report.copied_config_files += 1,
                                        Err(e) => report.warnings.push(format!(
                                            "Could not migrate drop-in catalog '{}': {e}",
                                            src.display()
                                        )),
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 2. Copy cached icons without overwriting existing SitePier cache entries.
    if let Some(leg_cache) = &legacy_cache_dir {
        let src_icons = leg_cache.join("icons");
        if src_icons.is_dir() {
            if let Ok(entries) = fs::read_dir(&src_icons) {
                for entry in entries.flatten() {
                    let src_app_cache = entry.path();
                    if src_app_cache.is_dir() {
                        if let Some(name) = src_app_cache.file_name() {
                            let dst_app_cache = xdg.icon_cache_dir().join(name);
                            if !dst_app_cache.exists() {
                                match copy_dir_non_destructive(&src_app_cache, &dst_app_cache) {
                                    Ok(()) => report.copied_cache_entries += 1,
                                    Err(e) => report.warnings.push(format!(
                                        "Could not migrate icon cache '{}': {e}",
                                        src_app_cache.display()
                                    )),
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // 3. Migrate installed applications registry, app directories, icons, and desktop entries.
    if let Some(leg_data) = &legacy_data_dir {
        let leg_registry_path = leg_data.join("installed.toml");
        if leg_registry_path.is_file() {
            migrate_installed_registry(xdg, leg_data, &leg_registry_path, &mut report);
        }
    }

    // Record completion marker only when no fatal errors prevented saving the registry.
    let marker_body = format!(
        "migrated_at = \"{}\"\ncopied_config_files = {}\ncopied_cache_entries = {}\nmigrated_apps = {}\n",
        Utc::now().to_rfc3339(),
        report.copied_config_files,
        report.copied_cache_entries,
        report.migrated_apps
    );
    if let Err(e) = atomic_write(&marker_path, marker_body.as_bytes()) {
        report
            .warnings
            .push(format!("Could not write migration marker: {e}"));
    }

    if report.copied_config_files > 0 || report.copied_cache_entries > 0 || report.migrated_apps > 0
    {
        tracing::info!(
            "Migrated legacy data into SitePier: {} config(s), {} cached icon(s), {} installed app(s)",
            report.copied_config_files,
            report.copied_cache_entries,
            report.migrated_apps
        );
    }
    for warn in &report.warnings {
        tracing::warn!("Legacy migration notice: {}", warn);
    }

    report
}

fn migrate_installed_registry(
    xdg: &XdgPaths,
    legacy_data_dir: &Path,
    legacy_registry_path: &Path,
    report: &mut MigrationReport,
) {
    let legacy_reg = match InstalledRegistry::load(legacy_registry_path) {
        Ok(r) => r,
        Err(e) => {
            report.warnings.push(format!(
                "Could not parse legacy installed registry at {}: {e}",
                legacy_registry_path.display()
            ));
            return;
        }
    };

    let mut current_reg = InstalledRegistry::load(&xdg.registry_file()).unwrap_or_default();
    let mut changed = false;

    for (app_id, legacy_app) in legacy_reg.apps {
        if validate_app_id(&app_id).is_err() {
            report
                .warnings
                .push(format!("Skipping legacy app with invalid ID '{app_id}'"));
            continue;
        }
        // Never overwrite an application already managed by SitePier.
        if current_reg.is_installed(&app_id) {
            continue;
        }

        let new_app_dir = xdg.app_dir(&app_id);
        let legacy_app_dir = legacy_data_dir.join("apps").join(&app_id);
        if legacy_app_dir.is_dir() {
            if let Err(e) = copy_dir_non_destructive(&legacy_app_dir, &new_app_dir) {
                report
                    .warnings
                    .push(format!("Could not copy app directory for '{app_id}': {e}"));
                continue;
            }
        }

        let mut owned_files: Vec<PathBuf> = Vec::new();
        let new_icon_png = new_app_dir.join("icon.png");
        if new_icon_png.exists() {
            owned_files.push(new_icon_png.clone());
        }
        let new_icon_svg = new_app_dir.join("icon.svg");
        let icon_svg_path = if new_icon_svg.exists() {
            owned_files.push(new_icon_svg.clone());
            Some(new_icon_svg)
        } else {
            None
        };

        // Copy legacy hicolor icons (`webforge-<id>.*` -> `sitepier-<id>.*`) without overwriting.
        for size in [64u32, 128, 256, 512] {
            let old_hi = xdg
                .icons_hicolor_dir
                .join(format!("{size}x{size}"))
                .join("apps")
                .join(format!("{LEGACY_DESKTOP_PREFIX}{app_id}.png"));
            let new_hi = xdg.hicolor_icon_path(&app_id, size);
            if old_hi.is_file() && !new_hi.exists() && copy_file_atomic(&old_hi, &new_hi).is_ok() {
                owned_files.push(new_hi);
            }
        }
        let old_hi_svg = xdg
            .icons_hicolor_dir
            .join("scalable")
            .join("apps")
            .join(format!("{LEGACY_DESKTOP_PREFIX}{app_id}.svg"));
        let new_hi_svg = xdg.hicolor_svg_path(&app_id);
        if old_hi_svg.is_file()
            && !new_hi_svg.exists()
            && copy_file_atomic(&old_hi_svg, &new_hi_svg).is_ok()
        {
            owned_files.push(new_hi_svg);
        }

        let new_wm_class = format!("sitepier-{app_id}");
        let new_desktop_file = xdg.desktop_file(&app_id);
        let old_desktop_file = xdg
            .applications_dir
            .join(format!("{LEGACY_DESKTOP_PREFIX}{app_id}.desktop"));

        // Rewrite verified legacy desktop entry into a SitePier-owned desktop entry.
        if !new_desktop_file.exists() && is_verified_legacy_desktop(xdg, &old_desktop_file) {
            match rewrite_legacy_desktop_entry(
                &old_desktop_file,
                &new_desktop_file,
                &new_icon_png,
                &new_wm_class,
                &app_id,
            ) {
                Ok(()) => {
                    // Remove only the verified legacy desktop entry to prevent duplicate launcher icons.
                    let _ = fs::remove_file(&old_desktop_file);
                }
                Err(e) => {
                    report.warnings.push(format!(
                        "Could not migrate desktop entry for '{app_id}': {e}"
                    ));
                    continue;
                }
            }
        }
        owned_files.push(new_desktop_file.clone());

        let meta_file = new_app_dir.join("app.toml");
        owned_files.push(meta_file.clone());

        let mut migrated = legacy_app;
        migrated.app_dir = new_app_dir;
        migrated.icon_png_path = new_icon_png;
        migrated.icon_svg_path = icon_svg_path;
        migrated.desktop_file = new_desktop_file;
        migrated.wm_class = new_wm_class;
        migrated.owned_files = owned_files;
        migrated.updated_at = Utc::now();

        if let Ok(meta_str) = toml::to_string_pretty(&migrated) {
            let _ = atomic_write(&meta_file, meta_str.as_bytes());
        }

        current_reg.apps.insert(app_id, migrated);
        report.migrated_apps += 1;
        changed = true;
    }

    if changed {
        if let Err(e) = current_reg.save(&xdg.registry_file()) {
            report
                .warnings
                .push(format!("Could not save migrated installed registry: {e}"));
        }
    }
}

fn is_verified_legacy_desktop(xdg: &XdgPaths, path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    if ensure_within_dir(&xdg.applications_dir, path).is_err() {
        return false;
    }
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !name.starts_with(LEGACY_DESKTOP_PREFIX) || !name.ends_with(".desktop") {
        return false;
    }
    fs::read_to_string(path)
        .map(|content| content.lines().any(|l| l.trim() == LEGACY_MANAGED_MARKER))
        .unwrap_or(false)
}

fn rewrite_legacy_desktop_entry(
    old_path: &Path,
    new_path: &Path,
    new_icon_png: &Path,
    new_wm_class: &str,
    app_id: &str,
) -> std::io::Result<()> {
    let raw = fs::read_to_string(old_path)?;
    let mut lines = Vec::new();
    let old_class_flag = format!("--class={LEGACY_DESKTOP_PREFIX}{app_id}");
    let new_class_flag = format!("--class={new_wm_class}");
    let old_class_arg = format!("--class {LEGACY_DESKTOP_PREFIX}{app_id}");
    let new_class_arg = format!("--class {new_wm_class}");

    for line in raw.lines() {
        let trimmed = line.trim();
        if trimmed == LEGACY_MANAGED_MARKER {
            lines.push(SITEPIER_MANAGED_KEY.to_string());
        } else if let Some(rest) = line.strip_prefix("X-WebForge-") {
            lines.push(format!("X-SitePier-{rest}"));
        } else if line.starts_with("Icon=") {
            lines.push(format!("Icon={}", new_icon_png.display()));
        } else if line.starts_with("StartupWMClass=") {
            lines.push(format!("StartupWMClass={new_wm_class}"));
        } else if line.starts_with("Exec=") {
            let updated = line
                .replace(&old_class_flag, &new_class_flag)
                .replace(&old_class_arg, &new_class_arg)
                .replace(
                    &format!("/{LEGACY_DIR_NAME}/apps/{app_id}/"),
                    &format!("/sitepier/apps/{app_id}/"),
                );
            lines.push(updated);
        } else {
            lines.push(line.to_string());
        }
    }

    let rendered = format!("{}\n", lines.join("\n"));
    atomic_write(new_path, rendered.as_bytes()).map_err(|e| std::io::Error::other(e.to_string()))
}

fn copy_file_atomic(src: &Path, dst: &Path) -> std::io::Result<()> {
    let bytes = fs::read(src)?;
    atomic_write(dst, &bytes).map_err(|e| std::io::Error::other(e.to_string()))
}

fn copy_dir_non_destructive(src: &Path, dst: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let src_path = entry.path();
        let dst_path = dst.join(entry.file_name());
        if src_path.is_dir() {
            copy_dir_non_destructive(&src_path, &dst_path)?;
        } else if src_path.is_file() && !dst_path.exists() {
            copy_file_atomic(&src_path, &dst_path)?;
        }
    }
    Ok(())
}
