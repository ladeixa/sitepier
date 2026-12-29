use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use chrono::Utc;

use crate::browser::detect::{find_in_path, resolve_browser};
use crate::browser::launch::{
    build_launch_command, logical_desktop_id, resolve_runtime_wm_class, spawn_detached,
};
use crate::browser::{BrowserKind, DetectedBrowser};
use crate::catalog::CatalogEntry;
use crate::config::Config;
use crate::errors::{Result, SitePierError};
use crate::installer::desktop::{
    render_desktop_entry, verify_sitepier_desktop_ownership, DesktopEntrySpec,
};
use crate::installer::icons::prepare_app_icon;
use crate::installer::{InstallOptions, InstalledApp, InstalledRegistry};
use crate::utils::validation::{
    atomic_write, ensure_within_dir, validate_app_id, validate_app_name, validate_url,
};
use crate::utils::xdg::XdgPaths;

/// Result returned after a successful installation or update.
#[derive(Debug, Clone)]
pub struct InstallReport {
    pub app: InstalledApp,
    pub warnings: Vec<String>,
}

/// Summary of automatic window-class integration updates applied to existing installations.
#[derive(Debug, Default, Clone)]
pub struct SyncReport {
    pub updated_apps: usize,
    pub warnings: Vec<String>,
}

/// Manages transactional installation, launch, update, migration, and safe removal of web applications.
pub struct InstallManager<'a> {
    xdg: &'a XdgPaths,
    config: &'a Config,
}

impl<'a> InstallManager<'a> {
    pub fn new(xdg: &'a XdgPaths, config: &'a Config) -> Self {
        Self { xdg, config }
    }

