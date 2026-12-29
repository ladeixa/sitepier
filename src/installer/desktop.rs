use std::fs;
use std::path::Path;

use crate::browser::launch::LaunchCommand;
use crate::errors::{Result, SitePierError};

/// Marker key written into every desktop entry created by SitePier for ownership verification.
pub const SITEPIER_MANAGED_KEY: &str = "X-SitePier-Managed=true";

/// Secondary marker written into hidden (`NoDisplay=true`) window-class binding desktop entries.
pub const SITEPIER_WINDOW_CLASS_ALIAS_KEY: &str = "X-SitePier-WindowClassAlias=true";

/// Structured parameters for generating a freedesktop.org Desktop Entry (`.desktop`) file.
#[derive(Debug, Clone)]
pub struct DesktopEntrySpec {
    pub app_id: String,
    pub name: String,
    pub comment: String,
    pub url: String,
    pub browser_id: String,
    pub exec: LaunchCommand,
    pub icon_path: String,
    pub categories: Vec<String>,
    pub wm_class: String,
    /// If true, sets `NoDisplay=true` and `X-SitePier-WindowClassAlias=true` so the entry
    /// binds a runtime window class (e.g. `chrome-<host>__-Default`) to the app's icon without
    /// duplicating the visible launcher entry.
    pub no_display_alias: bool,
}

/// Generate a valid freedesktop.org Desktop Entry file string.
pub fn render_desktop_entry(spec: &DesktopEntrySpec) -> Result<String> {
    if spec.name.trim().is_empty() {
        return Err(SitePierError::DesktopEntryError(
            "Name field cannot be empty".to_string(),
        ));
    }
    if spec.exec.program.trim().is_empty() {
        return Err(SitePierError::DesktopEntryError(
            "Exec executable cannot be empty".to_string(),
        ));
    }

    let exec_line = format_exec_field(&spec.exec)?;
    let categories = normalize_categories(&spec.categories);

    let mut out = String::new();
    out.push_str("[Desktop Entry]\n");
    out.push_str("Version=1.0\n");
    out.push_str("Type=Application\n");
    out.push_str(&format!("Name={}\n", escape_string_value(&spec.name)));
    if !spec.comment.trim().is_empty() {
        out.push_str(&format!(
            "Comment={}\n",
            escape_string_value(spec.comment.trim())
        ));
    }
    out.push_str(&format!("Exec={exec_line}\n"));
    out.push_str(&format!("Icon={}\n", escape_string_value(&spec.icon_path)));
    out.push_str("Terminal=false\n");
    if spec.no_display_alias {
        out.push_str("NoDisplay=true\n");
    }
    out.push_str(&format!("Categories={categories}\n"));
    out.push_str("StartupNotify=true\n");
    if !spec.wm_class.trim().is_empty() {
        out.push_str(&format!(
            "StartupWMClass={}\n",
            escape_string_value(&spec.wm_class)
        ));
    }
    out.push_str(&format!("{SITEPIER_MANAGED_KEY}\n"));
    if spec.no_display_alias {
        out.push_str(&format!("{SITEPIER_WINDOW_CLASS_ALIAS_KEY}\n"));
    }
    out.push_str(&format!(
        "X-SitePier-AppId={}\n",
        escape_string_value(&spec.app_id)
    ));
    out.push_str(&format!(
        "X-SitePier-URL={}\n",
        escape_string_value(&spec.url)
    ));
    out.push_str(&format!(
        "X-SitePier-Browser={}\n",
        escape_string_value(&spec.browser_id)
    ));

    Ok(out)
}

/// Escape general Desktop Entry `string` values per freedesktop.org specification:
/// `\s` (leading space), `\n`, `\t`, `\r`, and `\\`.
pub fn escape_string_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for (idx, ch) in value.chars().enumerate() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ' ' if idx == 0 => out.push_str("\\s"),
            other => out.push(other),
        }
    }
    out
}

