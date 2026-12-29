# Changelog

All notable changes to **SitePier** will be documented in this file.

The format is based on [Keep a Changelog](https://keepachangelog.com/en/1.1.0/),
and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.1.0] - 2026-12-29

### Added
- Interactive Material-inspired Ratatui TUI with responsive wide and compact layouts, 4 built-in themes, TOML color overrides, non-blocking background worker, and panic-safe terminal restoration.
- Predefined web application catalog: YouTube, YouTube Music, WhatsApp, Microsoft Outlook, and Monkeytype, plus extensible drop-in TOML catalogs (`~/.config/sitepier/catalog.d/*.toml`) and custom website creation.
- Multi-strategy intelligent search & alias engine with exact name, exact alias, prefix, substring, Damerau-Levenshtein typo/fuzzy matching, keyword matching, and persistent user custom aliases (`~/.config/sitepier/aliases.toml`).
- Official SVG icon downloader with strict SVG validation, local caching, pure-Rust `resvg` multi-size PNG conversion (`64`, `128`, `256`), optional system converter backends (`rsvg-convert`, ImageMagick, Inkscape), and clearly marked unofficial generated fallback when offline.
- Cross-distro browser detection and capability probing for Chromium, Google Chrome, Brave, Microsoft Edge, Vivaldi, Firefox, and LibreWolf (native `PATH` binaries and Flatpak).
- Freedesktop.org Desktop Entry generator with spec-compliant `Exec` quoting/escaping, `StartupWMClass`, transactional install rollback, and strict ownership verification (`X-SitePier-Managed=true`) on safe removal.
- Full CLI parity: `search`, `install`, `launch`, `remove` (single and `--all`), `list`, `add`, `alias`, and `doctor`.
- Automated unit & integration test suite and GitHub Actions CI workflow.
- Conservative, idempotent one-time legacy data migration for users upgrading from pre-release `webforge` builds.
