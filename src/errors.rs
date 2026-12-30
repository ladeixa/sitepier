use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum SitePierError {
    #[error("Invalid URL '{url}': {reason}")]
    InvalidUrl { url: String, reason: String },

    #[error("Invalid application identifier '{id}': {reason}")]
    InvalidAppId { id: String, reason: String },

    #[error("Invalid application name: {0}")]
    InvalidAppName(String),

    #[error("Path traversal or unsafe path detected: {0}")]
    UnsafePath(PathBuf),

    #[error("Application '{0}' not found")]
    AppNotFound(String),

    #[error("Application '{0}' is already installed")]
    AlreadyInstalled(String),

    #[error("Application '{0}' is not installed")]
    NotInstalled(String),

    #[error("No supported web browser detected on this system")]
    NoBrowserDetected,

    #[error("Selected browser '{0}' is not available on this system")]
    BrowserNotAvailable(String),

    #[error("Icon download failed for '{url}': {reason}")]
    IconDownloadFailed { url: String, reason: String },

    #[error("Invalid or unsafe SVG content: {0}")]
    InvalidSvg(String),

    #[error("Invalid icon data URI: {0}")]
    InvalidDataUri(String),

    #[error("Unsupported icon image format: {0}")]
    UnsupportedImageFormat(String),

    #[error("Icon file '{path}' cannot be loaded: {reason}")]
    IconFileError { path: PathBuf, reason: String },

    #[error("Invalid icon source: {0}")]
    InvalidIconSource(String),

    #[error("SVG to PNG conversion failed: {0}")]
    IconConversionFailed(String),

    #[error("Desktop entry validation failed: {0}")]
    DesktopEntryError(String),

    #[error("Refusing to modify or delete file not owned by SitePier: {0}")]
    UnownedFile(PathBuf),

    #[error("Configuration error: {0}")]
    Config(String),

    #[error("XDG directory resolution failed: {0}")]
    XdgError(String),

    #[error("I/O error at {path}: {source}")]
    Io {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
}

pub type Result<T> = std::result::Result<T, SitePierError>;