    /// Install (or reinstall/update) a web application with rollback on partial failure.
    pub fn install(
        &self,
        entry: &CatalogEntry,
        browsers: &[DetectedBrowser],
        registry: &mut InstalledRegistry,
        options: &InstallOptions,
    ) -> Result<InstallReport> {
        validate_app_id(&entry.id)?;
        let validated_name = validate_app_name(&entry.name)?;
        let validated_url = validate_url(&entry.url)?;

        let existing = registry.get(&entry.id).cloned();
        if existing.is_some() && !options.allow_reinstall {
            return Err(SitePierError::AlreadyInstalled(entry.name.clone()));
        }

        if browsers.is_empty() {
            return Err(SitePierError::NoBrowserDetected);
        }

        let per_app_override = options
            .browser_override
            .as_deref()
            .or_else(|| {
                self.config
                    .browser
                    .per_app
                    .get(&entry.id)
                    .map(String::as_str)
            })
            .or(entry.preferred_browser.as_deref());

        let browser = if let Some(explicit) = options.browser_override.as_deref() {
            crate::browser::detect::find_matching_browser(browsers, explicit)
                .ok_or_else(|| SitePierError::BrowserNotAvailable(explicit.to_string()))?
        } else {
            resolve_browser(
                browsers,
                per_app_override,
                self.config.browser.default.as_deref(),
            )
            .ok_or(SitePierError::NoBrowserDetected)?
        };

        self.xdg.ensure_dirs()?;

        let app_dir = ensure_within_dir(&self.xdg.apps_dir, &self.xdg.app_dir(&entry.id))?;
        let desktop_file = ensure_within_dir(
            &self.xdg.applications_dir,
            &self.xdg.desktop_file(&entry.id),
        )?;

        // Never overwrite an unrelated desktop file.
        verify_sitepier_desktop_ownership(&desktop_file)?;

        let wm_class = resolve_runtime_wm_class(browser.kind, &entry.id, validated_url.as_str())?;
        let logical_id = logical_desktop_id(&entry.id);
        let alias_desktop_file = if wm_class != logical_id {
            let alias_path = ensure_within_dir(
                &self.xdg.applications_dir,
                &self.xdg.window_class_desktop_file(&wm_class),
            )?;
            verify_sitepier_desktop_ownership(&alias_path)?;
            Some(alias_path)
        } else {
            None
        };

        let is_fresh_install = existing.is_none();
        let mut rollback = RollbackGuard::new(is_fresh_install);

        let result = (|| -> Result<InstallReport> {
            let mut warnings = Vec::new();

            if !browser.capability.is_standalone() {
                if let Some(note) = &browser.notes {
                    warnings.push(note.clone());
                }
            }

            if !app_dir.exists() {
                fs::create_dir_all(&app_dir).map_err(|source| SitePierError::Io {
                    path: app_dir.clone(),
                    source,
                })?;
                rollback.track_dir(app_dir.clone());
            }

            // 1. Prepare, validate, cache, and convert icon.
            let prepared_icon = prepare_app_icon(
                &entry.id,
                &validated_name,
                &entry.icon,
                &self.xdg.icon_cache_dir(),
                &app_dir,
                &self.xdg.icons_hicolor_dir,
                &self.config.icons,
                options.refresh_icon,
                options.offline,
            )?;

            if let Some(warn) = prepared_icon.warning {
                warnings.push(warn);
            }

            let mut owned_files = Vec::new();
            owned_files.push(prepared_icon.primary_png.clone());
            rollback.track_file(prepared_icon.primary_png.clone());

            if let Some(svg_path) = &prepared_icon.original_svg {
                owned_files.push(svg_path.clone());
                rollback.track_file(svg_path.clone());
                let hicolor_svg = self.xdg.hicolor_svg_path(&entry.id);
                if hicolor_svg.exists() {
                    owned_files.push(hicolor_svg.clone());
                    rollback.track_file(hicolor_svg);
                }
            }
            for (_, png_path) in &prepared_icon.extra_pngs {
                owned_files.push(png_path.clone());
                rollback.track_file(png_path.clone());
            }

            // Also mirror hicolor icons under `<wm_class>` when it differs from `sitepier-<id>`,
            // so icon-theme lookups directly by Hyprland/Wayland window class resolve immediately.
            if wm_class != logical_id {
                let mirrored = self.mirror_hicolor_icons_for_wm_class(
                    &wm_class,
                    &prepared_icon.primary_png,
                    prepared_icon.original_svg.as_deref(),
                    &prepared_icon.extra_pngs,
                );
                for p in mirrored {
                    owned_files.push(p.clone());
                    rollback.track_file(p);
                }
            }

            // 2. Build browser launch command (opt-in isolated profile if configured).
            let isolated_profile =
                if self.config.browser.use_isolated_profiles && browser.kind.is_chromium_based() {
                    let prof = app_dir.join("profile");
                    fs::create_dir_all(&prof).map_err(|source| SitePierError::Io {
                        path: prof.clone(),
                        source,
                    })?;
                    Some(prof)
                } else {
                    None
                };

            let launch_cmd = build_launch_command(
                browser,
                validated_url.as_str(),
                &wm_class,
                isolated_profile.as_deref(),
            )?;

            // 3. Render & atomically write primary visible desktop entry.
            let base_spec = DesktopEntrySpec {
                app_id: entry.id.clone(),
                name: validated_name.clone(),
                comment: entry.description.clone(),
                url: validated_url.to_string(),
                browser_id: browser.id().to_string(),
                exec: launch_cmd,
                icon_path: prepared_icon.primary_png.display().to_string(),
                categories: entry.categories.clone(),
                wm_class: wm_class.clone(),
                no_display_alias: false,
            };

            let desktop_content = render_desktop_entry(&base_spec)?;
            atomic_write(&desktop_file, desktop_content.as_bytes())?;
            owned_files.push(desktop_file.clone());
            rollback.track_file(desktop_file.clone());

            // 4. Write hidden (`NoDisplay=true`) window-class binding desktop entry when needed
            //    so compositors/shells using `DesktopEntries.byId(window.class)` (such as End4Dots
            //    Quickshell) resolve directly to this app's icon without fuzzy-matching Chrome.
            if let Some(alias_path) = &alias_desktop_file {
                let mut alias_spec = base_spec;
                alias_spec.no_display_alias = true;
                let alias_content = render_desktop_entry(&alias_spec)?;
                atomic_write(alias_path, alias_content.as_bytes())?;
                owned_files.push(alias_path.clone());
                rollback.track_file(alias_path.clone());
            }

            // Clean up superseded alias desktop file and old wm_class hicolor icons on reinstall/URL change.
            if let Some(prev) = &existing {
                if prev.wm_class != wm_class {
                    if let Some(old_alias) = &prev.window_class_desktop_file {
                        if Some(old_alias) != alias_desktop_file.as_ref()
                            && old_alias.exists()
                            && ensure_within_dir(&self.xdg.applications_dir, old_alias).is_ok()
                            && verify_sitepier_desktop_ownership(old_alias).is_ok()
                        {
                            let _ = fs::remove_file(old_alias);
                        }
                    }
                    self.remove_stale_wm_class_hicolor_icons(&prev.wm_class, &logical_id);
                }
            }

            // 5. Write per-app metadata manifest inside app_dir.
            let now = Utc::now();
            let installed_at = existing.as_ref().map(|e| e.installed_at).unwrap_or(now);
            let meta_file = app_dir.join("app.toml");
            owned_files.push(meta_file.clone());

            let installed_app = InstalledApp {
                id: entry.id.clone(),
                name: validated_name,
                url: validated_url.to_string(),
                description: entry.description.clone(),
                browser_id: browser.id().to_string(),
                browser_name: browser.display_name(),
                browser_executable: browser.executable_summary(),
                capability: browser.capability.clone(),
                wm_class,
                desktop_file: desktop_file.clone(),
                window_class_desktop_file: alias_desktop_file.clone(),
                app_dir: app_dir.clone(),
                icon_png_path: prepared_icon.primary_png,
                icon_svg_path: prepared_icon.original_svg,
                icon_origin: prepared_icon.origin,
                icon_source_label: prepared_icon.source_label,
                categories: entry.categories.clone(),
                use_isolated_profile: isolated_profile.is_some(),
                owned_files,
                installed_at,
                updated_at: now,
            };

            let app_meta_str = toml::to_string_pretty(&installed_app)
                .map_err(|e| SitePierError::Config(e.to_string()))?;
            atomic_write(&meta_file, app_meta_str.as_bytes())?;
            rollback.track_file(meta_file);

            // 6. Commit registry atomically.
            registry
                .apps
                .insert(installed_app.id.clone(), installed_app.clone());
            registry.save(&self.xdg.registry_file())?;

            // 7. Opportunistically refresh freedesktop caches (non-fatal).
            refresh_desktop_caches(self.xdg);

            Ok(InstallReport {
                app: installed_app,
                warnings,
            })
        })();

        match result {
            Ok(report) => {
                rollback.commit();
                Ok(report)
            }
            Err(err) => {
                rollback.rollback();
                Err(err)
            }
        }
    }

