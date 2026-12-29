# Contributing to SitePier

Thank you for your interest in contributing to **SitePier**!

## Guiding Principles

1. **Cross-distro portability**: Never hardcode distribution paths, package managers (`pacman`, `apt`, `dnf`), shells, or desktop environments. Use XDG Base Directory and freedesktop.org specifications.
2. **Safety & security**: Never use shell command interpolation with user input; always pass argv arrays. Validate URLs and SVGs, verify file ownership before deletion, and never modify or delete user browser profiles.
3. **Official branding**: Predefined catalog entries must reference verified official brand assets or official project repositories—never random icon aggregator sites.
4. **Lightweight dependencies**: Avoid adding heavy runtimes or native C dependencies unless strictly justified.

## Adding New Predefined Web Apps

You do not need to modify Rust code to add personal or community catalogs! Drop a TOML file in `~/.config/sitepier/catalog.d/`:

```toml
[[apps]]
id = "github"
name = "GitHub"
url = "https://github.com"
description = "Code hosting and collaboration platform."
aliases = ["gh", "github", "githb"]
keywords = ["git", "code", "dev"]
categories = ["Development", "Network"]

[apps.icon]
primary_url = "https://..."
source_label = "Official GitHub Brand Asset"
fallback_accent = "#24292F"
```

To propose a new built-in application in `src/catalog/predefined.rs`, please ensure:
- The URL is canonical HTTPS.
- The icon URL is a verified official SVG/brand asset.
- Reasonable abbreviations and common typo aliases are included.

## Development Workflow

```sh
# Format check
cargo fmt --check

# Lint (warnings denied)
cargo clippy --all-targets --all-features -- -D warnings

# Run unit & integration tests
cargo test

# Verify release build
cargo build --release
```

## Pull Requests

- Keep commits focused and descriptive.
- Include tests for new search logic, desktop entry rules, validation, or installer behavior.
- Ensure CI passes cleanly before requesting review.
