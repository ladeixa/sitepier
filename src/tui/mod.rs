pub mod clipboard;
pub mod events;
pub mod input;
pub mod layout;
pub mod state;
pub mod theme;
pub mod widgets;

use std::io::{self, Stdout};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use anyhow::Result;
use crossterm::event::{self, DisableBracketedPaste, EnableBracketedPaste, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::CrosstermBackend;
use ratatui::Terminal;

use crate::app::SitePierApp;
use crate::installer::manager::InstallReport;
use crate::tui::clipboard::SystemClipboard;
use crate::tui::events::{handle_key, handle_paste, AsyncJob};
use crate::tui::state::{NoticeLevel, TuiState};

type TuiTerminal = Terminal<CrosstermBackend<Stdout>>;

enum JobResult {
    Installed(std::result::Result<InstallReport, String>),
}

/// Launch the interactive Ratatui terminal interface with safe terminal restoration
/// on normal exit, interrupt, or panic, bracketed paste support, plus non-blocking
/// background execution for network downloads and icon conversions.
pub fn run_tui(app: SitePierApp) -> Result<()> {
    install_panic_hook();
    let mut terminal = setup_terminal()?;

    let mut state = TuiState::new(app);
    let result = event_loop(&mut terminal, &mut state);

    let restore_res = restore_terminal(&mut terminal);
    result?;
    restore_res?;
    Ok(())
}

fn event_loop(terminal: &mut TuiTerminal, state: &mut TuiState) -> Result<()> {
    let (tx, rx) = mpsc::channel::<JobResult>();
    let mut clipboard = SystemClipboard::new();

    loop {
        state.tick();

        // Drain any completed background install/update jobs.
        while let Ok(job_res) = rx.try_recv() {
            state.busy_message = None;
            match job_res {
                JobResult::Installed(Ok(report)) => {
                    let _ = state.app.reload_state();
                    state.refresh_lists();
                    if report.warnings.is_empty() {
                        state.notify(
                            NoticeLevel::Success,
                            format!(
                                "Installed '{}' with {} [{}].",
                                report.app.name,
                                report.app.browser_name,
                                report.app.icon_origin.label()
                            ),
                        );
                    } else {
                        state.notify(
                            NoticeLevel::Warning,
                            format!(
                                "Installed '{}' — {}",
                                report.app.name,
                                report.warnings.join(" | ")
                            ),
                        );
                    }
                }
                JobResult::Installed(Err(err)) => {
                    let _ = state.app.reload_state();
                    state.refresh_lists();
                    state.notify(NoticeLevel::Error, format!("Operation failed: {err}"));
                }
            }
        }

        terminal.draw(|frame| widgets::render(frame, state))?;

        if state.should_quit {
            break;
        }

        // Poll with a short timeout so notifications expire and background jobs report promptly.
        if event::poll(Duration::from_millis(80))? {
            match event::read()? {
                Event::Key(key) => {
                    if key.kind != KeyEventKind::Press {
                        continue;
                    }
                    if let Some(job) = handle_key(state, key, &mut clipboard) {
                        spawn_background_job(state, job, tx.clone());
                    }
                }
                Event::Paste(text) => {
                    handle_paste(state, &text);
                }
                _ => {}
            }
        }
    }

    Ok(())
}

fn spawn_background_job(state: &TuiState, job: AsyncJob, tx: mpsc::Sender<JobResult>) {
    let xdg = state.app.xdg.clone();
    let browsers = state.app.browsers.clone();

    thread::spawn(move || {
        let outcome = (|| -> std::result::Result<InstallReport, String> {
            let mut worker_app = SitePierApp::with_xdg(xdg, browsers).map_err(|e| e.to_string())?;
            match job {
                AsyncJob::Install { app_id, options } => worker_app
                    .install_by_id(&app_id, &options)
                    .map_err(|e| e.to_string()),
                AsyncJob::UpdateAndReinstall {
                    entry,
                    custom_aliases,
                    refresh_icon,
                } => {
                    let entry = *entry;
                    let exists = worker_app.catalog.get(&entry.id).is_some();
                    let saved = if exists {
                        let s = worker_app
                            .catalog
                            .update_entry(entry, &worker_app.xdg.custom_catalog_file())
                            .map_err(|e| e.to_string())?;
                        worker_app
                            .aliases
                            .set_custom_aliases(
                                &s.id,
                                custom_aliases,
                                &worker_app.xdg.aliases_file(),
                            )
                            .map_err(|e| e.to_string())?;
                        s
                    } else {
                        worker_app
                            .add_custom_app(entry, custom_aliases)
                            .map_err(|e| e.to_string())?
                    };

                    let opts = crate::installer::InstallOptions {
                        browser_override: saved.preferred_browser.clone(),
                        refresh_icon,
                        allow_reinstall: true,
                        offline: false,
                    };
                    worker_app
                        .install_by_id(&saved.id, &opts)
                        .map_err(|e| e.to_string())
                }
            }
        })();

        let _ = tx.send(JobResult::Installed(outcome));
    });
}

fn setup_terminal() -> Result<TuiTerminal> {
    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableBracketedPaste)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;
    terminal.clear()?;
    Ok(terminal)
}

fn restore_terminal(terminal: &mut TuiTerminal) -> Result<()> {
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        DisableBracketedPaste,
        LeaveAlternateScreen
    )?;
    terminal.show_cursor()?;
    Ok(())
}

fn install_panic_hook() {
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let mut stdout = io::stdout();
        let _ = execute!(stdout, DisableBracketedPaste, LeaveAlternateScreen);
        let _ = crossterm::execute!(stdout, crossterm::cursor::Show);
        original_hook(panic_info);
    }));
}