    /// Safely migrate/sync existing SitePier-managed installations whose desktop entries still
    /// carry an outdated `StartupWMClass` (e.g. `sitepier-<id>` on Chromium Wayland) or are
    /// missing the hidden window-class binding desktop entry.
    ///
    /// - Preserves existing icons (never redownloads or overwrites user/custom icons).
    /// - Never modifies or deletes unrelated desktop entries.
    /// - Idempotent: performs zero writes once every installed app is already up to date.
    pub fn sync_existing_installations(
        &self,
        browsers: &[DetectedBrowser],
        registry: &mut InstalledRegistry,
    ) -> SyncReport {
        let mut report = SyncReport::default();
        let ids: Vec<String> = registry.apps.keys().cloned().collect();
        let mut changed_any = false;

        for id in ids {
            let Some(app) = registry.apps.get(&id).cloned() else {
                continue;
            };
            let Some(browser_kind) = BrowserKind::from_id(&app.browser_id) else {
                continue;
            };
            let Ok(expected_wm_class) = resolve_runtime_wm_class(browser_kind, &app.id, &app.url)
            else {
                continue;
            };
            let logical_id = logical_desktop_id(&app.id);
            let needs_alias = expected_wm_class != logical_id;
            let expected_alias_path = if needs_alias {
                Some(self.xdg.window_class_desktop_file(&expected_wm_class))
            } else {
                None
            };

            let desktop_has_expected_wm = fs::read_to_string(&app.desktop_file)
                .map(|raw| {
                    raw.lines()
                        .any(|l| l.trim() == format!("StartupWMClass={expected_wm_class}"))
                })
                .unwrap_or(false);

            let alias_in_sync = match &expected_alias_path {
                Some(p) => app.window_class_desktop_file.as_ref() == Some(p) && p.is_file(),
                None => app.window_class_desktop_file.is_none(),
            };

            if app.wm_class == expected_wm_class && desktop_has_expected_wm && alias_in_sync {
                continue;
            }

            // Reconstruct the browser launch command without touching icons or network.
            let browser = crate::browser::detect::find_matching_browser(browsers, &app.browser_id)
                .cloned()
                .or_else(|| fallback_detected_browser(&app, browser_kind));
            let Some(browser) = browser else {
                report.warnings.push(format!(
                    "Skipped window-class sync for '{}': browser '{}' not resolvable",
                    app.name, app.browser_id
                ));
                continue;
            };

            let isolated_profile = if app.use_isolated_profile && browser.kind.is_chromium_based() {
                Some(app.app_dir.join("profile"))
            } else {
                None
            };
            let Ok(launch_cmd) = build_launch_command(
                &browser,
                &app.url,
                &expected_wm_class,
                isolated_profile.as_deref(),
            ) else {
                continue;
            };

            // Verify ownership of both target desktop entries before touching anything.
            if ensure_within_dir(&self.xdg.applications_dir, &app.desktop_file).is_err()
                || verify_sitepier_desktop_ownership(&app.desktop_file).is_err()
            {
                report.warnings.push(format!(
                    "Skipped '{}': desktop file '{}' failed SitePier ownership verification",
                    app.name,
                    app.desktop_file.display()
                ));
                continue;
            }
            if let Some(alias_path) = &expected_alias_path {
                if ensure_within_dir(&self.xdg.applications_dir, alias_path).is_err()
                    || verify_sitepier_desktop_ownership(alias_path).is_err()
                {
                    report.warnings.push(format!(
                        "Skipped window-class alias for '{}': '{}' is not owned by SitePier",
                        app.name,
                        alias_path.display()
                    ));
                    continue;
                }
            }

            let base_spec = DesktopEntrySpec {
                app_id: app.id.clone(),
                name: app.name.clone(),
                comment: app.description.clone(),
                url: app.url.clone(),
                browser_id: app.browser_id.clone(),
                exec: launch_cmd,
                icon_path: app.icon_png_path.display().to_string(),
                categories: app.categories.clone(),
                wm_class: expected_wm_class.clone(),
                no_display_alias: false,
            };

            let Ok(primary_content) = render_desktop_entry(&base_spec) else {
                continue;
            };
            if let Err(e) = atomic_write(&app.desktop_file, primary_content.as_bytes()) {
                report.warnings.push(format!(
                    "Could not update desktop entry for '{}': {e}",
                    app.name
                ));
                continue;
            }

            let mut updated_owned = app.owned_files.clone();
            if !updated_owned.contains(&app.desktop_file) {
                updated_owned.push(app.desktop_file.clone());
            }

            if let Some(alias_path) = &expected_alias_path {
                let mut alias_spec = base_spec;
                alias_spec.no_display_alias = true;
                if let Ok(alias_content) = render_desktop_entry(&alias_spec) {
                    if let Err(e) = atomic_write(alias_path, alias_content.as_bytes()) {
                        report.warnings.push(format!(
                            "Could not write window-class alias for '{}': {e}",
                            app.name
                        ));
                        continue;
                    }
                    if !updated_owned.contains(alias_path) {
                        updated_owned.push(alias_path.clone());
                    }
                }

                // Mirror existing local PNG/SVG icons under `<expected_wm_class>` in hicolor.
                let existing_sized: Vec<(u32, PathBuf)> = [64u32, 128, 256]
                    .into_iter()
                    .filter_map(|sz| {
                        let p = self.xdg.hicolor_icon_path(&app.id, sz);
                        p.is_file().then_some((sz, p))
                    })
                    .collect();
                for mirrored in self.mirror_hicolor_icons_for_wm_class(
                    &expected_wm_class,
                    &app.icon_png_path,
                    app.icon_svg_path.as_deref(),
                    &existing_sized,
                ) {
                    if !updated_owned.contains(&mirrored) {
                        updated_owned.push(mirrored);
                    }
                }
            }

            // Clean up any stale previous alias desktop file owned by SitePier.
            if let Some(old_alias) = &app.window_class_desktop_file {
                if Some(old_alias) != expected_alias_path.as_ref()
                    && old_alias.exists()
                    && ensure_within_dir(&self.xdg.applications_dir, old_alias).is_ok()
                    && verify_sitepier_desktop_ownership(old_alias).is_ok()
                {
                    let _ = fs::remove_file(old_alias);
                }
            }

            let mut updated_app = app;
            updated_app.wm_class = expected_wm_class;
            updated_app.window_class_desktop_file = expected_alias_path;
            updated_app.owned_files = updated_owned;
            updated_app.updated_at = Utc::now();

            let meta_file = updated_app.app_dir.join("app.toml");
            if let Ok(meta_str) = toml::to_string_pretty(&updated_app) {
                let _ = atomic_write(&meta_file, meta_str.as_bytes());
            }

            registry.apps.insert(id, updated_app);
            report.updated_apps += 1;
            changed_any = true;
        }

        if changed_any {
            if let Err(e) = registry.save(&self.xdg.registry_file()) {
                report
                    .warnings
                    .push(format!("Could not save updated registry after sync: {e}"));
            } else {
                refresh_desktop_caches(self.xdg);
            }
        }

        report
    }