/// Format an `Exec=` field value strictly following the freedesktop.org Desktop Entry Specification.
///
/// Handles:
/// 1. Field code escaping (`%` -> `%%`) so URLs containing `%20` etc. are not treated as desktop field codes.
/// 2. Argument quoting when reserved characters appear.
/// 3. Inner quoting escapes (`"`, `` ` ``, `$`, `\`) inside quoted arguments.
/// 4. General desktop-entry backslash escaping.
pub fn format_exec_field(cmd: &LaunchCommand) -> Result<String> {
    let argv = cmd.argv();
    if argv.is_empty() {
        return Err(SitePierError::DesktopEntryError(
            "Exec command has no arguments".to_string(),
        ));
    }

    let mut formatted = Vec::with_capacity(argv.len());
    for arg in argv {
        if arg.contains('\0') || arg.contains('\n') || arg.contains('\r') {
            return Err(SitePierError::DesktopEntryError(
                "Exec argument contains forbidden control character".to_string(),
            ));
        }
        formatted.push(escape_exec_arg(&arg));
    }
    Ok(formatted.join(" "))
}

pub fn escape_exec_arg(arg: &str) -> String {
    // First double '%' to prevent desktop field code interpretation (e.g. %u, %f, %20).
    let pct_escaped = arg.replace('%', "%%");

    const RESERVED: &[char] = &[
        ' ', '\t', '\n', '"', '\'', '\\', '>', '<', '~', '|', '&', ';', '$', '*', '?', '#', '(',
        ')', '`', '=',
    ];

    // Note: '=' does not strictly require quoting when not followed by reserved chars,
    // except keeping `--app=https://...` clean when URL has no reserved chars;
    // however quoting whenever any true spec-reserved char appears (like '&', '?', ' ', etc.) is essential.
    let needs_quotes = pct_escaped.is_empty()
        || pct_escaped
            .chars()
            .any(|c| RESERVED.contains(&c) && c != '=');

    let quoted = if needs_quotes {
        let mut inner = String::with_capacity(pct_escaped.len() + 2);
        inner.push('"');
        for ch in pct_escaped.chars() {
            match ch {
                '"' | '`' | '$' | '\\' => {
                    inner.push('\\');
                    inner.push(ch);
                }
                other => inner.push(other),
            }
        }
        inner.push('"');
        inner
    } else {
        pct_escaped
    };

    // Finally apply desktop entry string value escaping for backslashes (spec: Exec value is
    // parsed as string first, then Exec quoting is processed).
    escape_string_value(&quoted)
}

fn normalize_categories(categories: &[String]) -> String {
    let mut cleaned: Vec<String> = categories
        .iter()
        .map(|c| c.trim().replace(';', ""))
        .filter(|c| !c.is_empty())
        .collect();
    if cleaned.is_empty() {
        cleaned.push("Network".to_string());
    }
    let mut joined = cleaned.join(";");
    joined.push(';');
    joined
}

/// Verify that a `.desktop` file on disk is explicitly managed by SitePier before editing/removing.
///
/// Accepts:
/// - Primary managed desktop entries (`sitepier-*.desktop` containing `X-SitePier-Managed=true`)
/// - Managed window-class alias desktop entries (`*.desktop` containing BOTH `X-SitePier-Managed=true`
///   and `X-SitePier-WindowClassAlias=true`).
pub fn verify_sitepier_desktop_ownership(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }
    let file_name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default();
    if !file_name.ends_with(".desktop") {
        return Err(SitePierError::UnownedFile(path.to_path_buf()));
    }
    let contents = fs::read_to_string(path).map_err(|source| SitePierError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    let is_managed = contents
        .lines()
        .any(|line| line.trim() == SITEPIER_MANAGED_KEY);
    if !is_managed {
        return Err(SitePierError::UnownedFile(path.to_path_buf()));
    }
    let is_primary = file_name.starts_with("sitepier-");
    let is_alias = contents
        .lines()
        .any(|line| line.trim() == SITEPIER_WINDOW_CLASS_ALIAS_KEY);
    if !is_primary && !is_alias {
        return Err(SitePierError::UnownedFile(path.to_path_buf()));
    }
    Ok(())
}
