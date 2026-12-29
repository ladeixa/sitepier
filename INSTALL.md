# Installing SitePier

SitePier is designed to install cleanly into user-local directories on any Linux distribution without root privileges or distribution-specific package managers.

## Prerequisites

- A Linux desktop environment or window manager supporting freedesktop.org `.desktop` entries (KDE Plasma, GNOME, Hyprland, Sway, XFCE, Cinnamon, etc.).
- At least one supported web browser installed (`chromium`, `google-chrome`, `brave`, `microsoft-edge`, `vivaldi`, `firefox`, or `librewolf`, either native or Flatpak).
- For building from source: Rust `1.78+` and Cargo.

> **No system C libraries required**: SitePier uses pure-Rust `resvg` for SVG-to-PNG icon conversion and pure-Rust `rustls` (via `ureq`) for HTTPS downloads. You do **not** need `librsvg`, `openssl-dev`, `pkg-config`, or `ImageMagick` installed to build or run SitePier.

---

## Method 1: Build from Source with Cargo (Recommended)

```sh
git clone https://github.com/ladeixa/sitepier.git
cd sitepier
cargo install --path . --locked
sitepier desktop install
```

Verify installation:

```sh
sitepier --version
sitepier doctor
```

Ensure `~/.cargo/bin` is in your `PATH`.

---

## Method 2: User-Local Install Script

A portable POSIX `sh` script is included for building and installing to `~/.local/bin/sitepier`:

```sh
./scripts/install.sh
```

To customize the install prefix:

```sh
PREFIX="$HOME/.local" ./scripts/install.sh
```

Ensure `~/.local/bin` is in your `PATH`.

---

## Method 3: Prebuilt Release Binaries

When GitHub Releases are published:

```sh
# Example for x86_64 Linux:
tar -xzf sitepier-v0.1.0-x86_64-unknown-linux-gnu.tar.gz
install -Dm755 sitepier "$HOME/.local/bin/sitepier"
```

---

## Architecture Compatibility (`x86_64` & `aarch64`)

| Target | Status | Notes |
|---|---|---|
| `x86_64-unknown-linux-gnu` | **Supported & Verified** | Primary target; built and tested in CI |
| `aarch64-unknown-linux-gnu` | **Compatible (Pure-Rust stack)** | All core crates (`ratatui`, `crossterm`, `resvg`, `ureq`/`rustls`, `clap`, `toml`) support `aarch64-unknown-linux-gnu` without native C dependencies. Cross-compilation can be run with `cross build --release --target aarch64-unknown-linux-gnu` or natively on ARM64 Linux (`cargo build --release`). CI includes an `aarch64` compilation check job. |

---

## Upgrading from Pre-Release Builds

If you tested an earlier pre-release `webforge` build, SitePier automatically performs a conservative, one-time migration on first launch:
- Existing configuration, custom aliases, custom websites, drop-in catalogs, and cached icons are copied into SitePier's XDG directories without overwriting any existing SitePier files.
- Verified pre-release managed `.desktop` entries are migrated to `sitepier-*.desktop` entries (unrelated desktop files and browser profiles are never touched).
- Original legacy config/data/cache directories are preserved intact for recoverability and are not re-migrated on subsequent runs.

## Uninstallation

Remove all desktop applications managed by SitePier first (this will **never** touch unrelated `.desktop` files or shared browser profiles):

```sh
sitepier remove --all
sitepier desktop remove
```

Then remove the binary:

```sh
# If installed with cargo install:
cargo uninstall sitepier

# If installed with scripts/install.sh or manual binary install:
rm -f "$HOME/.local/bin/sitepier"
```

Optionally delete SitePier's configuration, registry, and icon cache:

```sh
rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/sitepier" \
       "${XDG_DATA_HOME:-$HOME/.local/share}/sitepier" \
       "${XDG_CACHE_HOME:-$HOME/.cache}/sitepier"
```
