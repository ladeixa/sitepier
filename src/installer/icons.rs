use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

use base64::Engine;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::browser::detect::find_in_path;
use crate::catalog::IconSource;
use crate::config::IconConfig;
use crate::errors::{Result, SitePierError};
use crate::installer::IconOrigin;
use crate::utils::validation::{
    atomic_write, is_valid_png_bytes, validate_svg_bytes, validate_url, MAX_PNG_BYTES,
    MAX_SVG_BYTES,
};

/// Default predictable visible color injected when an SVG uses `currentColor` without defining
/// an explicit root `color` property (prevents monochrome icons from rendering black-on-dark
/// or invisible).
pub const DEFAULT_SVG_CURRENT_COLOR: &str = "#D8E2F0";

const MAX_RASTER_DIMENSION: u32 = 8192;

/// Classified user-supplied icon input in deterministic resolution priority order:
/// 1. Raw inline SVG markup
/// 2. SVG data URI (`data:image/svg+xml,...` or `data:image/svg+xml;base64,...`)
/// 3. Raster image data URI (`data:image/png|jpeg|webp;base64,...`)
/// 4. HTTP / HTTPS URL
/// 5. Existing local filesystem path
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResolvedIconInput {
    Empty,
    InlineSvg(String),
    SvgDataUri { raw: String, decoded_svg: Vec<u8> },
    RasterDataUri { mime: String, bytes: Vec<u8> },
    RemoteUrl(Url),
    LocalFile(PathBuf),
}

/// Live validation summary and optional compact terminal silhouette preview for TUI forms.
#[derive(Debug, Clone)]
pub struct IconInputPreview {
    pub summary: String,
    pub preview_rows: Vec<String>,
}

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

/// Classify a user-entered icon source string according to the strict resolution priority:
/// 1. Raw inline SVG markup (optional XML declaration / comments + `<svg ...>`)
/// 2. SVG data URI (`data:image/svg+xml,...` or `;base64,...`)
/// 3. Base64 / raster image data URI (`data:image/png|jpeg|webp,...`)
/// 4. HTTP / HTTPS URL
/// 5. Local file path (never attempted for markup or URIs)
pub fn classify_icon_source(raw: &str) -> Result<ResolvedIconInput> {
    let trimmed = raw
        .trim()
        .strip_prefix('\u{feff}')
        .unwrap_or(raw.trim())
        .trim();
    if trimmed.is_empty() {
        return Ok(ResolvedIconInput::Empty);
    }

    // 1. Raw inline SVG markup (must never be treated as a filesystem path).
    if looks_like_inline_svg(trimmed) {
        let bytes = trimmed.as_bytes();
        validate_svg_bytes(bytes)?;
        let normalized = normalize_svg_current_color(bytes);
        verify_svg_parseable(&normalized)?;
        return Ok(ResolvedIconInput::InlineSvg(trimmed.to_string()));
    }

    // Reject obvious non-SVG XML/HTML markup cleanly instead of hitting the filesystem.
    if trimmed.starts_with('<') && trimmed.contains('>') {
        return Err(SitePierError::InvalidSvg(
            "markup input does not contain a valid <svg>...</svg> element".to_string(),
        ));
    }

    // 2 & 3. Data URI (`data:...`).
    if trimmed.len() >= 5 && trimmed[..5].eq_ignore_ascii_case("data:") {
        return parse_icon_data_uri(trimmed);
    }

    // 4. HTTP / HTTPS URL.
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("http://") || lower.starts_with("https://") {
        let url = validate_url(trimmed)?;
        return Ok(ResolvedIconInput::RemoteUrl(url));
    }

    // Reject unsupported URI schemes cleanly instead of treating them as file paths.
    if let Some(scheme_end) = trimmed.find("://") {
        let scheme = &trimmed[..scheme_end];
        if !scheme.is_empty()
            && scheme
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        {
            return Err(SitePierError::InvalidIconSource(format!(
                "unsupported URI scheme '{scheme}://' (use https://, data:image/..., inline <svg>, or a local file path)"
            )));
        }
    }
    if lower.starts_with("javascript:") || lower.starts_with("file:") {
        return Err(SitePierError::InvalidIconSource(
            "unsupported URI scheme (use https://, data:image/..., inline <svg>, or a local file path)"
                .to_string(),
        ));
    }

    // Reject multiline arbitrary text that isn't SVG or data URI.
    if trimmed.contains('\n') || trimmed.contains('\r') {
        return Err(SitePierError::InvalidIconSource(
            "multiline input is not valid SVG markup or a valid file path".to_string(),
        ));
    }

    // 5. Local file path (with safe `~/` expansion).
    let path = expand_tilde_path(trimmed);
    Ok(ResolvedIconInput::LocalFile(path))
}

