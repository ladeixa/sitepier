# SitePier

**Cross-distribution, interactive Linux TUI Web App Manager written in Rust.**

SitePier turns websites into genuine, native-feeling Linux desktop applications—complete with freedesktop.org `.desktop` launchers, verified official brand icons automatically converted from SVG to PNG, intelligent alias & typo-tolerant search, automatic browser capability detection, and safe user-local management—all without Electron, bundled browser engines, or root privileges.

```text
+------------------------------------------------------------------------------+
| SITEPIER v0.1.0  •  Browser: Google Chrome  •  2 installed                   |
+------------------------------------------------------------------------------+
| Search: / yutbe music   (1 match)                                            |
+---------------------------------------------+--------------------------------+
| AVAILABLE APPLICATIONS (1)                  | APPLICATION DETAILS            |
| ▸ YouTube Music     [Available] [alias]     | YouTube Music   AVAILABLE      |
|   + Add Custom Website...                   | https://music.youtube.com      |
|                                             |                                |
| INSTALLED APPLICATIONS (2)                  | Stream music, albums, and      |
|   YouTube           Google Chrome  Official | playlists on YouTube Music.    |
|   WhatsApp          Google Chrome  Official |                                |
|                                             | Browser: Google Chrome         |
|                                             |   (Native standalone --app)    |
|                                             | Aliases: ytm, ytmusic, ...     |
+---------------------------------------------+--------------------------------+
| / Search  Enter Details  i Install  l Launch  d Remove  a Add  ? Help  q Quit|
+------------------------------------------------------------------------------+
```

---

## Features

- **Interactive Material-Inspired TUI** built with Ratatui + Crossterm:
  - Responsive wide two-column dashboard with live inspector and compact narrow-terminal layout.
  - Non-blocking background installation & icon fetching (UI never freezes during network/conversion).
  - Clean terminal restoration on normal exit, `Ctrl+C`, or panic.
  - Terminal-native theming (`Color::Reset` + ANSI palette slots) that preserves terminal transparency and automatically follows live dynamic terminal palettes (e.g., Kitty + Material You / End4Dots) without restarting. Four terminal-native modes (`terminal`, `terminal-material`, `terminal-minimal`, `terminal-contrast`) plus optional ANSI slot overrides.
- **Intelligent Search & Alias Engine**:
  - Case-insensitive, punctuation- and whitespace-normalized matching.
  - Multi-tier ranking: exact canonical name > exact alias > prefix > substring > Damerau-Levenshtein fuzzy typo match > keyword match.
  - Out-of-the-box support for abbreviations and misspellings (`yt`, `ytm`, `yuotube`, `yutbe music`, `whatapp`, `outlok`, `monkeytyep`, and novel typos).
  - Persistent custom user aliases (`~/.config/sitepier/aliases.toml`) that are never overwritten by updates.
- **Predefined + Extensible Catalog**:
  - Ships with **YouTube**, **YouTube Music**, **WhatsApp**, **Microsoft Outlook**, and **Monkeytype**.
  - Add custom websites via TUI or CLI with strict HTTP/HTTPS URL validation, custom aliases, custom icons, and per-app browser overrides.
  - Extend predefined catalogs without modifying source code by dropping TOML files into `~/.config/sitepier/catalog.d/`.
- **Official Application Icons & Zero-Dependency Conversion**:
  - Automatically downloads verified official SVG brand assets, validates SVG structure and blocks active content (`<script>`, event handlers, `javascript:`, `<foreignObject>`), caches originals locally, and converts to multi-resolution PNGs (`64x64`, `128x128`, `256x256`) using built-in pure-Rust `resvg` (with optional `rsvg-convert`, ImageMagick, or Inkscape backends).
  - When offline or an upstream asset is unavailable, generates a clean vector fallback and explicitly marks it as unofficial.
- **Genuine Freedesktop.org Desktop Integration**:
  - Creates spec-compliant `.desktop` entries with safe `Exec` quoting/escaping (`%` -> `%%`, zero shell interpolation), `StartupWMClass`, and hicolor icons under XDG user directories (`~/.local/share/applications`, `~/.local/share/icons/hicolor`, `~/.local/share/sitepier`).
  - Transactional installation with rollback on partial failure and strict ownership checks (`X-SitePier-Managed=true`) on removal.
- **Cross-Browser Detection & Capability Probing**:
  - Automatically detects Chromium, Google Chrome, Brave, Microsoft Edge, Vivaldi, Firefox, and LibreWolf (native `PATH` binaries and Flatpak installations).
  - Probes browser capabilities rather than blindly passing incompatible flags.
- **Full CLI Parity**:
  - Reuses the exact same core service as the TUI for scripting and quick terminal workflows (`search`, `install`, `launch`, `remove`, `list`, `add`, `alias`, `doctor`).

---

## Supported Linux Distributions & Desktop Environments

SitePier is distribution-agnostic, uses only standard XDG Base Directory and freedesktop.org interfaces, requires **no root privileges**, and has **no runtime C library dependencies** for TLS or SVG-to-PNG conversion.

