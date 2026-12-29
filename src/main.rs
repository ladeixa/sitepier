use anyhow::Result;
use clap::Parser;
use tracing_subscriber::EnvFilter;

use sitepier::app::SitePierApp;
use sitepier::cli::Cli;

fn main() -> Result<()> {
    let cli = Cli::parse();

    // Only emit tracing output to stderr when explicitly requested via -v or RUST_LOG,
    // so the interactive TUI terminal buffer stays pristine.
    let filter = match cli.verbose {
        0 => EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("off")),
        1 => EnvFilter::new("sitepier=info"),
        _ => EnvFilter::new("sitepier=debug"),
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();

    let mut app = SitePierApp::from_env()?;

    match cli.command {
        Some(cmd) => sitepier::cli::run_command(&mut app, cmd),
        None => sitepier::tui::run_tui(app),
    }
}