fn looks_like_inline_svg(trimmed: &str) -> bool {
    let lower = trimmed.to_ascii_lowercase();
    if starts_with_svg_tag(&lower) {
        return true;
    }
    if (lower.starts_with("<?xml")
        || lower.starts_with("<!doctype svg")
        || lower.starts_with("<!--"))
        && lower.contains("<svg")
    {
        return true;
    }
    false
}

fn starts_with_svg_tag(lower: &str) -> bool {
    let Some(rest) = lower.strip_prefix("<svg") else {
        return false;
    };
    matches!(
        rest.chars().next(),
        Some(' ' | '\t' | '\n' | '\r' | '>' | '/')
    )
}

fn parse_icon_data_uri(raw: &str) -> Result<ResolvedIconInput> {
    let after_scheme = &raw[5..];
    let Some((meta_part, payload)) = after_scheme.split_once(',') else {
        return Err(SitePierError::InvalidDataUri(
            "data URI is missing the ',' separator before payload".to_string(),
        ));
    };

    let mut segments = meta_part.split(';');
    let mime = segments
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    if mime.is_empty() {
        return Err(SitePierError::InvalidDataUri(
            "data URI must specify an image MIME type (e.g. data:image/svg+xml,...)".to_string(),
        ));
    }

    let mut is_base64 = false;
    for param in segments {
        let p = param.trim().to_ascii_lowercase();
        if p == "base64" {
            is_base64 = true;
        } else if p.is_empty() || p.starts_with("charset=") {
            // Standard optional charset parameter (e.g. charset=utf-8).
        } else {
            return Err(SitePierError::InvalidDataUri(format!(
                "unsupported data URI parameter '{p}'"
            )));
        }
    }

    if payload.trim().is_empty() {
        return Err(SitePierError::InvalidDataUri(
            "data URI payload is empty".to_string(),
        ));
    }

    let decoded_bytes = if is_base64 {
        let compact: String = payload
            .chars()
            .filter(|c| !c.is_ascii_whitespace())
            .collect();
        if compact.len() > (MAX_PNG_BYTES * 4 / 3) + 16 {
            return Err(SitePierError::InvalidDataUri(
                "Base64 data URI exceeds maximum icon size".to_string(),
            ));
        }
        base64::engine::general_purpose::STANDARD
            .decode(&compact)
            .map_err(|e| {
                SitePierError::InvalidDataUri(format!("invalid Base64 encoding in data URI: {e}"))
            })?
    } else {
        let decoded = percent_encoding::percent_decode_str(payload).collect::<Vec<u8>>();
        if decoded.len() > MAX_PNG_BYTES {
            return Err(SitePierError::InvalidDataUri(
                "decoded data URI exceeds maximum icon size".to_string(),
            ));
        }
        decoded
    };

    match mime.as_str() {
        "image/svg+xml" => {
            if decoded_bytes.len() > MAX_SVG_BYTES {
                return Err(SitePierError::InvalidSvg(format!(
                    "decoded SVG data URI exceeds maximum size of {MAX_SVG_BYTES} bytes"
                )));
            }
            validate_svg_bytes(&decoded_bytes)?;
            let normalized = normalize_svg_current_color(&decoded_bytes);
            verify_svg_parseable(&normalized)?;
            Ok(ResolvedIconInput::SvgDataUri {
                raw: raw.to_string(),
                decoded_svg: decoded_bytes,
            })
        }
        "image/png" | "image/jpeg" | "image/jpg" | "image/webp" => {
            // Validate raster bytes immediately so malformed data URIs fail cleanly.
            let _ = decode_raster_to_png(&decoded_bytes, Some(&mime))?;
            Ok(ResolvedIconInput::RasterDataUri {
                mime,
                bytes: decoded_bytes,
            })
        }
        other => Err(SitePierError::UnsupportedImageFormat(format!(
            "unsupported data URI MIME type '{other}' (supported: image/svg+xml, image/png, image/jpeg, image/webp)"
        ))),
    }
}

fn expand_tilde_path(raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(raw)
}