**Tested / Compatible Distributions:**
Arch Linux, CachyOS, EndeavourOS, Fedora, Ubuntu, Debian, Linux Mint, openSUSE, NixOS, Pop!_OS, and other mainstream Linux distributions.

**Compatible Desktop Environments & Launchers:**
KDE Plasma, GNOME, Hyprland (rofi/wofi/fuzzel/walker), Sway, XFCE, Cinnamon, MATE, LXQt, and any freedesktop-compliant launcher.

---

## Requirements

- **Runtime**:
  - Any supported Linux web browser installed (Chromium, Google Chrome, Brave, Microsoft Edge, Vivaldi, Firefox, or LibreWolf).
  - Any standard terminal emulator (`kitty`, `foot`, `Alacritty`, `Konsole`, `GNOME Terminal`, `WezTerm`, `tmux`, etc.).
  - *No external icon converter required* (pure-Rust `resvg` is built in; `rsvg-convert`, `magick`, or `inkscape` are optional).
  - *Optional desktop cache helpers*: `update-desktop-database` and `gtk-update-icon-cache` are used opportunistically if installed.
- **Building from source**:
  - Rust toolchain (`rustc` + `cargo` 1.78 or newer).

---

## Installation

See [INSTALL.md](INSTALL.md) for detailed instructions, prebuilt binary downloads, and `aarch64` status.

### 1. Build from Source with Cargo

```sh
git clone https://github.com/ladeixa/sitepier.git
cd sitepier
cargo install --path . --locked
sitepier desktop install
```

`sitepier desktop install` registers SitePier's own `.desktop` launcher (`~/.local/share/applications/sitepier.desktop`) and icon, launching SitePier in a dedicated terminal window (`kitty --class=sitepier ...` on Kitty, or your detected terminal) so desktop bars and compositors match the running window to SitePier's icon.

Ensure `~/.cargo/bin` is in your `PATH`.

### 2. Local User Install Script

```sh
./scripts/install.sh
```

This builds the optimized release binary, installs it to `~/.local/bin/sitepier`, and automatically installs SitePier's own desktop entry and icon (no root required).

### 3. Prebuilt Release Binaries

Once tagged releases are published on GitHub Releases, download the archive for your architecture (e.g. `sitepier-v0.1.0-x86_64-unknown-linux-gnu.tar.gz`), extract `sitepier`, and place it in `~/.local/bin/`.

> Note: Distribution packages (AUR, COPR, Nixpkgs, Flatpak, etc.) are not yet published.

---

## Usage

### Interactive TUI

```sh
sitepier
```

### CLI Commands

```sh
# Search with aliases or typos
sitepier search yt
sitepier search ytm
sitepier search yuotube
sitepier search "yutbe music"
sitepier search whatapp
sitepier search outlok

# Install a web application
sitepier install yt
sitepier install ytm --browser chromium
sitepier install outlook --reinstall --refresh-icon

# Launch an installed application
sitepier launch yt

# List installed (or --all catalog) applications
sitepier list
sitepier list --all

# Add a custom website (interactive prompts or flags)
sitepier add
sitepier add --name "GitHub" --url "https://github.com" --aliases "gh,git" --install

# Manage persistent custom aliases
sitepier alias list yt
sitepier alias add yt videos
sitepier alias edit yt videos mytube
sitepier alias remove yt mytube

# Safely remove one or all SitePier-managed apps
sitepier remove yt
sitepier remove --all

# Manage SitePier's own desktop launcher & dedicated window class (`sitepier`)
sitepier desktop install
sitepier desktop status
sitepier desktop remove

# Check system compatibility, browsers, converters, and installed app health
sitepier doctor
```

---

## Keyboard Shortcuts (TUI)

| Key | Context | Action |
|---|---|---|
| `/` | Dashboard | Focus live search bar |
| `↑` / `↓` (or `j` / `k`) | Lists / Modals | Navigate items |
| `Tab` | Dashboard / Forms / Settings | Switch pane, next field, or switch tab |
| `Enter` | Dashboard | Open Application Details (or Add Custom Website) |
| `i` | Dashboard / Details | Install or reinstall selected application (opens browser picker) |
| `l` | Dashboard / Details | Launch selected installed application |
| `d` | Dashboard / Details | Safely remove selected installed application (with confirmation) |
| `a` | Dashboard | Add a custom website |
| `e` | Dashboard / Details | Edit selected application metadata, icon, or browser |
| `m` | Dashboard / Details | Manage custom search aliases |
| `s` | Dashboard | Open Settings, Theme Switcher, and System Doctor |
| `?` | Dashboard | Open Help overlay |
| `Esc` | Any | Go back / cancel modal / clear active search |
| `q` / `Ctrl+C` | Dashboard | Exit SitePier and restore terminal cleanly |

All primary dashboard shortcuts are configurable in `config.toml`.

---

## Configuration

SitePier follows the XDG Base Directory Specification:

- Config: `${XDG_CONFIG_HOME:-~/.config}/sitepier/config.toml`
- Custom aliases: `${XDG_CONFIG_HOME:-~/.config}/sitepier/aliases.toml`
- Custom apps: `${XDG_CONFIG_HOME:-~/.config}/sitepier/custom_apps.toml`
- Drop-in catalogs: `${XDG_CONFIG_HOME:-~/.config}/sitepier/catalog.d/*.toml`
- Installed registry & app data: `${XDG_DATA_HOME:-~/.local/share}/sitepier/`
- Desktop entries: `${XDG_DATA_HOME:-~/.local/share}/applications/sitepier-*.desktop`
- Cached icons: `${XDG_CACHE_HOME:-~/.cache}/sitepier/icons/`

Unknown keys and user comments in `config.toml` are preserved automatically whenever SitePier updates settings. See [examples/config.toml](examples/config.toml) for a complete reference.

---

## Browser Compatibility

| Browser | Detection | App Mode Support | Notes |
|---|---|---|---|
| **Chromium** | `chromium`, `chromium-browser`, Flatpak | Native `--app=<URL>` | Full chromeless standalone app window + `--class` WM matching |
| **Google Chrome** | `google-chrome-stable`, `google-chrome`, Flatpak | Native `--app=<URL>` | Full chromeless standalone app window + `--class` WM matching |
| **Brave** | `brave`, `brave-browser`, Flatpak | Native `--app=<URL>` | Full chromeless standalone app window + `--class` WM matching |
| **Microsoft Edge** | `microsoft-edge-stable`, `microsoft-edge`, Flatpak | Native `--app=<URL>` | Full chromeless standalone app window + `--class` WM matching |
| **Vivaldi** | `vivaldi-stable`, `vivaldi`, Flatpak | Native `--app=<URL>` | Full chromeless standalone app window + `--class` WM matching |
| **Firefox** | `firefox`, `firefox-esr`, Flatpak | Probed (`--ssb` if available, else `--new-window`) | Modern Firefox builds removed native `--ssb`; SitePier probes `--help` and falls back to `--new-window` with a clear notice |
| **LibreWolf** | `librewolf`, Flatpak | Probed (`--ssb` if available, else `--new-window`) | Same capability probing and `--new-window` fallback as Firefox |

SitePier never installs browsers automatically and never modifies or deletes your shared browser profiles. Opt-in isolated profiles for Chromium-based apps can be enabled in Settings (`use_isolated_profiles = true`) and are stored strictly inside `~/.local/share/sitepier/apps/<id>/profile`.

---

## Architecture

```text
src/
├── main.rs            # Entrypoint, logging, CLI vs TUI dispatch
├── lib.rs             # Crate library exports
├── app.rs             # Shared SitePierApp service (used by both TUI and CLI)
├── cli.rs             # Clap subcommands & output formatting
├── config.rs          # TOML configuration with unknown-key preservation
├── errors.rs          # Typed error hierarchy (thiserror)
├── catalog/           # Predefined apps, drop-in catalog.d loader, custom apps
├── search/            # Multi-strategy search engine, Damerau-Levenshtein fuzzy matcher, alias store
├── browser/           # Cross-distro browser detection, capability probing, safe argv builder
├── installer/         # Desktop Entry generator/escaper, SVG/PNG icon pipeline, transactional manager
├── tui/               # Material-inspired Ratatui interface, themes, non-blocking worker, panic hook
└── utils/             # XDG path resolver, URL/SVG/path-traversal validation, atomic file writes
```

---

## Troubleshooting

- **App does not immediately appear in your desktop launcher**:
  Run `sitepier doctor` to verify `~/.local/share/applications` and check if `update-desktop-database` is present. Some launchers cache desktop entries for a few seconds or until reopened.
- **Icon shows "Unofficial generated fallback"**:
  This happens if you installed while offline or the upstream brand CDN was unreachable. Once online, select the app in the TUI, press `i`, toggle `r` (Force re-download official icon), and press `Enter` (or run `sitepier install <app> --reinstall --refresh-icon`).
- **Terminal looks strange after an external kill (`SIGKILL`)**:
  Run `reset` in your terminal. Normal exits, `Ctrl+C`, and Rust panics automatically restore raw mode and leave the alternate screen.

---

## Development

```sh
cargo fmt --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test
cargo build --release
```

To test in a completely isolated temporary XDG environment without touching your real desktop:

```sh
XDG_CONFIG_HOME=/tmp/sp-cfg XDG_DATA_HOME=/tmp/sp-data XDG_CACHE_HOME=/tmp/sp-cache cargo run -- doctor
```

---

## Uninstallation

1. Safely remove all SitePier-managed desktop web applications and SitePier's own launcher first:
   ```sh
   sitepier remove --all
   sitepier desktop remove
   ```
2. Remove the SitePier binary:
   ```sh
   cargo uninstall sitepier
   # or if installed via scripts/install.sh:
   rm -f ~/.local/bin/sitepier
   ```
3. (Optional) Remove SitePier configuration, data, and cache directories:
   ```sh
   rm -rf "${XDG_CONFIG_HOME:-$HOME/.config}/sitepier" \
          "${XDG_DATA_HOME:-$HOME/.local/share}/sitepier" \
          "${XDG_CACHE_HOME:-$HOME/.cache}/sitepier"
   ```

---

## License

MIT — see [LICENSE](LICENSE).