    /// Launch an installed web application using its configured browser without shell interpolation.
    pub fn launch(&self, app: &InstalledApp, browsers: &[DetectedBrowser]) -> Result<()> {
        let browser = crate::browser::detect::find_matching_browser(browsers, &app.browser_id)
            .or_else(|| resolve_browser(browsers, None, self.config.browser.default.as_deref()))
            .ok_or_else(|| SitePierError::BrowserNotAvailable(app.browser_id.clone()))?;

        let isolated_profile = if app.use_isolated_profile && browser.kind.is_chromium_based() {
            Some(app.app_dir.join("profile"))
        } else {
            None
        };

        let wm_class = resolve_runtime_wm_class(browser.kind, &app.id, &app.url)
            .unwrap_or_else(|_| app.wm_class.clone());

        let cmd = build_launch_command(browser, &app.url, &wm_class, isolated_profile.as_deref())?;
        spawn_detached(&cmd)
    }

    /// Safely remove a single SitePier-managed application.
    ///
    /// Strictly verifies ownership before removing any file and never touches shared browser
    /// profiles or unrelated desktop entries/icons.
    pub fn remove(&self, app_id: &str, registry: &mut InstalledRegistry) -> Result<InstalledApp> {
        validate_app_id(app_id)?;
        let app = registry
            .get(app_id)
            .cloned()
            .ok_or_else(|| SitePierError::NotInstalled(app_id.to_string()))?;

        // 1. Verify and remove primary desktop entry.
        if app.desktop_file.exists() {
            ensure_within_dir(&self.xdg.applications_dir, &app.desktop_file)?;
            verify_sitepier_desktop_ownership(&app.desktop_file)?;
            fs::remove_file(&app.desktop_file).map_err(|source| SitePierError::Io {
                path: app.desktop_file.clone(),
                source,
            })?;
        }

        // 2. Verify and remove hidden window-class binding desktop entry (if any).
        if let Some(alias_file) = &app.window_class_desktop_file {
            if alias_file.exists() {
                ensure_within_dir(&self.xdg.applications_dir, alias_file)?;
                verify_sitepier_desktop_ownership(alias_file)?;
                fs::remove_file(alias_file).map_err(|source| SitePierError::Io {
                    path: alias_file.clone(),
                    source,
                })?;
            }
        }

        // 3. Remove every tracked hicolor/sitepier icon file after verifying ownership.
        for file in &app.owned_files {
            if !file.exists()
                || file == &app.desktop_file
                || app.window_class_desktop_file.as_ref() == Some(file)
            {
                continue;
            }
            if is_safe_owned_file(self.xdg, &app.id, &app.wm_class, file) {
                let _ = fs::remove_file(file);
            } else {
                tracing::warn!(
                    "Skipping removal of path outside SitePier ownership bounds: {:?}",
                    file
                );
            }
        }

        // 4. Remove dedicated SitePier app directory (preserving user's shared browser profiles,
        //    which are never inside app_dir).
        if app.app_dir.exists() {
            let safe_dir = ensure_within_dir(&self.xdg.apps_dir, &app.app_dir)?;
            if safe_dir != self.xdg.apps_dir {
                fs::remove_dir_all(&safe_dir).map_err(|source| SitePierError::Io {
                    path: safe_dir,
                    source,
                })?;
            }
        }

        // 5. Update registry atomically.
        registry.apps.remove(app_id);
        registry.save(&self.xdg.registry_file())?;

        refresh_desktop_caches(self.xdg);
        Ok(app)
    }

