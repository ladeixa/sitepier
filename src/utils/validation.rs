use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Component, Path, PathBuf};
use url::Url;

use crate::errors::{Result, SitePierError};

/// Maximum SVG file size accepted (2 MiB).
pub const MAX_SVG_BYTES: usize = 2 * 1024 * 1024;
/// Maximum PNG / raster image file size accepted (4 MiB).
pub const MAX_PNG_BYTES: usize = 4 * 1024 * 1024;
/// Maximum number of XML elements allowed in an SVG document to prevent DoS.
pub const MAX_SVG_ELEMENTS: usize = 10_000;
/// Maximum XML nesting depth allowed in an SVG document.
pub const MAX_SVG_DEPTH: usize = 128;

/// Validate and normalize a web application URL.
///
/// Only `http` and `https` schemes are allowed by default.
pub fn validate_url(raw: &str) -> Result<Url> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(SitePierError::InvalidUrl {
            url: raw.to_string(),
            reason: "URL cannot be empty".to_string(),
        });
    }

    if trimmed.chars().any(|c| c.is_control()) {
        return Err(SitePierError::InvalidUrl {
            url: raw.to_string(),
            reason: "URL contains control characters".to_string(),
        });
    }

    let parsed = Url::parse(trimmed).map_err(|e| SitePierError::InvalidUrl {
        url: raw.to_string(),
        reason: e.to_string(),
    })?;

    match parsed.scheme() {
        "http" | "https" => {}
        other => {
            return Err(SitePierError::InvalidUrl {
                url: raw.to_string(),
                reason: format!("unsupported scheme '{other}' (only http and https are allowed)"),
            });
        }
    }

    if parsed.host_str().map(|h| h.is_empty()).unwrap_or(true) {
        return Err(SitePierError::InvalidUrl {
            url: raw.to_string(),
            reason: "URL must include a valid host".to_string(),
        });
    }

    Ok(parsed)
}

/// Validate an application ID so it is safe for filenames, desktop IDs, and directory names.
pub fn validate_app_id(id: &str) -> Result<()> {
    if id.is_empty() {
        return Err(SitePierError::InvalidAppId {
            id: id.to_string(),
            reason: "ID cannot be empty".to_string(),
        });
    }
    if id.len() > 64 {
        return Err(SitePierError::InvalidAppId {
            id: id.to_string(),
            reason: "ID must be at most 64 characters".to_string(),
        });
    }
    if id.starts_with('-') || id.ends_with('-') {
        return Err(SitePierError::InvalidAppId {
            id: id.to_string(),
            reason: "ID cannot start or end with a hyphen".to_string(),
        });
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
    {
        return Err(SitePierError::InvalidAppId {
            id: id.to_string(),
            reason: "ID may only contain lowercase ASCII letters, digits, and hyphens".to_string(),
        });
    }
    Ok(())
}

/// Generate a safe, normalized application ID slug from a human-readable name.
pub fn slugify_app_id(name: &str) -> String {
    let mut out = String::new();
    let mut last_dash = false;
    for c in name.trim().chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash && !out.is_empty() {
            out.push('-');
            last_dash = true;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    if out.len() > 64 {
        out.truncate(64);
        while out.ends_with('-') {
            out.pop();
        }
    }
    out
}

/// Validate a human-readable application name.
pub fn validate_app_name(name: &str) -> Result<String> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(SitePierError::InvalidAppName(
            "application name cannot be empty".to_string(),
        ));
    }
    if trimmed.len() > 100 {
        return Err(SitePierError::InvalidAppName(
            "application name is too long (max 100 characters)".to_string(),
        ));
    }
    if trimmed.chars().any(|c| c.is_control()) {
        return Err(SitePierError::InvalidAppName(
            "application name cannot contain control characters".to_string(),
        ));
    }
    Ok(trimmed.to_string())
}

/// Ensure that `candidate` is strictly contained within `base_dir` and has no path traversal components.
pub fn ensure_within_dir(base_dir: &Path, candidate: &Path) -> Result<PathBuf> {
    for comp in candidate.components() {
        if matches!(comp, Component::ParentDir) {
            return Err(SitePierError::UnsafePath(candidate.to_path_buf()));
        }
    }

    let base_canon = if base_dir.exists() {
        base_dir
            .canonicalize()
            .unwrap_or_else(|_| base_dir.to_path_buf())
    } else {
        base_dir.to_path_buf()
    };

    let cand_resolved = if candidate.exists() {
        candidate
            .canonicalize()
            .unwrap_or_else(|_| candidate.to_path_buf())
    } else if let Some(parent) = candidate.parent() {
        if parent.exists() {
            let p_canon = parent
                .canonicalize()
                .unwrap_or_else(|_| parent.to_path_buf());
            match candidate.file_name() {
                Some(name) => p_canon.join(name),
                None => p_canon,
            }
        } else {
            candidate.to_path_buf()
        }
    } else {
        candidate.to_path_buf()
    };

    if !cand_resolved.starts_with(&base_canon) {
        return Err(SitePierError::UnsafePath(candidate.to_path_buf()));
    }

    Ok(cand_resolved)
}

