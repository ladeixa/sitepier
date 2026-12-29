use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::browser::detect::find_in_path;
use crate::catalog::IconSource;
use crate::config::IconConfig;
use crate::errors::{Result, SitePierError};
use crate::installer::IconOrigin;
use crate::utils::validation::{
    atomic_write, is_valid_png_bytes, validate_svg_bytes, validate_url, MAX_PNG_BYTES,
};

/// Result of preparing and converting an application icon for installation.
#[derive(Debug, Clone)]
pub struct PreparedIcon {
    pub primary_png: PathBuf,
    pub original_svg: Option<PathBuf>,
    pub extra_pngs: Vec<(u32, PathBuf)>,
    pub origin: IconOrigin,
    pub source_label: String,
    pub converter_used: String,
    pub warning: Option<String>,
}

/// Cached icon metadata stored alongside cached assets in `$XDG_CACHE_HOME/sitepier/icons/<id>/meta.toml`.
#[derive(Debug, Clone, Serialize, Deserialize)]
struct CachedIconMeta {
    pub origin: IconOrigin,
    pub source_url: Option<String>,
    pub source_label: String,
    pub format: String, // "svg" or "png"
    pub fetched_at: DateTime<Utc>,
}

enum RawIconAsset {
    Svg(Vec<u8>),
    Png(Vec<u8>),
}

/// Status of available SVG-to-PNG converters (reported by `sitepier doctor`).
#[derive(Debug, Clone)]
pub struct ConverterDiagnostics {
    pub builtin_resvg: bool,
    pub rsvg_convert: Option<PathBuf>,
    pub imagemagick: Option<PathBuf>,
    pub inkscape: Option<PathBuf>,
}

pub fn detect_converters() -> ConverterDiagnostics {
    ConverterDiagnostics {
        builtin_resvg: true,
        rsvg_convert: find_in_path("rsvg-convert"),
        imagemagick: find_in_path("magick").or_else(|| find_in_path("convert")),
        inkscape: find_in_path("inkscape"),
    }
}

/// Download (or reuse cached) official icon, validate it, convert SVG to PNG at requested sizes,
/// and write output files into `app_dir` and `hicolor_dir`.
#[allow(clippy::too_many_arguments)]
pub fn prepare_app_icon(
    app_id: &str,
    app_name: &str,
    icon_source: &IconSource,
    cache_root: &Path,
    app_dir: &Path,
    hicolor_dir: &Path,
    config: &IconConfig,
    refresh_cache: bool,
    offline: bool,
) -> Result<PreparedIcon> {
    let app_cache_dir = cache_root.join(app_id);
    fs::create_dir_all(&app_cache_dir).map_err(|source| SitePierError::Io {
        path: app_cache_dir.clone(),
        source,
    })?;
    fs::create_dir_all(app_dir).map_err(|source| SitePierError::Io {
        path: app_dir.to_path_buf(),
        source,
    })?;

    let (asset, origin, source_label, warning) = resolve_icon_asset(
        app_name,
        icon_source,
        &app_cache_dir,
        config,
        refresh_cache,
        offline,
    )?;

    let primary_png = app_dir.join("icon.png");
    let mut original_svg_dest = None;
    let mut extra_pngs = Vec::new();
    let converter_used: String;

    match asset {
        RawIconAsset::Svg(svg_bytes) => {
            // Store original validated SVG in app_dir and hicolor scalable dir.
            let app_svg = app_dir.join("icon.svg");
            atomic_write(&app_svg, &svg_bytes)?;

            let hicolor_svg = hicolor_dir
                .join("scalable")
                .join("apps")
                .join(format!("sitepier-{app_id}.svg"));
            atomic_write(&hicolor_svg, &svg_bytes)?;
            original_svg_dest = Some(app_svg);

            // Convert to primary PNG resolution.
            let (primary_bytes, used) =
                convert_svg_to_png(&svg_bytes, config.preferred_size, &config.converter)?;
            converter_used = used;
            atomic_write(&primary_png, &primary_bytes)?;

            // Also place primary size in hicolor theme dir.
            let hicolor_primary = hicolor_dir
                .join(format!(
                    "{}x{}",
                    config.preferred_size, config.preferred_size
                ))
                .join("apps")
                .join(format!("sitepier-{app_id}.png"));
            atomic_write(&hicolor_primary, &primary_bytes)?;
            extra_pngs.push((config.preferred_size, hicolor_primary));

            // Generate additional useful raster sizes.
            for &size in &config.extra_sizes {
                if size == config.preferred_size || !(16..=1024).contains(&size) {
                    continue;
                }
                if let Ok((bytes, _)) = convert_svg_to_png(&svg_bytes, size, &config.converter) {
                    let hicolor_sized = hicolor_dir
                        .join(format!("{size}x{size}"))
                        .join("apps")
                        .join(format!("sitepier-{app_id}.png"));
                    atomic_write(&hicolor_sized, &bytes)?;
                    extra_pngs.push((size, hicolor_sized));
                }
            }
        }
        RawIconAsset::Png(png_bytes) => {
            converter_used = "direct-png".to_string();
            atomic_write(&primary_png, &png_bytes)?;
            let hicolor_primary = hicolor_dir
                .join(format!(
                    "{}x{}",
                    config.preferred_size, config.preferred_size
                ))
                .join("apps")
                .join(format!("sitepier-{app_id}.png"));
            atomic_write(&hicolor_primary, &png_bytes)?;
            extra_pngs.push((config.preferred_size, hicolor_primary));
        }
    }

    Ok(PreparedIcon {
        primary_png,
        original_svg: original_svg_dest,
        extra_pngs,
        origin,
        source_label,
        converter_used,
        warning,
    })
}

