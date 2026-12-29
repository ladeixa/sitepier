use std::io::{self, Write};
use std::path::PathBuf;

use anyhow::{bail, Result};
use clap::{Parser, Subcommand};

use crate::app::SitePierApp;
use crate::catalog::{CatalogEntry, CatalogOrigin, IconSource};
use crate::installer::self_desktop::{
    inspect_self_desktop, install_self_desktop, remove_self_desktop,
};
use crate::installer::InstallOptions;
use crate::utils::validation::slugify_app_id;

#[derive(Debug, Parser)]
#[command(
    name = "sitepier",
    version,
    about = "Cross-distribution interactive Linux TUI Web App Manager",
    long_about = "SitePier creates, manages, searches, launches, edits, and removes standalone desktop web applications across Linux distributions."
)]
pub struct Cli {
    /// Increase log verbosity (-v info, -vv debug)
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    pub verbose: u8,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Search predefined and custom applications (supports aliases & typo matching)
    Search {
        /// Query, alias, abbreviation, or partial name (e.g. yt, ytm, yuotube, whatapp)
        query: Vec<String>,
    },

    /// Install a web application as a desktop entry with its official icon
    Install {
        /// Application name, ID, or alias
        query: Vec<String>,
        /// Override the browser used for this application (e.g. chromium, google-chrome, firefox)
        #[arg(short, long)]
        browser: Option<String>,
        /// Reinstall/update even if already installed
        #[arg(short, long)]
        reinstall: bool,
        /// Force re-downloading the remote icon instead of reusing cache
        #[arg(long)]
        refresh_icon: bool,
        /// Skip network downloads (use cached or generated fallback icon)
        #[arg(long)]
        offline: bool,
    },

    /// Launch an installed web application
    Launch {
        /// Installed application name, ID, or alias
        query: Vec<String>,
    },

    /// Safely remove a SitePier-managed application
    Remove {
        /// Installed application name, ID, or alias (omit with --all)
        query: Vec<String>,
        /// Remove all SitePier-managed applications
        #[arg(long)]
        all: bool,
        /// Skip interactive confirmation prompt
        #[arg(short = 'y', long)]
        yes: bool,
    },

    /// List installed SitePier applications
    List {
        /// Show all available catalog applications instead of only installed ones
        #[arg(short, long)]
        all: bool,
    },

    /// Add a custom website to the catalog (interactive if flags omitted)
    Add {
        /// Application display name
        #[arg(short, long)]
        name: Option<String>,
        /// Website URL (http:// or https://)
        #[arg(short, long)]
        url: Option<String>,
        /// Optional description
        #[arg(short, long)]
        description: Option<String>,
        /// Comma-separated custom search aliases
        #[arg(short, long)]
        aliases: Option<String>,
        /// Optional local icon path (SVG or PNG) or remote icon URL
        #[arg(short, long)]
        icon: Option<String>,
        /// Optional preferred browser ID
        #[arg(short, long)]
        browser: Option<String>,
        /// Immediately install the application after adding it to the catalog
        #[arg(long)]
        install: bool,
        /// Skip network downloads when installing immediately
        #[arg(long)]
        offline: bool,
    },

    /// Manage custom search aliases for an application
    Alias {
        #[command(subcommand)]
        action: AliasCommands,
    },

    /// Manage SitePier's own desktop launcher entry, icon, and dedicated window class
    Desktop {
        #[command(subcommand)]
        action: DesktopCommands,
    },

    /// Check system compatibility, browsers, icon converters, XDG directories, and health
    Doctor,
}

#[derive(Debug, Subcommand)]
pub enum DesktopCommands {
    /// Install SitePier's own .desktop launcher and icon with dedicated window class 'sitepier'
    Install {
        /// Preferred terminal emulator (defaults to kitty, then foot/alacritty/ghostty/wezterm/...)
        #[arg(short, long)]
        terminal: Option<String>,
        /// Explicit path to the sitepier executable (defaults to the currently running binary)
        #[arg(short, long)]
        binary: Option<PathBuf>,
    },
    /// Safely remove SitePier's own .desktop launcher and self icons (leaves managed web apps intact)
    Remove,
    /// Show status of SitePier's own desktop launcher and window class matching
    Status,
}