/// Build an [`IconSource`] from raw user input (shared identically between TUI and CLI).
///
/// Validates inline SVG, data URIs, URLs, and local files up front so broken input never
/// overwrites an existing working icon.
pub fn icon_source_from_user_input(raw: &str, existing: Option<&IconSource>) -> Result<IconSource> {
    let resolved = classify_icon_source(raw)?;
    let fallback_accent = existing
        .map(|e| e.fallback_accent.clone())
        .unwrap_or_else(|| "#3F51B5".to_string());

    match resolved {
        ResolvedIconInput::Empty => Ok(IconSource {
            fallback_accent,
            ..IconSource::default()
        }),
        ResolvedIconInput::InlineSvg(svg) => Ok(IconSource {
            primary_url: None,
            fallback_urls: Vec::new(),
            local_path: None,
            inline_source: Some(svg),
            source_label: "Custom inline SVG".to_string(),
            fallback_accent,
        }),
        ResolvedIconInput::SvgDataUri { raw, .. } => Ok(IconSource {
            primary_url: None,
            fallback_urls: Vec::new(),
            local_path: None,
            inline_source: Some(raw),
            source_label: "Custom SVG data URI".to_string(),
            fallback_accent,
        }),
        ResolvedIconInput::RasterDataUri { mime, .. } => Ok(IconSource {
            primary_url: None,
            fallback_urls: Vec::new(),
            local_path: None,
            inline_source: Some(raw.trim().to_string()),
            source_label: format!("Custom {mime} data URI"),
            fallback_accent,
        }),
        ResolvedIconInput::RemoteUrl(url) => {
            let url_str = url.to_string();
            let preserve_existing_meta =
                existing.filter(|e| e.primary_url.as_deref() == Some(url_str.as_str()));
            Ok(IconSource {
                primary_url: Some(url_str.clone()),
                fallback_urls: preserve_existing_meta
                    .map(|e| e.fallback_urls.clone())
                    .unwrap_or_default(),
                local_path: None,
                inline_source: None,
                source_label: preserve_existing_meta
                    .map(|e| e.source_label.clone())
                    .unwrap_or_else(|| format!("Custom remote icon ({url_str})")),
                fallback_accent,
            })
        }
        ResolvedIconInput::LocalFile(path) => {
            // Validate local file readability & format immediately before accepting.
            let (_, fmt_label) = load_local_icon_file(&path)?;
            Ok(IconSource {
                primary_url: None,
                fallback_urls: Vec::new(),
                local_path: Some(path.display().to_string()),
                inline_source: None,
                source_label: format!("Local {fmt_label} ({})", path.display()),
                fallback_accent,
            })
        }
    }
}

/// Validate a user's live icon source string for instant TUI feedback and optional monochrome
/// half-block terminal silhouette preview (uses no network requests).
pub fn inspect_icon_input(raw: &str) -> Result<Option<IconInputPreview>> {
    match classify_icon_source(raw)? {
        ResolvedIconInput::Empty => Ok(None),
        ResolvedIconInput::InlineSvg(svg) => {
            let normalized = normalize_svg_current_color(svg.as_bytes());
            let (w, h, preview_rows) = svg_dimensions_and_preview(&normalized)?;
            Ok(Some(IconInputPreview {
                summary: format!("Inline SVG ({w}x{h}, {} bytes)", svg.len()),
                preview_rows,
            }))
        }
        ResolvedIconInput::SvgDataUri { decoded_svg, .. } => {
            let normalized = normalize_svg_current_color(&decoded_svg);
            let (w, h, preview_rows) = svg_dimensions_and_preview(&normalized)?;
            Ok(Some(IconInputPreview {
                summary: format!("SVG data URI ({w}x{h})"),
                preview_rows,
            }))
        }
        ResolvedIconInput::RasterDataUri { mime, bytes } => {
            let (png_bytes, fmt) = decode_raster_to_png(&bytes, Some(&mime))?;
            let preview_rows = png_silhouette_preview(&png_bytes).unwrap_or_default();
            Ok(Some(IconInputPreview {
                summary: format!("{fmt} data URI ({} bytes)", bytes.len()),
                preview_rows,
            }))
        }
        ResolvedIconInput::RemoteUrl(url) => Ok(Some(IconInputPreview {
            summary: format!(
                "Remote URL ({}) — fetched on save",
                url.host_str().unwrap_or("http")
            ),
            preview_rows: Vec::new(),
        })),
        ResolvedIconInput::LocalFile(path) => {
            let (asset, fmt_label) = load_local_icon_file(&path)?;
            let preview_rows = match asset {
                RawIconAsset::Svg(bytes) => {
                    let norm = normalize_svg_current_color(&bytes);
                    svg_dimensions_and_preview(&norm)
                        .map(|(_, _, rows)| rows)
                        .unwrap_or_default()
                }
                RawIconAsset::Png(bytes) => png_silhouette_preview(&bytes).unwrap_or_default(),
            };
            Ok(Some(IconInputPreview {
                summary: format!("Local {fmt_label} file"),
                preview_rows,
            }))
        }
    }
}