/// Validate that raw bytes represent a well-formed, safe SVG document.
///
/// Rejects oversized or overly complex files, non-SVG documents, embedded `<script>` tags,
/// any inline `on*=` event handlers, `javascript:` URIs, `<foreignObject>` elements,
/// external XML entity declarations (XXE), and external/filesystem resource references.
pub fn validate_svg_bytes(bytes: &[u8]) -> Result<()> {
    if bytes.is_empty() {
        return Err(SitePierError::InvalidSvg("empty SVG data".to_string()));
    }
    if bytes.len() > MAX_SVG_BYTES {
        return Err(SitePierError::InvalidSvg(format!(
            "SVG exceeds maximum size of {MAX_SVG_BYTES} bytes"
        )));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| SitePierError::InvalidSvg("SVG is not valid UTF-8".to_string()))?;
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);

    let lower = text.to_ascii_lowercase();
    if !lower.contains("<svg") || !lower.contains("</svg>") {
        return Err(SitePierError::InvalidSvg(
            "document does not contain a complete <svg>...</svg> root".to_string(),
        ));
    }

    let forbidden = ["<script", "javascript:", "<foreignobject", "@import"];
    for needle in forbidden {
        if lower.contains(needle) {
            return Err(SitePierError::InvalidSvg(format!(
                "SVG contains forbidden active/unsafe construct '{needle}'"
            )));
        }
    }

    // Reject any inline XML/DOM event handler attribute (e.g. onload=, onclick=, onerror=, onbegin=).
    if contains_inline_event_handler(&lower) {
        return Err(SitePierError::InvalidSvg(
            "SVG contains forbidden inline event handler attribute (on*=)".to_string(),
        ));
    }

    // Reject external XML entity declarations (XXE) while permitting benign Adobe Illustrator
    // internal namespace entities (e.g. `<!ENTITY ns_svg "http://www.w3.org/2000/svg">`) and
    // standard `<!DOCTYPE svg PUBLIC ...>` headers.
    let mut rest = lower.as_str();
    while let Some(idx) = rest.find("<!entity") {
        let after = &rest[idx..];
        let decl = after.split('>').next().unwrap_or(after);
        if decl.contains(" system ") || decl.contains(" public ") || decl.contains("file://") {
            return Err(SitePierError::InvalidSvg(
                "SVG contains forbidden external XML entity declaration".to_string(),
            ));
        }
        rest = &after["<!entity".len()..];
    }

    // Reject external or filesystem resource references in href / xlink:href / CSS url(...).
    // Standard XML namespace attributes (`xmlns="..."`, `xmlns:xlink="..."`) are unaffected.
    check_no_external_svg_refs(&lower)?;

    // Enforce element count and nesting depth complexity limits.
    check_svg_complexity(&lower)?;

    Ok(())
}

fn contains_inline_event_handler(lower: &str) -> bool {
    let bytes = lower.as_bytes();
    let mut i = 0;
    while i + 4 < bytes.len() {
        if (bytes[i].is_ascii_whitespace() || bytes[i] == b'<')
            && bytes.get(i + 1) == Some(&b'o')
            && bytes.get(i + 2) == Some(&b'n')
        {
            let mut j = i + 3;
            let start = j;
            while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                j += 1;
            }
            if j > start + 1 {
                while j < bytes.len() && bytes[j].is_ascii_whitespace() {
                    j += 1;
                }
                if bytes.get(j) == Some(&b'=') {
                    return true;
                }
            }
        }
        i += 1;
    }
    false
}