#[derive(Debug, Subcommand)]
pub enum AliasCommands {
    /// List effective aliases for an application
    List { app: String },
    /// Add a custom alias to an application
    Add { app: String, alias: String },
    /// Remove an alias from an application
    Remove { app: String, alias: String },
    /// Replace an existing alias with a new one
    Edit {
        app: String,
        old_alias: String,
        new_alias: String,
    },
}

/// Dispatch CLI subcommands reusing `SitePierApp`.
pub fn run_command(app: &mut SitePierApp, cmd: Commands) -> Result<()> {
    match cmd {
        Commands::Search { query } => {
            let q = query.join(" ");
            let results = app.search(&q);
            if results.is_empty() {
                println!("No applications matched '{q}'.");
                return Ok(());
            }
            println!(
                "{:<18} {:<16} {:<12} {:<10} URL",
                "NAME", "ID", "STATUS", "MATCH"
            );
            println!("{}", "-".repeat(82));
            for r in results {
                let status = if app.registry.is_installed(&r.entry.id) {
                    "Installed"
                } else {
                    "Available"
                };
                println!(
                    "{:<18} {:<16} {:<12} {:<10} {}",
                    r.entry.name,
                    r.entry.id,
                    status,
                    r.match_kind.label(),
                    r.entry.url
                );
            }
            Ok(())
        }

        Commands::Install {
            query,
            browser,
            reinstall,
            refresh_icon,
            offline,
        } => {
            let q = query.join(" ");
            if q.trim().is_empty() {
                bail!("Please specify an application name, ID, or alias to install.");
            }
            let entry = app.resolve_entry(&q)?.clone();
            println!("Installing {} ({})...", entry.name, entry.url);

            let opts = InstallOptions {
                browser_override: browser,
                refresh_icon,
                allow_reinstall: reinstall,
                offline,
            };
            let report = app.install_by_id(&entry.id, &opts)?;
            println!("Installed '{}' successfully.", report.app.name);
            println!("  Desktop entry : {}", report.app.desktop_file.display());
            if let Some(alias) = &report.app.window_class_desktop_file {
                println!("  Class binding : {}", alias.display());
            }
            println!("  Window class  : {}", report.app.wm_class);
            println!(
                "  Browser       : {} ({})",
                report.app.browser_name,
                report.app.capability.description()
            );
            println!(
                "  Icon          : {} [{}]",
                report.app.icon_png_path.display(),
                report.app.icon_origin.label()
            );
            for w in &report.warnings {
                eprintln!("  Warning       : {w}");
            }
            Ok(())
        }

        Commands::Launch { query } => {
            let q = query.join(" ");
            if q.trim().is_empty() {
                bail!("Please specify an installed application to launch.");
            }
            let installed = app.resolve_installed(&q)?.clone();
            app.launch_by_id(&installed.id)?;
            println!(
                "Launched '{}' using {}.",
                installed.name, installed.browser_name
            );
            Ok(())
        }

        Commands::Remove { query, all, yes } => {
            if all {
                let installed = app.registry.list();
                if installed.is_empty() {
                    println!("No SitePier-managed applications are currently installed.");
                    return Ok(());
                }
                if !yes {
                    println!(
                        "This will safely remove all {} SitePier-managed application(s):",
                        installed.len()
                    );
                    for a in &installed {
                        println!("  - {} ({})", a.name, a.desktop_file.display());
                    }
                    println!("Shared browser profiles and unrelated desktop entries will NOT be touched.");
                    if !confirm_prompt("Proceed with removal? [y/N]: ")? {
                        println!("Removal cancelled.");
                        return Ok(());
                    }
                }
                let removed = app.remove_all()?;
                println!("Removed {} SitePier-managed application(s).", removed.len());
                return Ok(());
            }

            let q = query.join(" ");
            if q.trim().is_empty() {
                bail!("Specify an application to remove, or pass --all.");
            }
            let installed = app.resolve_installed(&q)?.clone();
            if !yes {
                println!(
                    "Remove '{}' ({})?",
                    installed.name,
                    installed.desktop_file.display()
                );
                println!(
                    "Only SitePier-owned files will be removed; browser profiles are preserved."
                );
                if !confirm_prompt("Confirm removal? [y/N]: ")? {
                    println!("Removal cancelled.");
                    return Ok(());
                }
            }
            let removed = app.remove_by_id(&installed.id)?;
            println!("Removed '{}' safely.", removed.name);
            Ok(())
        }

        Commands::List { all } => {
            if all {
                let entries = app.catalog.all();
                println!("{:<18} {:<16} {:<12} URL", "NAME", "ID", "STATUS");
                println!("{}", "-".repeat(76));
                for e in entries {
                    let status = if app.registry.is_installed(&e.id) {
                        "Installed"
                    } else {
                        "Available"
                    };
                    println!("{:<18} {:<16} {:<12} {}", e.name, e.id, status, e.url);
                }
                return Ok(());
            }

            let installed = app.registry.list();
            if installed.is_empty() {
                println!("No SitePier applications installed yet. Run `sitepier` to open the TUI or `sitepier install yt`.");
                return Ok(());
            }
            println!(
                "{:<18} {:<16} {:<18} {:<30} URL",
                "NAME", "ID", "BROWSER", "ICON"
            );
            println!("{}", "-".repeat(104));
            for a in installed {
                println!(
                    "{:<18} {:<16} {:<18} {:<30} {}",
                    a.name,
                    a.id,
                    a.browser_name,
                    a.icon_origin.label(),
                    a.url
                );
            }
            Ok(())
        }

        Commands::Add {
            name,
            url,
            description,
            aliases,
            icon,
            browser,
            install,
            offline,
        } => {
            let interactive = name.is_none() || url.is_none();
            let name = match name {
                Some(n) => n,
                None => prompt_line("Application name: ")?,
            };
            let url = match url {
                Some(u) => u,
                None => prompt_line("Website URL (https://...): ")?,
            };
            let description = match description {
                Some(d) => d,
                None if interactive => prompt_line("Description (optional): ")?,
                None => String::new(),
            };
            let alias_raw = match aliases {
                Some(a) => a,
                None if interactive => prompt_line("Custom aliases (comma-separated, optional): ")?,
                None => String::new(),
            };
            let icon_raw = match icon {
                Some(i) => i,
                None if interactive => {
                    prompt_line("Icon local file path or HTTPS URL (optional): ")?
                }
                None => String::new(),
            };

            let custom_aliases: Vec<String> = alias_raw
                .split(',')
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();

            let icon_trimmed = icon_raw.trim();
            let icon_source =
                if icon_trimmed.starts_with("http://") || icon_trimmed.starts_with("https://") {
                    IconSource {
                        primary_url: Some(icon_trimmed.to_string()),
                        source_label: format!("Custom remote icon ({icon_trimmed})"),
                        ..IconSource::default()
                    }
                } else if !icon_trimmed.is_empty() {
                    IconSource {
                        local_path: Some(icon_trimmed.to_string()),
                        source_label: format!("Custom local icon ({icon_trimmed})"),
                        ..IconSource::default()
                    }
                } else {
                    IconSource::default()
                };

            let entry = CatalogEntry {
                id: slugify_app_id(&name),
                name,
                url,
                description,
                aliases: Vec::new(),
                keywords: vec!["custom".to_string(), "webapp".to_string()],
                icon: icon_source,
                categories: vec!["Network".to_string(), "WebBrowser".to_string()],
                preferred_browser: browser.clone(),
                origin: CatalogOrigin::Custom,
            };

            let saved = app.add_custom_app(entry, custom_aliases)?;
            println!(
                "Added custom web application '{}' (id: {}).",
                saved.name, saved.id
            );

            if install {
                let opts = InstallOptions {
                    browser_override: browser,
                    allow_reinstall: true,
                    offline,
                    ..InstallOptions::default()
                };
                let report = app.install_by_id(&saved.id, &opts)?;
                println!(
                    "Installed '{}' -> {}",
                    report.app.name,
                    report.app.desktop_file.display()
                );
                for w in &report.warnings {
                    eprintln!("  Warning: {w}");
                }
            }
            Ok(())
        }

        Commands::Alias { action } => match action {
            AliasCommands::List { app: query } => {
                let entry = app.resolve_entry(&query)?.clone();
                let effective = app.aliases.effective_aliases(&entry.id, &entry.aliases);
                let custom = app.aliases.custom_aliases(&entry.id);
                println!("Aliases for {} ({}):", entry.name, entry.id);
                for alias in effective {
                    let tag = if custom.iter().any(|c| c.eq_ignore_ascii_case(&alias)) {
                        "custom"
                    } else {
                        "built-in"
                    };
                    println!("  - {alias:<20} [{tag}]");
                }
                Ok(())
            }
            AliasCommands::Add { app: query, alias } => {
                let entry = app.resolve_entry(&query)?.clone();
                let added = app.add_alias(&entry.id, &alias)?;
                if added {
                    println!("Added alias '{}' for {}.", alias, entry.name);
                } else {
                    println!("Alias '{}' already exists for {}.", alias, entry.name);
                }
                Ok(())
            }
            AliasCommands::Remove { app: query, alias } => {
                let entry = app.resolve_entry(&query)?.clone();
                let removed = app.remove_alias(&entry.id, &alias)?;
                if removed {
                    println!("Removed alias '{}' from {}.", alias, entry.name);
                } else {
                    println!("Alias '{}' was not found on {}.", alias, entry.name);
                }
                Ok(())
            }
            AliasCommands::Edit {
                app: query,
                old_alias,
                new_alias,
            } => {
                let entry = app.resolve_entry(&query)?.clone();
                app.edit_alias(&entry.id, &old_alias, &new_alias)?;
                println!(
                    "Updated alias '{}' -> '{}' for {}.",
                    old_alias, new_alias, entry.name
                );
                Ok(())
            }
        },

        Commands::Desktop { action } => match action {
            DesktopCommands::Install { terminal, binary } => {
                let exe_path = match binary {
                    Some(p) => p,
                    None => std::env::current_exe()?,
                };
                let report = install_self_desktop(
                    &app.xdg,
                    &exe_path,
                    terminal.as_deref(),
                    &app.config.icons.converter,
                )?;
                println!("Installed SitePier desktop integration successfully.");
                println!("  Desktop entry : {}", report.desktop_file.display());
                println!(
                    "  Terminal      : {} ({})",
                    report.terminal.kind.id(),
                    report.terminal.binary.display()
                );
                println!("  Window class  : {}", report.wm_class);
                println!("  Icon          : {}", report.icon_png.display());
                println!("  Exec          : {}", report.exec_command.argv().join(" "));
                for w in &report.warnings {
                    eprintln!("  Warning       : {w}");
                }
                Ok(())
            }
            DesktopCommands::Remove => {
                let removed = remove_self_desktop(&app.xdg)?;
                if removed {
                    println!("Removed SitePier's desktop launcher and self icons safely.");
                } else {
                    println!("SitePier desktop launcher is not currently installed.");
                }
                Ok(())
            }
            DesktopCommands::Status => {
                let st = inspect_self_desktop(&app.xdg);
                println!("SitePier Desktop Integration");
                println!(
                    "  Desktop entry : {} ({})",
                    st.desktop_file.display(),
                    if st.installed {
                        "installed"
                    } else {
                        "not installed"
                    }
                );
                println!(
                    "  StartupWMClass: {}",
                    st.wm_class.as_deref().unwrap_or("none")
                );
                println!(
                    "  Exec          : {}",
                    st.exec_line.as_deref().unwrap_or("none")
                );
                println!(
                    "  Icon present  : {}",
                    if st.icon_png_present { "yes" } else { "no" }
                );
                println!(
                    "  Terminal      : {}",
                    st.detected_terminal
                        .as_ref()
                        .map(|t| format!("{} ({})", t.kind.id(), t.binary.display()))
                        .unwrap_or_else(|| "none detected".to_string())
                );
                Ok(())
            }
        },

        Commands::Doctor => {
            let report = app.doctor();
            println!("SitePier Doctor v{}", env!("CARGO_PKG_VERSION"));
            println!("{}", "=".repeat(60));
            println!("\n[XDG Directories]");
            println!("  Config dir       : {}", report.xdg.config_dir.display());
            println!("  Data dir         : {}", report.xdg.data_dir.display());
            println!("  Cache dir        : {}", report.xdg.cache_dir.display());
            println!(
                "  Applications dir : {}",
                report.xdg.applications_dir.display()
            );
            println!(
                "  Hicolor icons    : {}",
                report.xdg.icons_hicolor_dir.display()
            );
            println!(
                "  Config file      : {} ({})",
                report.xdg.config_file().display(),
                if report.config_exists {
                    "present"
                } else {
                    "default"
                }
            );

            println!("\n[Detected Browsers ({})]", report.browsers.len());
            if report.browsers.is_empty() {
                println!("  None detected.");
            } else {
                for b in &report.browsers {
                    println!(
                        "  - {:<22} {} | {}",
                        b.display_name(),
                        b.executable_summary(),
                        b.capability.description()
                    );
                }
            }
            println!(
                "  Active default   : {}",
                report.default_browser_resolved.as_deref().unwrap_or("None")
            );

            println!("\n[SVG-to-PNG Icon Converters]");
            println!(
                "  Built-in resvg   : {}",
                if report.converters.builtin_resvg {
                    "available (primary, zero external deps)"
                } else {
                    "unavailable"
                }
            );
            println!(
                "  rsvg-convert     : {}",
                report
                    .converters
                    .rsvg_convert
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "not installed (optional)".to_string())
            );
            println!(
                "  ImageMagick      : {}",
                report
                    .converters
                    .imagemagick
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "not installed (optional)".to_string())
            );
            println!(
                "  Inkscape         : {}",
                report
                    .converters
                    .inkscape
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "not installed (optional)".to_string())
            );

            println!("\n[Optional Desktop Utilities]");
            println!(
                "  update-desktop-database : {}",
                report
                    .update_desktop_database
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "not installed (optional)".to_string())
            );
            println!(
                "  gtk-update-icon-cache   : {}",
                report
                    .gtk_update_icon_cache
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "not installed (optional)".to_string())
            );
            println!(
                "  desktop-file-validate   : {}",
                report
                    .desktop_file_validate
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "not installed (optional)".to_string())
            );

            println!("\n[Installed Applications]");
            println!("  Managed apps     : {}", report.installed_count);

            println!("\n[Self Desktop Integration]");
            println!(
                "  Desktop entry    : {} ({})",
                report.self_desktop.desktop_file.display(),
                if report.self_desktop.installed {
                    "installed"
                } else {
                    "not installed — run `sitepier desktop install`"
                }
            );
            println!(
                "  Window class     : {}",
                report
                    .self_desktop
                    .wm_class
                    .as_deref()
                    .unwrap_or("not configured")
            );
            println!(
                "  Terminal         : {}",
                report
                    .self_desktop
                    .detected_terminal
                    .as_ref()
                    .map(|t| format!("{} ({})", t.kind.id(), t.binary.display()))
                    .unwrap_or_else(|| "none detected".to_string())
            );

            println!("\n[Health Summary]");
            if report.health_issues.is_empty() {
                println!("  OK — All checks passed with no issues.");
            } else {
                for issue in &report.health_issues {
                    println!("  [!] {issue}");
                }
            }
            Ok(())
        }
    }
}

fn prompt_line(prompt: &str) -> Result<String> {
    print!("{prompt}");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().read_line(&mut line)?;
    Ok(line.trim().to_string())
}

fn confirm_prompt(prompt: &str) -> Result<bool> {
    let ans = prompt_line(prompt)?;
    Ok(matches!(ans.to_ascii_lowercase().as_str(), "y" | "yes"))
}