/// Download (or reuse cached / decode inline / read local) icon, validate it, convert to PNG at
/// requested sizes, and write output files into `app_dir` and `hicolor_dir`.
///
/// Validates and renders PNG bytes in memory BEFORE writing to disk so invalid input never
/// overwrites a working existing icon.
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
            // Normalize `currentColor` and rasterize primary PNG BEFORE touching existing files.
            let render_svg = normalize_svg_current_color(&svg_bytes);
            let (primary_bytes, used) =
                convert_svg_to_png(&render_svg, config.preferred_size, &config.converter)?;
            converter_used = used;

            // Pre-render extra sizes before writing.
            let mut extra_rendered = Vec::new();
            for &size in &config.extra_sizes {
                if size == config.preferred_size || !(16..=1024).contains(&size) {
                    continue;
                }
                if let Ok((bytes, _)) = convert_svg_to_png(&render_svg, size, &config.converter) {
                    extra_rendered.push((size, bytes));
                }
            }

            // Store validated SVG in app_dir and hicolor scalable dir.
            let app_svg = app_dir.join("icon.svg");
            atomic_write(&app_svg, &render_svg)?;

            let hicolor_svg = hicolor_dir
                .join("scalable")
                .join("apps")
                .join(format!("sitepier-{app_id}.svg"));
            atomic_write(&hicolor_svg, &render_svg)?;
            original_svg_dest = Some(app_svg);

            atomic_write(&primary_png, &primary_bytes)?;
            let hicolor_primary = hicolor_dir
                .join(format!(
                    "{}x{}",
                    config.preferred_size, config.preferred_size
                ))
                .join("apps")
                .join(format!("sitepier-{app_id}.png"));
            atomic_write(&hicolor_primary, &primary_bytes)?;
            extra_pngs.push((config.preferred_size, hicolor_primary));

            for (size, bytes) in extra_rendered {
                let hicolor_sized = hicolor_dir
                    .join(format!("{size}x{size}"))
                    .join("apps")
                    .join(format!("sitepier-{app_id}.png"));
                atomic_write(&hicolor_sized, &bytes)?;
                extra_pngs.push((size, hicolor_sized));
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
    // 1. User-supplied inline SVG markup or data URI.
    if let Some(inline) = &source.inline_source {
        if !inline.trim().is_empty() {
            return match classify_icon_source(inline)? {
                ResolvedIconInput::InlineSvg(svg) => Ok((
                    RawIconAsset::Svg(svg.into_bytes()),
                    IconOrigin::UserInline,
                    "Custom inline SVG".to_string(),
                    None,
                )),
                ResolvedIconInput::SvgDataUri { decoded_svg, .. } => Ok((
                    RawIconAsset::Svg(decoded_svg),
                    IconOrigin::UserInline,
                    "Custom SVG data URI".to_string(),
                    None,
                )),
                ResolvedIconInput::RasterDataUri { mime, bytes } => {
                    let (png_bytes, fmt) = decode_raster_to_png(&bytes, Some(&mime))?;
                    Ok((
                        RawIconAsset::Png(png_bytes),
                        IconOrigin::UserInline,
                        format!("Custom {fmt} data URI"),
                        None,
                    ))
                }
                _ => Err(SitePierError::InvalidIconSource(
                    "inline_source did not contain SVG markup or a valid image data URI"
                        .to_string(),
                )),
            };
        }
    }

    // 2. User-supplied local icon file (also gracefully handles legacy configs where SVG/data URI
    //    might have been stored in `local_path` by classifying first!).
    if let Some(local) = &source.local_path {
        let local_trimmed = local.trim();
        if !local_trimmed.is_empty() {
            return match classify_icon_source(local_trimmed)? {
                ResolvedIconInput::InlineSvg(svg) => Ok((
                    RawIconAsset::Svg(svg.into_bytes()),
                    IconOrigin::UserInline,
                    "Custom inline SVG".to_string(),
                    None,
                )),
                ResolvedIconInput::SvgDataUri { decoded_svg, .. } => Ok((
                    RawIconAsset::Svg(decoded_svg),
                    IconOrigin::UserInline,
                    "Custom SVG data URI".to_string(),
                    None,
                )),
                ResolvedIconInput::RasterDataUri { mime, bytes } => {
                    let (png_bytes, fmt) = decode_raster_to_png(&bytes, Some(&mime))?;
                    Ok((
                        RawIconAsset::Png(png_bytes),
                        IconOrigin::UserInline,
                        format!("Custom {fmt} data URI"),
                        None,
                    ))
                }
                ResolvedIconInput::LocalFile(path) => {
                    let (asset, fmt_label) = load_local_icon_file(&path)?;
                    Ok((
                        asset,
                        IconOrigin::UserLocal,
                        format!("Local {fmt_label} ({})", path.display()),
                        None,
                    ))
                }
                ResolvedIconInput::RemoteUrl(url) => {
                    let asset =
                        download_and_validate_icon(url.as_str(), config.download_timeout_secs)?;
                    Ok((
                        asset,
                        IconOrigin::OfficialRemote,
                        format!("Remote icon ({url})"),
                        None,
                    ))
                }
                ResolvedIconInput::Empty => Err(SitePierError::InvalidIconSource(
                    "icon source is empty".to_string(),
                )),
            };
        }
    }

    // 3. Check cached official icon first to avoid repeated network downloads.
    if !refresh_cache {
        if let Some((asset, meta)) = load_cached_icon(app_cache_dir) {
            if meta.origin.is_official() {
                return Ok((asset, IconOrigin::OfficialCached, meta.source_label, None));
            }
        }
    }

    // 4. Download from verified official or user-provided remote URLs.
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

    // 5. Graceful documented fallback when official asset is unavailable.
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

fn load_local_icon_file(path: &Path) -> Result<(RawIconAsset, &'static str)> {
    let meta = fs::metadata(path).map_err(|err| {
        let reason = match err.kind() {
            std::io::ErrorKind::NotFound => "file does not exist".to_string(),
            std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
            _ => err.to_string(),
        };
        SitePierError::IconFileError {
            path: path.to_path_buf(),
            reason,
        }
    })?;

    if meta.is_dir() {
        return Err(SitePierError::IconFileError {
            path: path.to_path_buf(),
            reason: "path is a directory, expected an SVG/PNG/JPEG/WebP file".to_string(),
        });
    }
    if meta.len() as usize > MAX_PNG_BYTES {
        return Err(SitePierError::IconFileError {
            path: path.to_path_buf(),
            reason: format!("file exceeds maximum icon size of {MAX_PNG_BYTES} bytes"),
        });
    }

    let bytes = fs::read(path).map_err(|err| SitePierError::IconFileError {
        path: path.to_path_buf(),
        reason: err.to_string(),
    })?;

    classify_icon_bytes(&bytes, None)
}

fn load_cached_icon(app_cache_dir: &Path) -> Option<(RawIconAsset, CachedIconMeta)> {
    let meta_path = app_cache_dir.join("meta.toml");
    let raw_meta = fs::read_to_string(&meta_path).ok()?;
    let meta: CachedIconMeta = toml::from_str(&raw_meta).ok()?;

    match meta.format.as_str() {
        "svg" => {
            let bytes = fs::read(app_cache_dir.join("source.svg")).ok()?;
            validate_svg_bytes(&bytes).ok()?;
            let normalized = normalize_svg_current_color(&bytes);
            verify_svg_parseable(&normalized).ok()?;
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

/// Download and validate a remote HTTP/HTTPS icon supporting SVG, PNG, JPEG, and WebP.
///
/// Inspects both HTTP `Content-Type` header and actual magic bytes/content, handles redirects
/// (up to 5 hops), timeouts, and size caps gracefully.
pub fn download_and_validate_icon_public(
    url: &str,
    timeout_secs: u64,
) -> Result<(Vec<u8>, &'static str)> {
    let asset = download_and_validate_icon(url, timeout_secs)?;
    match asset {
        RawIconAsset::Svg(bytes) => Ok((bytes, "SVG")),
        RawIconAsset::Png(bytes) => Ok((bytes, "PNG")),
    }
}

fn download_and_validate_icon(url: &str, timeout_secs: u64) -> Result<RawIconAsset> {
    let validated = validate_url(url)?;
    let agent = ureq::AgentBuilder::new()
        .redirects(5)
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

    let content_type = response.header("content-type").map(|ct| {
        ct.split(';')
            .next()
            .unwrap_or(ct)
            .trim()
            .to_ascii_lowercase()
    });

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

    let (asset, _) = classify_icon_bytes(&bytes, content_type.as_deref())?;
    Ok(asset)
}

/// Detect and validate actual image bytes (SVG, PNG, JPEG, WebP) from magic bytes and optional MIME hint.
fn classify_icon_bytes(
    bytes: &[u8],
    content_type_hint: Option<&str>,
) -> Result<(RawIconAsset, &'static str)> {
    if bytes.is_empty() {
        return Err(SitePierError::UnsupportedImageFormat(
            "icon data is empty".to_string(),
        ));
    }

    // 1. Raster formats by magic signature (PNG, JPEG, WebP).
    if is_valid_png_bytes(bytes) || is_jpeg_bytes(bytes) || is_webp_bytes(bytes) {
        let (png_bytes, fmt) = decode_raster_to_png(bytes, content_type_hint)?;
        return Ok((RawIconAsset::Png(png_bytes), fmt));
    }

    // 2. SVG markup (either via content-type hint or `<svg` content detection).
    let maybe_text = std::str::from_utf8(bytes)
        .ok()
        .map(|s| s.trim().strip_prefix('\u{feff}').unwrap_or(s.trim()).trim());
    let is_svg_mime = content_type_hint
        .map(|ct| ct == "image/svg+xml" || ct == "text/xml" || ct == "application/xml")
        .unwrap_or(false);

    if let Some(text) = maybe_text {
        if looks_like_inline_svg(text)
            || (is_svg_mime && text.to_ascii_lowercase().contains("<svg"))
        {
            validate_svg_bytes(bytes)?;
            let normalized = normalize_svg_current_color(bytes);
            verify_svg_parseable(&normalized)?;
            return Ok((RawIconAsset::Svg(bytes.to_vec()), "SVG"));
        }
    }

    if is_svg_mime {
        // Explicit SVG MIME but invalid content: surface exact SVG validation error.
        validate_svg_bytes(bytes)?;
    }

    let detail = match content_type_hint {
        Some(ct) if !ct.is_empty() => format!(
            "unsupported content type '{ct}' or unrecognized image data (supported: SVG, PNG, JPEG, WebP)"
        ),
        _ => "unrecognized or unsupported image format (supported: SVG, PNG, JPEG, WebP)".to_string(),
    };
    Err(SitePierError::UnsupportedImageFormat(detail))
}

fn is_jpeg_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 4 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF
}

fn is_webp_bytes(bytes: &[u8]) -> bool {
    bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP"
}

/// Validate and normalize PNG, JPEG, or WebP bytes into a valid PNG byte stream.
pub fn decode_raster_to_png(
    bytes: &[u8],
    mime_hint: Option<&str>,
) -> Result<(Vec<u8>, &'static str)> {
    if bytes.len() > MAX_PNG_BYTES {
        return Err(SitePierError::UnsupportedImageFormat(format!(
            "image exceeds maximum size of {MAX_PNG_BYTES} bytes"
        )));
    }

    if is_valid_png_bytes(bytes) {
        let decoder = png::Decoder::new(Cursor::new(bytes));
        let reader = decoder.read_info().map_err(|e| {
            SitePierError::UnsupportedImageFormat(format!("invalid or corrupt PNG image: {e}"))
        })?;
        let info = reader.info();
        if info.width == 0
            || info.height == 0
            || info.width > MAX_RASTER_DIMENSION
            || info.height > MAX_RASTER_DIMENSION
        {
            return Err(SitePierError::UnsupportedImageFormat(format!(
                "PNG dimensions {}x{} are out of allowed bounds",
                info.width, info.height
            )));
        }
        return Ok((bytes.to_vec(), "PNG"));
    }

    if is_jpeg_bytes(bytes) {
        let mut decoder = zune_jpeg::JpegDecoder::new(bytes);
        decoder.decode_headers().map_err(|e| {
            SitePierError::UnsupportedImageFormat(format!("invalid JPEG header: {e:?}"))
        })?;
        let (w, h) = decoder.dimensions().ok_or_else(|| {
            SitePierError::UnsupportedImageFormat("missing JPEG dimensions".to_string())
        })?;
        if w == 0 || h == 0 || w as u32 > MAX_RASTER_DIMENSION || h as u32 > MAX_RASTER_DIMENSION {
            return Err(SitePierError::UnsupportedImageFormat(format!(
                "JPEG dimensions {w}x{h} are out of allowed bounds"
            )));
        }
        let pixels = decoder.decode().map_err(|e| {
            SitePierError::UnsupportedImageFormat(format!("JPEG decode failed: {e:?}"))
        })?;
        let color_type = match decoder.get_output_colorspace() {
            Some(zune_jpeg::zune_core::colorspace::ColorSpace::Luma) => png::ColorType::Grayscale,
            Some(zune_jpeg::zune_core::colorspace::ColorSpace::RGBA) => png::ColorType::Rgba,
            _ => png::ColorType::Rgb,
        };
        let encoded = encode_raw_to_png(w as u32, h as u32, color_type, &pixels)?;
        return Ok((encoded, "JPEG"));
    }

    if is_webp_bytes(bytes) {
        let mut decoder = image_webp::WebPDecoder::new(Cursor::new(bytes)).map_err(|e| {
            SitePierError::UnsupportedImageFormat(format!("invalid WebP image: {e:?}"))
        })?;
        let (w, h) = decoder.dimensions();
        if w == 0 || h == 0 || w > MAX_RASTER_DIMENSION || h > MAX_RASTER_DIMENSION {
            return Err(SitePierError::UnsupportedImageFormat(format!(
                "WebP dimensions {w}x{h} are out of allowed bounds"
            )));
        }
        let has_alpha = decoder.has_alpha();
        let buf_len = decoder.output_buffer_size().ok_or_else(|| {
            SitePierError::UnsupportedImageFormat("WebP image too large to decode".to_string())
        })?;
        if buf_len > 64 * 1024 * 1024 {
            return Err(SitePierError::UnsupportedImageFormat(
                "decoded WebP bitmap exceeds safety limit".to_string(),
            ));
        }
        let mut pixels = vec![0u8; buf_len];
        decoder.read_image(&mut pixels).map_err(|e| {
            SitePierError::UnsupportedImageFormat(format!("WebP decode failed: {e:?}"))
        })?;
        let color_type = if has_alpha {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        };
        let encoded = encode_raw_to_png(w, h, color_type, &pixels)?;
        return Ok((encoded, "WebP"));
    }

    let hint = mime_hint.unwrap_or("unknown");
    Err(SitePierError::UnsupportedImageFormat(format!(
        "unsupported image format '{hint}' (supported: SVG, PNG, JPEG, WebP)"
    )))
}

fn encode_raw_to_png(
    width: u32,
    height: u32,
    color_type: png::ColorType,
    pixels: &[u8],
) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color_type);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().map_err(|e| {
            SitePierError::IconConversionFailed(format!("PNG header encode failed: {e}"))
        })?;
        writer.write_image_data(pixels).map_err(|e| {
            SitePierError::IconConversionFailed(format!("PNG pixel encode failed: {e}"))
        })?;
    }
    Ok(out)
}