    /// Safely remove all SitePier-managed applications.
    pub fn remove_all(&self, registry: &mut InstalledRegistry) -> Result<Vec<InstalledApp>> {
        let ids: Vec<String> = registry.apps.keys().cloned().collect();
        let mut removed = Vec::with_capacity(ids.len());
        for id in ids {
            removed.push(self.remove(&id, registry)?);
        }
        Ok(removed)
    }

    fn mirror_hicolor_icons_for_wm_class(
        &self,
        wm_class: &str,
        primary_png: &Path,
        original_svg: Option<&Path>,
        sized_pngs: &[(u32, PathBuf)],
    ) -> Vec<PathBuf> {
        let mut created = Vec::new();
        if let Some(svg) = original_svg {
            if let Ok(bytes) = fs::read(svg) {
                let dst = self.xdg.hicolor_named_svg_path(wm_class);
                if atomic_write(&dst, &bytes).is_ok() {
                    created.push(dst);
                }
            }
        }
        if sized_pngs.is_empty() {
            if let Ok(bytes) = fs::read(primary_png) {
                let dst = self
                    .xdg
                    .hicolor_named_icon_path(wm_class, self.config.icons.preferred_size);
                if atomic_write(&dst, &bytes).is_ok() {
                    created.push(dst);
                }
            }
        } else {
            for (size, src_png) in sized_pngs {
                if let Ok(bytes) = fs::read(src_png) {
                    let dst = self.xdg.hicolor_named_icon_path(wm_class, *size);
                    if atomic_write(&dst, &bytes).is_ok() {
                        created.push(dst);
                    }
                }
            }
        }
        created
    }