fn resolve_icon_asset(
    app_name: &str,
    source: &IconSource,
    app_cache_dir: &Path,
    config: &IconConfig,
    refresh_cache: bool,
    offline: bool,
) -> Result<(RawIconAsset, IconOrigin, String, Option<String>)> {
    // 1. User-supplied local icon file (for custom web apps or user override).
    if let Some(local) = &source.local_path {
        let local_trimmed = local.trim();
        if !local_trimmed.is_empty() {
            let path = PathBuf::from(local_trimmed);
            let bytes = fs::read(&path).map_err(|err| SitePierError::Io {
                path: path.clone(),
                source: err,
            })?;
            if is_valid_png_bytes(&bytes) {
                return Ok((
                    RawIconAsset::Png(bytes),
                    IconOrigin::UserLocal,
                    format!("Local PNG ({})", path.display()),
                    None,
                ));
            }
            validate_svg_bytes(&bytes)?;
            verify_svg_parseable(&bytes)?;
            return Ok((
                RawIconAsset::Svg(bytes),
                IconOrigin::UserLocal,
                format!("Local SVG ({})", path.display()),
                None,
            ));
        }
    }

    // 2. Check cached official icon first to avoid repeated network downloads.
    if !refresh_cache {
        if let Some((asset, meta)) = load_cached_icon(app_cache_dir) {
            if meta.origin.is_official() {
                return Ok((asset, IconOrigin::OfficialCached, meta.source_label, None));
            }
        }
    }

    // 3. Download from verified official remote URLs.
    let mut candidate_urls = Vec::new();
    if let Some(primary) = &source.primary_url {
        if !primary.trim().is_empty() {
            candidate_urls.push(primary.trim().to_string());
        }
    }
    for fb in &source.fallback_urls {
        if !fb.trim().is_empty() {
            candidate_urls.push(fb.trim().to_string());
        }
    }

    let mut last_error: Option<String> = None;

    if !offline && !candidate_urls.is_empty() {
        for url in &candidate_urls {
            match download_and_validate_icon(url, config.download_timeout_secs) {
                Ok(asset) => {
                    let format = match &asset {
                        RawIconAsset::Svg(_) => "svg",
                        RawIconAsset::Png(_) => "png",
                    };
                    let label = if source.source_label.trim().is_empty() {
                        format!("Remote asset ({url})")
                    } else {
                        source.source_label.clone()
                    };
                    let _ = save_cached_icon(
                        app_cache_dir,
                        &asset,
                        &CachedIconMeta {
                            origin: IconOrigin::OfficialRemote,
                            source_url: Some(url.clone()),
                            source_label: label.clone(),
                            format: format.to_string(),
                            fetched_at: Utc::now(),
                        },
                    );
                    return Ok((asset, IconOrigin::OfficialRemote, label, None));
                }
                Err(err) => {
                    tracing::warn!("Icon download failed for {}: {}", url, err);
                    last_error = Some(err.to_string());
                }
            }
        }
    } else if offline && !candidate_urls.is_empty() {
        last_error = Some("offline mode enabled; skipped remote icon download".to_string());
    }

    // 4. Graceful documented fallback when official asset is unavailable.
    if config.allow_generated_fallback {
        let svg = generate_fallback_svg(app_name, &source.fallback_accent);
        let warning = match last_error {
            Some(err) => format!(
                "Official icon could not be fetched ({err}); using clearly marked unofficial generated fallback icon."
            ),
            None => "No official icon URL configured; using clearly marked unofficial generated fallback icon.".to_string(),
        };
        return Ok((
            RawIconAsset::Svg(svg.into_bytes()),
            IconOrigin::GeneratedFallback,
            "Unofficial SitePier Generated Fallback Icon".to_string(),
            Some(warning),
        ));
    }

    Err(SitePierError::IconDownloadFailed {
        url: candidate_urls
            .first()
            .cloned()
            .unwrap_or_else(|| "<none>".to_string()),
        reason: last_error.unwrap_or_else(|| "no icon source available".to_string()),
    })
}