/// Normalize SVGs that use `currentColor` without specifying a root `color` attribute so
/// `resvg` renders them with a predictable, visible color (`DEFAULT_SVG_CURRENT_COLOR`)
/// instead of defaulting to black-on-dark or disappearing.
pub fn normalize_svg_current_color(svg_bytes: &[u8]) -> Vec<u8> {
    let Ok(text) = std::str::from_utf8(svg_bytes) else {
        return svg_bytes.to_vec();
    };
    let lower = text.to_ascii_lowercase();
    if !lower.contains("currentcolor") {
        return svg_bytes.to_vec();
    }

    // Locate the opening `<svg ...>` tag.
    let Some(svg_start) = lower.find("<svg") else {
        return svg_bytes.to_vec();
    };
    let Some(rel_end) = text[svg_start..].find('>') else {
        return svg_bytes.to_vec();
    };
    let tag_end = svg_start + rel_end;
    let open_tag_lower = &lower[svg_start..tag_end];

    // Preserve any author-specified `color="..."` or inline `style="...color:..."`.
    let has_root_color = open_tag_lower.contains(" color=")
        || open_tag_lower.contains("\tcolor=")
        || open_tag_lower.contains("\ncolor=")
        || open_tag_lower.contains("color:");
    if has_root_color {
        return svg_bytes.to_vec();
    }

    let insert_pos = if text[svg_start..tag_end].trim_end().ends_with('/') {
        tag_end - 1
    } else {
        tag_end
    };

    let mut out = String::with_capacity(text.len() + 24);
    out.push_str(&text[..insert_pos]);
    out.push_str(&format!(" color=\"{DEFAULT_SVG_CURRENT_COLOR}\""));
    out.push_str(&text[insert_pos..]);
    out.into_bytes()
}