    fn remove_stale_wm_class_hicolor_icons(&self, old_wm_class: &str, logical_id: &str) {
        if old_wm_class == logical_id || old_wm_class.is_empty() {
            return;
        }
        let svg = self.xdg.hicolor_named_svg_path(old_wm_class);
        if svg.is_file() {
            let _ = fs::remove_file(svg);
        }
        for size in [64u32, 128, 256, 512] {
            let png = self.xdg.hicolor_named_icon_path(old_wm_class, size);
            if png.is_file() {
                let _ = fs::remove_file(png);
            }
        }
    }
}

fn fallback_detected_browser(
    app: &InstalledApp,
    browser_kind: BrowserKind,
) -> Option<DetectedBrowser> {
    let exe = app.browser_executable.trim();
    if exe.is_empty() {
        return None;
    }
    let installation = if let Some(fp_app_id) = exe.strip_prefix("flatpak run ") {
        let flatpak_bin = find_in_path("flatpak").unwrap_or_else(|| PathBuf::from("flatpak"));
        crate::browser::BrowserInstallation::Flatpak {
            flatpak_bin,
            app_id: fp_app_id.trim().to_string(),
        }
    } else {
        crate::browser::BrowserInstallation::NativeBinary(PathBuf::from(exe))
    };

    Some(DetectedBrowser {
        kind: browser_kind,
        installation,
        capability: app.capability.clone(),
        notes: None,
    })
}