fn load_cached_icon(app_cache_dir: &Path) -> Option<(RawIconAsset, CachedIconMeta)> {
    let meta_path = app_cache_dir.join("meta.toml");
    let raw_meta = fs::read_to_string(&meta_path).ok()?;
    let meta: CachedIconMeta = toml::from_str(&raw_meta).ok()?;

    match meta.format.as_str() {
        "svg" => {
            let bytes = fs::read(app_cache_dir.join("source.svg")).ok()?;
            validate_svg_bytes(&bytes).ok()?;
            verify_svg_parseable(&bytes).ok()?;
            Some((RawIconAsset::Svg(bytes), meta))
        }
        "png" => {
            let bytes = fs::read(app_cache_dir.join("source.png")).ok()?;
            if is_valid_png_bytes(&bytes) {
                Some((RawIconAsset::Png(bytes), meta))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn save_cached_icon(
    app_cache_dir: &Path,
    asset: &RawIconAsset,
    meta: &CachedIconMeta,
) -> Result<()> {
    match asset {
        RawIconAsset::Svg(bytes) => atomic_write(&app_cache_dir.join("source.svg"), bytes)?,
        RawIconAsset::Png(bytes) => atomic_write(&app_cache_dir.join("source.png"), bytes)?,
    }
    let meta_str =
        toml::to_string_pretty(meta).map_err(|e| SitePierError::Config(e.to_string()))?;
    atomic_write(&app_cache_dir.join("meta.toml"), meta_str.as_bytes())
}

fn download_and_validate_icon(url: &str, timeout_secs: u64) -> Result<RawIconAsset> {
    let validated = validate_url(url)?;
    let agent = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(timeout_secs.min(10)))
        .timeout(Duration::from_secs(timeout_secs))
        .user_agent(concat!(
            "SitePier/",
            env!("CARGO_PKG_VERSION"),
            " (Linux Desktop Web App Manager)"
        ))
        .build();

    let response =
        agent
            .get(validated.as_str())
            .call()
            .map_err(|e| SitePierError::IconDownloadFailed {
                url: url.to_string(),
                reason: e.to_string(),
            })?;

    let mut bytes = Vec::new();
    response
        .into_reader()
        .take((MAX_PNG_BYTES + 1) as u64)
        .read_to_end(&mut bytes)
        .map_err(|e| SitePierError::IconDownloadFailed {
            url: url.to_string(),
            reason: format!("failed reading response body: {e}"),
        })?;

    if bytes.len() > MAX_PNG_BYTES {
        return Err(SitePierError::IconDownloadFailed {
            url: url.to_string(),
            reason: format!("downloaded icon exceeds maximum size of {MAX_PNG_BYTES} bytes"),
        });
    }

    if is_valid_png_bytes(&bytes) {
        return Ok(RawIconAsset::Png(bytes));
    }

    validate_svg_bytes(&bytes)?;
    verify_svg_parseable(&bytes)?;
    Ok(RawIconAsset::Svg(bytes))
}

/// Ensure an SVG parses cleanly with `usvg` before accepting or caching it.
pub fn verify_svg_parseable(svg_bytes: &[u8]) -> Result<()> {
    let opt = resvg::usvg::Options::default();
    resvg::usvg::Tree::from_data(svg_bytes, &opt)
        .map_err(|e| SitePierError::InvalidSvg(format!("SVG parser rejected document: {e}")))?;
    Ok(())
}

/// Convert a validated SVG into a square RGBA PNG of `size x size` pixels.
///
/// Uses built-in pure-Rust `resvg` by default (zero external runtime dependencies), with optional
/// support for system utilities (`rsvg-convert`, `magick`, `inkscape`) if explicitly configured.
pub fn convert_svg_to_png(
    svg_bytes: &[u8],
    size: u32,
    preferred_converter: &str,
) -> Result<(Vec<u8>, String)> {
    validate_svg_bytes(svg_bytes)?;

    match preferred_converter.trim().to_ascii_lowercase().as_str() {
        "rsvg-convert" => {
            if let Ok(png) = convert_with_rsvg_convert(svg_bytes, size) {
                return Ok((png, "rsvg-convert".to_string()));
            }
            tracing::warn!("rsvg-convert unavailable or failed; falling back to built-in resvg");
            let png = convert_with_resvg(svg_bytes, size)?;
            Ok((png, "builtin-resvg (fallback)".to_string()))
        }
        "magick" | "imagemagick" => {
            if let Ok(png) = convert_with_magick(svg_bytes, size) {
                return Ok((png, "imagemagick".to_string()));
            }
            tracing::warn!("ImageMagick unavailable or failed; falling back to built-in resvg");
            let png = convert_with_resvg(svg_bytes, size)?;
            Ok((png, "builtin-resvg (fallback)".to_string()))
        }
        "inkscape" => {
            if let Ok(png) = convert_with_inkscape(svg_bytes, size) {
                return Ok((png, "inkscape".to_string()));
            }
            tracing::warn!("Inkscape unavailable or failed; falling back to built-in resvg");
            let png = convert_with_resvg(svg_bytes, size)?;
            Ok((png, "builtin-resvg (fallback)".to_string()))
        }
        _ => {
            // "auto" or "builtin": pure Rust resvg first, system rsvg-convert as secondary fallback.
            match convert_with_resvg(svg_bytes, size) {
                Ok(png) => Ok((png, "builtin-resvg".to_string())),
                Err(resvg_err) => {
                    if let Ok(png) = convert_with_rsvg_convert(svg_bytes, size) {
                        return Ok((png, "rsvg-convert (fallback)".to_string()));
                    }
                    Err(resvg_err)
                }
            }
        }
    }
}

/// Pure-Rust SVG -> PNG rasterization via `resvg` + `tiny-skia`.
pub fn convert_with_resvg(svg_bytes: &[u8], size: u32) -> Result<Vec<u8>> {
    let opt = resvg::usvg::Options::default();
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opt)
        .map_err(|e| SitePierError::IconConversionFailed(format!("usvg parse error: {e}")))?;

    let mut pixmap = resvg::tiny_skia::Pixmap::new(size, size).ok_or_else(|| {
        SitePierError::IconConversionFailed(format!("invalid target icon dimension {size}"))
    })?;

    let svg_size = tree.size();
    if svg_size.width() <= 0.0 || svg_size.height() <= 0.0 {
        return Err(SitePierError::IconConversionFailed(
            "SVG has zero width or height".to_string(),
        ));
    }

    // Fit aspect ratio cleanly centered inside the target square canvas.
    let scale = (size as f32 / svg_size.width()).min(size as f32 / svg_size.height());
    let scaled_w = svg_size.width() * scale;
    let scaled_h = svg_size.height() * scale;
    let tx = (size as f32 - scaled_w) * 0.5;
    let ty = (size as f32 - scaled_h) * 0.5;

    let transform = resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty);
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    pixmap
        .encode_png()
        .map_err(|e| SitePierError::IconConversionFailed(format!("PNG encode failed: {e}")))
}

fn convert_with_rsvg_convert(svg_bytes: &[u8], size: u32) -> Result<Vec<u8>> {
    let bin = find_in_path("rsvg-convert").ok_or_else(|| {
        SitePierError::IconConversionFailed("rsvg-convert not found in PATH".to_string())
    })?;

    let mut child = Command::new(bin)
        .args([
            "--width",
            &size.to_string(),
            "--height",
            &size.to_string(),
            "--keep-aspect-ratio",
            "--format",
            "png",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| SitePierError::IconConversionFailed(e.to_string()))?;

    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(svg_bytes)
            .map_err(|e| SitePierError::IconConversionFailed(e.to_string()))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| SitePierError::IconConversionFailed(e.to_string()))?;

    if !output.status.success() || !is_valid_png_bytes(&output.stdout) {
        return Err(SitePierError::IconConversionFailed(format!(
            "rsvg-convert failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output.stdout)
}

fn convert_with_magick(svg_bytes: &[u8], size: u32) -> Result<Vec<u8>> {
    let bin = find_in_path("magick")
        .or_else(|| find_in_path("convert"))
        .ok_or_else(|| {
            SitePierError::IconConversionFailed("ImageMagick not found in PATH".to_string())
        })?;

    let mut child = Command::new(bin)
        .args([
            "-background",
            "none",
            "svg:-",
            "-resize",
            &format!("{size}x{size}"),
            "png:-",
        ])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| SitePierError::IconConversionFailed(e.to_string()))?;

    if let Some(mut stdin) = child.stdin.take() {
        use std::io::Write;
        stdin
            .write_all(svg_bytes)
            .map_err(|e| SitePierError::IconConversionFailed(e.to_string()))?;
    }

    let output = child
        .wait_with_output()
        .map_err(|e| SitePierError::IconConversionFailed(e.to_string()))?;

    if !output.status.success() || !is_valid_png_bytes(&output.stdout) {
        return Err(SitePierError::IconConversionFailed(format!(
            "ImageMagick failed: {}",
            String::from_utf8_lossy(&output.stderr)
        )));
    }
    Ok(output.stdout)
}

fn convert_with_inkscape(svg_bytes: &[u8], size: u32) -> Result<Vec<u8>> {
    let bin = find_in_path("inkscape").ok_or_else(|| {
        SitePierError::IconConversionFailed("inkscape not found in PATH".to_string())
    })?;
    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_svg = std::env::temp_dir().join(format!("sitepier-{pid}-{nanos}.svg"));
    let tmp_png = std::env::temp_dir().join(format!("sitepier-{pid}-{nanos}.png"));
    fs::write(&tmp_svg, svg_bytes)
        .map_err(|e| SitePierError::IconConversionFailed(e.to_string()))?;

    let status = Command::new(bin)
        .args([
            tmp_svg.to_string_lossy().as_ref(),
            "--export-type=png",
            &format!("--export-filename={}", tmp_png.display()),
            &format!("--export-width={size}"),
            &format!("--export-height={size}"),
        ])
        .output();

    let _ = fs::remove_file(&tmp_svg);
    let png = fs::read(&tmp_png).ok();
    let _ = fs::remove_file(&tmp_png);

    match (status, png) {
        (Ok(out), Some(bytes)) if out.status.success() && is_valid_png_bytes(&bytes) => Ok(bytes),
        _ => Err(SitePierError::IconConversionFailed(
            "inkscape conversion failed".to_string(),
        )),
    }
}

/// Generate a deterministic, clean Material-style unofficial fallback SVG icon (no fonts required
/// — uses pure vector geometry so `resvg` renders it identically even on headless/minimal systems).
pub fn generate_fallback_svg(app_name: &str, accent_hex: &str) -> String {
    let accent = sanitize_hex_color(accent_hex);
    let hash: u32 = app_name.bytes().fold(0x811c9dc5u32, |acc, b| {
        acc.wrapping_mul(16777619) ^ (b as u32)
    });
    let ring_opacity = 0.18 + ((hash % 15) as f32 * 0.01);

    // Pure geometric globe + web window emblem (renders identically without system fonts).
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 256 256" width="256" height="256">
  <defs>
    <linearGradient id="bg" x1="0%" y1="0%" x2="100%" y2="100%">
      <stop offset="0%" stop-color="{accent}"/>
      <stop offset="100%" stop-color="#1E2433"/>
    </linearGradient>
  </defs>
  <rect x="12" y="12" width="232" height="232" rx="52" fill="url(#bg)"/>
  <circle cx="128" cy="128" r="78" fill="none" stroke="#FFFFFF" stroke-opacity="{ring_opacity:.2}" stroke-width="10"/>
  <circle cx="128" cy="128" r="56" fill="none" stroke="#FFFFFF" stroke-width="10"/>
  <ellipse cx="128" cy="128" rx="28" ry="56" fill="none" stroke="#FFFFFF" stroke-width="8"/>
  <line x1="72" y1="128" x2="184" y2="128" stroke="#FFFFFF" stroke-width="8"/>
  <line x1="82" y1="98" x2="174" y2="98" stroke="#FFFFFF" stroke-width="6" stroke-opacity="0.85"/>
  <line x1="82" y1="158" x2="174" y2="158" stroke="#FFFFFF" stroke-width="6" stroke-opacity="0.85"/>
</svg>
"##
    )
}

fn sanitize_hex_color(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() == 7
        && trimmed.starts_with('#')
        && trimmed[1..].chars().all(|c| c.is_ascii_hexdigit())
    {
        trimmed.to_string()
    } else {
        "#3F51B5".to_string()
    }
}