fn check_no_external_svg_refs(lower: &str) -> Result<()> {
    // Check `href=` and `xlink:href=` values (only internal `#fragment` references are allowed).
    let mut rest = lower;
    while let Some(idx) = rest.find("href") {
        let before_ok = idx == 0 || {
            let b = rest.as_bytes()[idx - 1];
            b.is_ascii_whitespace() || b == b':'
        };
        let after = &rest[idx + 4..];
        if before_ok {
            let trimmed = after.trim_start();
            if let Some(val_part) = trimmed.strip_prefix('=') {
                let val_part = val_part.trim_start();
                let quote = val_part.chars().next();
                if let Some(q @ ('"' | '\'')) = quote {
                    if let Some(val) = val_part[1..].split(q).next() {
                        let v = val.trim();
                        if !v.is_empty() && !v.starts_with('#') {
                            return Err(SitePierError::InvalidSvg(format!(
                                "SVG contains forbidden external or filesystem reference '{v}'"
                            )));
                        }
                    }
                }
            }
        }
        rest = after;
    }

    // Check CSS `url(...)` values (only internal `url(#...)` references are allowed).
    let mut css_rest = lower;
    while let Some(idx) = css_rest.find("url(") {
        let after = &css_rest[idx + 4..];
        if let Some(inner) = after.split(')').next() {
            let cleaned = inner.trim().trim_matches(|c| c == '"' || c == '\'').trim();
            if !cleaned.is_empty() && !cleaned.starts_with('#') {
                return Err(SitePierError::InvalidSvg(format!(
                    "SVG CSS url() contains forbidden external reference '{cleaned}'"
                )));
            }
        }
        css_rest = after;
    }

    Ok(())
}

fn check_svg_complexity(lower: &str) -> Result<()> {
    let mut elements = 0usize;
    let mut depth = 0usize;
    let mut i = 0;
    let bytes = lower.as_bytes();
    while i < bytes.len() {
        if bytes[i] == b'<' {
            if bytes.get(i + 1) == Some(&b'!') || bytes.get(i + 1) == Some(&b'?') {
                // Skip comments, DOCTYPE, CDATA, XML declarations.
                if lower[i..].starts_with("<!--") {
                    if let Some(end) = lower[i + 4..].find("-->") {
                        i += 4 + end + 3;
                        continue;
                    }
                }
                i += 1;
                continue;
            }
            if bytes.get(i + 1) == Some(&b'/') {
                depth = depth.saturating_sub(1);
                i += 2;
                continue;
            }
            elements += 1;
            if elements > MAX_SVG_ELEMENTS {
                return Err(SitePierError::InvalidSvg(format!(
                    "SVG exceeds maximum element complexity limit ({MAX_SVG_ELEMENTS} elements)"
                )));
            }
            // Locate closing '>' of this opening tag to check self-closing `/>`.
            if let Some(rel_end) = lower[i + 1..].find('>') {
                let tag_body = &lower[i + 1..i + 1 + rel_end];
                if !tag_body.trim_end().ends_with('/') {
                    depth += 1;
                    if depth > MAX_SVG_DEPTH {
                        return Err(SitePierError::InvalidSvg(format!(
                            "SVG exceeds maximum nesting depth ({MAX_SVG_DEPTH})"
                        )));
                    }
                }
                i += 1 + rel_end + 1;
                continue;
            }
        }
        i += 1;
    }
    Ok(())
}

/// Check if bytes start with the standard PNG magic signature and fit within size limits.
pub fn is_valid_png_bytes(bytes: &[u8]) -> bool {
    const PNG_MAGIC: &[u8; 8] = b"\x89PNG\r\n\x1a\n";
    bytes.len() >= 24 && bytes.len() <= MAX_PNG_BYTES && bytes.starts_with(PNG_MAGIC)
}

/// Atomically write data to `path` by writing to a sibling temporary file, flushing, and renaming.
pub fn atomic_write(path: &Path, content: &[u8]) -> Result<()> {
    let parent = path
        .parent()
        .ok_or_else(|| SitePierError::UnsafePath(path.to_path_buf()))?;
    fs::create_dir_all(parent).map_err(|source| SitePierError::Io {
        path: parent.to_path_buf(),
        source,
    })?;

    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| SitePierError::UnsafePath(path.to_path_buf()))?;

    let pid = std::process::id();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp_path = parent.join(format!(".{file_name}.sitepier-tmp-{pid}-{nanos}"));

    let write_res = (|| -> std::io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&tmp_path)?;
        f.write_all(content)?;
        f.sync_all()?;
        Ok(())
    })();

    if let Err(source) = write_res {
        let _ = fs::remove_file(&tmp_path);
        return Err(SitePierError::Io {
            path: tmp_path,
            source,
        });
    }

    if let Err(source) = fs::rename(&tmp_path, path) {
        let _ = fs::remove_file(&tmp_path);
        return Err(SitePierError::Io {
            path: path.to_path_buf(),
            source,
        });
    }

    Ok(())
}