/// Verify that a file path is strictly owned by SitePier for `app_id` / `wm_class`.
fn is_safe_owned_file(xdg: &XdgPaths, app_id: &str, wm_class: &str, candidate: &Path) -> bool {
    let expected_prefix = format!("sitepier-{app_id}");
    let app_dir = xdg.app_dir(app_id);

    // Inside ~/.local/share/sitepier/apps/<app_id>/
    if ensure_within_dir(&app_dir, candidate).is_ok() {
        return true;
    }

    // Inside ~/.local/share/icons/hicolor/... matching `sitepier-<app_id>` or `<wm_class>`
    if ensure_within_dir(&xdg.icons_hicolor_dir, candidate).is_ok() {
        if let Some(name) = candidate.file_name().and_then(|n| n.to_str()) {
            let matches_primary = name.starts_with(&expected_prefix);
            let matches_wm = !wm_class.is_empty()
                && (name == format!("{wm_class}.png") || name == format!("{wm_class}.svg"));
            if matches_primary || matches_wm {
                return true;
            }
        }
    }

    // Inside ~/.local/share/sitepier/icons/ with `sitepier-<app_id>` filename prefix
    if ensure_within_dir(&xdg.sitepier_icons_dir, candidate).is_ok() {
        if let Some(name) = candidate.file_name().and_then(|n| n.to_str()) {
            if name.starts_with(&expected_prefix) {
                return true;
            }
        }
    }

    false
}

/// Opportunistically run `update-desktop-database` and `gtk-update-icon-cache` if installed.
fn refresh_desktop_caches(xdg: &XdgPaths) {
    if let Some(bin) = find_in_path("update-desktop-database") {
        let _ = Command::new(bin)
            .arg("-q")
            .arg(&xdg.applications_dir)
            .output();
    }
    if let Some(bin) = find_in_path("gtk-update-icon-cache") {
        if xdg.icons_hicolor_dir.join("index.theme").exists() {
            let _ = Command::new(bin)
                .args(["-f", "-t", "-q"])
                .arg(&xdg.icons_hicolor_dir)
                .output();
        }
    }
}

/// Rollback tracker that cleans up partially created files/dirs on failed fresh installations.
struct RollbackGuard {
    active: bool,
    created_files: Vec<PathBuf>,
    created_dirs: Vec<PathBuf>,
}

impl RollbackGuard {
    fn new(enabled: bool) -> Self {
        Self {
            active: enabled,
            created_files: Vec::new(),
            created_dirs: Vec::new(),
        }
    }

    fn track_file(&mut self, path: PathBuf) {
        if self.active {
            self.created_files.push(path);
        }
    }

    fn track_dir(&mut self, path: PathBuf) {
        if self.active {
            self.created_dirs.push(path);
        }
    }

    fn commit(&mut self) {
        self.active = false;
    }

    fn rollback(&mut self) {
        if !self.active {
            return;
        }
        for file in self.created_files.iter().rev() {
            let _ = fs::remove_file(file);
        }
        for dir in self.created_dirs.iter().rev() {
            let _ = fs::remove_dir_all(dir);
        }
        self.active = false;
    }
}