/// Build hardened `usvg::Options` that block external filesystem/network image resolution.
fn hardened_usvg_options() -> resvg::usvg::Options<'static> {
    // Explicitly disable string href resolution so `<image xlink:href="/etc/...">` can never
    // read local files even if it somehow bypassed validation.
    resvg::usvg::Options {
        image_href_resolver: resvg::usvg::ImageHrefResolver {
            resolve_data: resvg::usvg::ImageHrefResolver::default_data_resolver(),
            resolve_string: Box::new(|_, _| None),
        },
        ..Default::default()
    }
}

/// Ensure an SVG parses cleanly with `usvg` before accepting or caching it.
pub fn verify_svg_parseable(svg_bytes: &[u8]) -> Result<()> {
    let opt = hardened_usvg_options();
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opt)
        .map_err(|e| SitePierError::InvalidSvg(format!("SVG parser rejected document: {e}")))?;
    let sz = tree.size();
    if sz.width() <= 0.0 || sz.height() <= 0.0 {
        return Err(SitePierError::InvalidSvg(
            "SVG has zero width or height".to_string(),
        ));
    }
    Ok(())
}

/// Render an SVG at small preview resolution (12x8 pixels -> 4 rows of 12 half-block chars)
/// and return `(width, height, preview_lines)`.
fn svg_dimensions_and_preview(svg_bytes: &[u8]) -> Result<(u32, u32, Vec<String>)> {
    let opt = hardened_usvg_options();
    let tree = resvg::usvg::Tree::from_data(svg_bytes, &opt)
        .map_err(|e| SitePierError::InvalidSvg(format!("SVG parser rejected document: {e}")))?;
    let sz = tree.size();
    let (w, h) = (sz.width().round() as u32, sz.height().round() as u32);
    if w == 0 || h == 0 {
        return Err(SitePierError::InvalidSvg(
            "SVG has zero width or height".to_string(),
        ));
    }

    let pw = 12u32;
    let ph = 8u32;
    let mut pixmap = resvg::tiny_skia::Pixmap::new(pw, ph)
        .ok_or_else(|| SitePierError::IconConversionFailed("preview pixmap error".to_string()))?;
    let scale = (pw as f32 / sz.width()).min(ph as f32 / sz.height());
    let tx = (pw as f32 - sz.width() * scale) * 0.5;
    let ty = (ph as f32 - sz.height() * scale) * 0.5;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale).post_translate(tx, ty),
        &mut pixmap.as_mut(),
    );

    let rows = rgba_to_halfblock_rows(pixmap.data(), pw, ph);
    Ok((w, h, rows))
}

fn png_silhouette_preview(png_bytes: &[u8]) -> Option<Vec<String>> {
    let mut decoder = png::Decoder::new(Cursor::new(png_bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let info = reader.info();
    let (w, h) = (info.width, info.height);
    if w == 0 || h == 0 || w > MAX_RASTER_DIMENSION || h > MAX_RASTER_DIMENSION {
        return None;
    }
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let out_info = reader.next_frame(&mut buf).ok()?;
    let data = &buf[..out_info.buffer_size()];

    let pw = 12u32;
    let ph = 8u32;
    let mut sampled = vec![0u8; (pw * ph * 4) as usize];
    let channels = match out_info.color_type {
        png::ColorType::Rgba => 4,
        png::ColorType::Rgb => 3,
        png::ColorType::GrayscaleAlpha => 2,
        png::ColorType::Grayscale => 1,
        _ => return None,
    };

    for py in 0..ph {
        let sy = ((py as u64 * h as u64) / ph as u64).min((h - 1) as u64) as usize;
        for px in 0..pw {
            let sx = ((px as u64 * w as u64) / pw as u64).min((w - 1) as u64) as usize;
            let src_idx = (sy * w as usize + sx) * channels;
            let dst_idx = ((py * pw + px) * 4) as usize;
            let (r, g, b, a) = match channels {
                4 => (
                    data[src_idx],
                    data[src_idx + 1],
                    data[src_idx + 2],
                    data[src_idx + 3],
                ),
                3 => (data[src_idx], data[src_idx + 1], data[src_idx + 2], 255),
                2 => (
                    data[src_idx],
                    data[src_idx],
                    data[src_idx],
                    data[src_idx + 1],
                ),
                _ => (data[src_idx], data[src_idx], data[src_idx], 255),
            };
            sampled[dst_idx] = r;
            sampled[dst_idx + 1] = g;
            sampled[dst_idx + 2] = b;
            sampled[dst_idx + 3] = a;
        }
    }

    Some(rgba_to_halfblock_rows(&sampled, pw, ph))
}

fn rgba_to_halfblock_rows(rgba: &[u8], w: u32, h: u32) -> Vec<String> {
    let mut rows = Vec::new();
    let is_filled = |x: u32, y: u32| -> bool {
        let idx = ((y * w + x) * 4) as usize;
        let a = rgba.get(idx + 3).copied().unwrap_or(0);
        a >= 64
    };
    let mut y = 0;
    while y + 1 < h {
        let mut line = String::with_capacity(w as usize);
        for x in 0..w {
            let top = is_filled(x, y);
            let bot = is_filled(x, y + 1);
            line.push(match (top, bot) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        rows.push(line);
        y += 2;
    }
    rows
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
    let normalized = normalize_svg_current_color(svg_bytes);

    match preferred_converter.trim().to_ascii_lowercase().as_str() {
        "rsvg-convert" => {
            if let Ok(png) = convert_with_rsvg_convert(&normalized, size) {
                return Ok((png, "rsvg-convert".to_string()));
            }
            tracing::warn!("rsvg-convert unavailable or failed; falling back to built-in resvg");
            let png = convert_with_resvg(&normalized, size)?;
            Ok((png, "builtin-resvg (fallback)".to_string()))
        }
        "magick" | "imagemagick" => {
            if let Ok(png) = convert_with_magick(&normalized, size) {
                return Ok((png, "imagemagick".to_string()));
            }
            tracing::warn!("ImageMagick unavailable or failed; falling back to built-in resvg");
            let png = convert_with_resvg(&normalized, size)?;
            Ok((png, "builtin-resvg (fallback)".to_string()))
        }
        "inkscape" => {
            if let Ok(png) = convert_with_inkscape(&normalized, size) {
                return Ok((png, "inkscape".to_string()));
            }
            tracing::warn!("Inkscape unavailable or failed; falling back to built-in resvg");
            let png = convert_with_resvg(&normalized, size)?;
            Ok((png, "builtin-resvg (fallback)".to_string()))
        }
        _ => {
            // "auto" or "builtin": pure Rust resvg first, system rsvg-convert as secondary fallback.
            match convert_with_resvg(&normalized, size) {
                Ok(png) => Ok((png, "builtin-resvg".to_string())),
                Err(resvg_err) => {
                    if let Ok(png) = convert_with_rsvg_convert(&normalized, size) {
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
    let opt = hardened_usvg_options();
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
