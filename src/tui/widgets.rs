use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, BorderType, Borders, Clear, List, ListItem, ListState, Paragraph, Wrap,
};
use ratatui::Frame;

use crate::tui::layout::{centered_rect, compute_dashboard, MIN_HEIGHT, MIN_WIDTH};
use crate::tui::state::{
    AliasInputMode, AliasManagerState, AppFormState, FocusPane, IconValidationState, Modal,
    NoticeLevel, SettingsState, TuiState,
};
use crate::tui::theme::THEME_PRESETS;
use crate::utils::validation::validate_url;

/// Render the entire SitePier TUI frame.
pub fn render(frame: &mut Frame<'_>, state: &TuiState) {
    let area = frame.area();
    // Apply only terminal-default styling (Color::Reset) so transparent backgrounds pass through.
    if state.theme.background != ratatui::style::Color::Reset {
        frame.render_widget(Block::default().style(state.theme.base()), area);
    }

    // Graceful handling of tiny terminal windows.
    if area.width < MIN_WIDTH || area.height < MIN_HEIGHT {
        render_small_terminal_notice(frame, state, area);
        return;
    }

    let has_banner = state.busy_message.is_some() || state.notification.is_some();
    let areas = compute_dashboard(area, has_banner);

    render_header(frame, state, areas.header);
    render_search_bar(frame, state, areas.search);
    if let Some(banner_area) = areas.banner {
        render_banner(frame, state, banner_area);
    }
    render_catalog_pane(frame, state, areas.catalog);
    render_installed_pane(frame, state, areas.installed);
    if let Some(inspector_area) = areas.inspector {
        render_inspector_pane(frame, state, inspector_area);
    }
    render_footer(frame, state, areas.footer);

    // Active modal overlay (drawn on top of dashboard).
    match &state.modal {
        Modal::None => {}
        Modal::Details { app_id } => render_details_modal(frame, state, app_id, area),
        Modal::InstallConfirm {
            app_id,
            browser_idx,
            refresh_icon,
            is_reinstall,
        } => render_install_modal(
            frame,
            state,
            app_id,
            *browser_idx,
            *refresh_icon,
            *is_reinstall,
            area,
        ),
        Modal::RemoveConfirm { app_id } => render_remove_modal(frame, state, app_id, area),
        Modal::RemoveAllConfirm { count } => render_remove_all_modal(frame, state, *count, area),
        Modal::AppForm(form) => render_app_form_modal(frame, state, form, area),
        Modal::AliasManager(am) => render_alias_modal(frame, state, am, area),
        Modal::Settings(settings) => render_settings_modal(frame, state, settings, area),
        Modal::Help => render_help_modal(frame, state, area),
    }
}

fn render_small_terminal_notice(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let text = vec![
        Line::from(Span::styled("SITEPIER", state.theme.title())),
        Line::from(""),
        Line::from(Span::styled(
            format!(
                "Terminal too small ({}x{}). Minimum required: {}x{}.",
                area.width, area.height, MIN_WIDTH, MIN_HEIGHT
            ),
            state.theme.badge_warning(),
        )),
        Line::from(Span::styled(
            "Resize window or press 'q' to quit.",
            state.theme.muted(),
        )),
    ];
    let para = Paragraph::new(text)
        .alignment(Alignment::Center)
        .wrap(Wrap { trim: true })
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(state.theme.border(true))
                .style(state.theme.surface()),
        );
    frame.render_widget(para, area);
}

fn render_header(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let active_browser = state
        .app
        .effective_browser_for("")
        .map(|b| b.display_name())
        .unwrap_or_else(|| "No browser detected".to_string());

    let browser_style = if state.app.browsers.is_empty() {
        state.theme.badge_error()
    } else {
        Style::default().fg(state.theme.secondary)
    };

    let installed_count = state.app.registry.apps.len();
    let left = Line::from(vec![
        Span::styled(" SITEPIER ", state.theme.title()),
        Span::styled(
            format!("v{}", env!("CARGO_PKG_VERSION")),
            state.theme.muted(),
        ),
        Span::styled("  •  ", state.theme.muted()),
        Span::styled("Browser: ", state.theme.muted()),
        Span::styled(active_browser, browser_style),
        Span::styled("  •  ", state.theme.muted()),
        Span::styled(
            format!("{installed_count} installed"),
            state.theme.badge_installed(),
        ),
    ]);

    let header = Paragraph::new(left).block(
        Block::default()
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .border_style(state.theme.border(false))
            .style(state.theme.surface()),
    );
    frame.render_widget(header, area);
}

fn render_search_bar(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let focused = state.focus == FocusPane::Search && matches!(state.modal, Modal::None);
    let content = if state.search_input.is_empty() && !focused {
        Line::from(vec![
            Span::styled(" / ", state.theme.keycap()),
            Span::styled(
                "Search applications, aliases, or typos (e.g. yt, ytm, yuotube, whatapp, outlok)...",
                state.theme.muted(),
            ),
        ])
    } else {
        let matches = state
            .catalog_rows
            .iter()
            .filter(|r| r.app_id.is_some())
            .count();
        let match_suffix = format!(
            "   ({matches} match{})",
            if matches == 1 { "" } else { "es" }
        );
        let input_width = (area.width as usize)
            .saturating_sub(2 + 3 + match_suffix.len())
            .max(10);
        let mut spans = vec![Span::styled(" / ", state.theme.keycap())];
        spans.extend(
            state
                .search_input
                .render_spans(input_width, focused, &state.theme),
        );
        spans.push(Span::styled(match_suffix, state.theme.muted()));
        Line::from(spans)
    };

    let title = if focused {
        " Search (type to filter • Enter/Down to browse • Esc to clear) "
    } else {
        " Search "
    };

    let block = Block::default()
        .title(Span::styled(title, state.theme.section_title(focused)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(focused))
        .style(state.theme.surface());

    frame.render_widget(Paragraph::new(content).block(block), area);
}

fn render_banner(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let (label, style, msg) = if let Some(busy) = &state.busy_message {
        (" WORKING ", state.theme.title(), busy.as_str())
    } else if let Some(notice) = &state.notification {
        let (lbl, st) = match notice.level {
            NoticeLevel::Success => (" SUCCESS ", state.theme.badge_installed()),
            NoticeLevel::Info => (" INFO ", state.theme.title()),
            NoticeLevel::Warning => (" NOTICE ", state.theme.badge_warning()),
            NoticeLevel::Error => (" ERROR ", state.theme.badge_error()),
        };
        (lbl, st, notice.message.as_str())
    } else {
        return;
    };

    let line = Line::from(vec![
        Span::styled(label, style),
        Span::styled(" ", state.theme.surface()),
        Span::styled(msg, Style::default().fg(state.theme.text)),
    ]);

    let p = Paragraph::new(line)
        .wrap(Wrap { trim: true })
        .style(state.theme.surface());
    frame.render_widget(p, area);
}

fn render_catalog_pane(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let focused = matches!(state.focus, FocusPane::Catalog | FocusPane::Search)
        && matches!(state.modal, Modal::None);
    let inner_width = area.width.saturating_sub(4) as usize;

    let items: Vec<ListItem<'_>> = state
        .catalog_rows
        .iter()
        .enumerate()
        .map(|(idx, row)| {
            let is_selected = idx == state.catalog_selected;
            match &row.app_id {
                None => ListItem::new(Line::from(vec![
                    Span::styled("  + ", state.theme.keycap()),
                    Span::styled(
                        "Add Custom Website...",
                        if is_selected && focused {
                            state.theme.title()
                        } else {
                            Style::default().fg(state.theme.secondary)
                        },
                    ),
                ])),
                Some(id) => {
                    let entry = match state.app.catalog.get(id) {
                        Some(e) => e,
                        None => return ListItem::new(Line::from(id.as_str())),
                    };
                    let installed = state.app.registry.is_installed(id);
                    let status_text = if installed {
                        "[Installed]"
                    } else {
                        "[Available]"
                    };
                    let status_style = if installed {
                        state.theme.badge_installed()
                    } else {
                        state.theme.badge_available()
                    };

                    let mut spans = vec![
                        Span::styled(
                            format!("  {:<18}", truncate(&entry.name, 17)),
                            state.theme.item_name(is_selected, focused),
                        ),
                        Span::styled(format!("{:<12} ", status_text), status_style),
                    ];

                    if let Some(badge) = &row.match_badge {
                        spans.push(Span::styled(
                            format!("[{badge}] "),
                            state.theme.badge_match(),
                        ));
                    }

                    let used = 20 + 13 + row.match_badge.as_ref().map(|b| b.len() + 3).unwrap_or(0);
                    if inner_width > used + 8 {
                        let avail = inner_width - used;
                        spans.push(Span::styled(
                            truncate(&entry.url, avail),
                            state.theme.muted(),
                        ));
                    }

                    ListItem::new(Line::from(spans))
                }
            }
        })
        .collect();

    let count = state
        .catalog_rows
        .iter()
        .filter(|r| r.app_id.is_some())
        .count();
    let title = format!(" AVAILABLE APPLICATIONS ({count}) ");

    let list = List::new(items)
        .block(
            Block::default()
                .title(Span::styled(title, state.theme.section_title(focused)))
                .borders(Borders::ALL)
                .border_type(BorderType::Rounded)
                .border_style(state.theme.border(focused))
                .style(state.theme.surface()),
        )
        .highlight_style(state.theme.selected_row(focused))
        .highlight_symbol("▸");

    let mut list_state = ListState::default();
    if !state.catalog_rows.is_empty() {
        list_state.select(Some(state.catalog_selected));
    }
    frame.render_stateful_widget(list, area, &mut list_state);
}

fn render_installed_pane(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let focused = state.focus == FocusPane::Installed && matches!(state.modal, Modal::None);
    let title = format!(" INSTALLED APPLICATIONS ({}) ", state.installed_ids.len());

    let block = Block::default()
        .title(Span::styled(title, state.theme.section_title(focused)))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(focused))
        .style(state.theme.surface());

    if state.installed_ids.is_empty() {
        let empty = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "  No applications installed yet.",
                state.theme.muted(),
            )),
            Line::from(vec![
                Span::styled("  Select an app above and press ", state.theme.muted()),
                Span::styled("i", state.theme.keycap()),
                Span::styled(" to install.", state.theme.muted()),
            ]),
        ])
        .block(block);
        frame.render_widget(empty, area);
        return;
    }

    let items: Vec<ListItem<'_>> = state
        .installed_ids
        .iter()
        .enumerate()
        .filter_map(|(idx, id)| state.app.registry.get(id).map(|app| (idx, app)))
        .map(|(idx, app)| {
            let is_selected = idx == state.installed_selected;
            let icon_tag = if app.icon_origin.is_official() {
                Span::styled("Official Icon", state.theme.badge_installed())
            } else {
                Span::styled("Fallback Icon", state.theme.badge_warning())
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("  {:<18}", truncate(&app.name, 17)),
                    state.theme.item_name(is_selected, focused),
                ),
                Span::styled(
                    format!("{:<16}", truncate(&app.browser_name, 15)),
                    Style::default().fg(state.theme.secondary),
                ),
                icon_tag,
            ]))
        })
        .collect();

    let list = List::new(items)
        .block(block)
        .highlight_style(state.theme.selected_row(focused))
        .highlight_symbol("▸");

    let mut list_state = ListState::default();
    list_state.select(Some(state.installed_selected));
    frame.render_stateful_widget(list, area, &mut list_state);
}

fn render_inspector_pane(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let block = Block::default()
        .title(Span::styled(
            " APPLICATION DETAILS ",
            state.theme.section_title(false),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(false))
        .style(state.theme.surface());

    if state.is_add_custom_selected() {
        let lines = vec![
            Line::from(Span::styled("Add a Custom Website", state.theme.title())),
            Line::from(""),
            Line::from("Install any HTTP/HTTPS website as a standalone Linux desktop application."),
            Line::from(""),
            Line::from(Span::styled("Supports:", state.theme.muted())),
            Line::from("  • Custom display name & URL validation"),
            Line::from("  • Custom search aliases (persistent)"),
            Line::from("  • Local SVG/PNG icon or remote icon URL"),
            Line::from("  • Per-application browser selection"),
            Line::from(""),
            Line::from(vec![
                Span::styled("Press ", state.theme.muted()),
                Span::styled("Enter", state.theme.keycap()),
                Span::styled(" or ", state.theme.muted()),
                Span::styled("a", state.theme.keycap()),
                Span::styled(" to open the creator.", state.theme.muted()),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
            area,
        );
        return;
    }

    let Some(app_id) = state.active_app_id() else {
        let empty = Paragraph::new("Select an application to inspect its details.")
            .style(state.theme.muted())
            .block(block);
        frame.render_widget(empty, area);
        return;
    };

    let lines = build_app_detail_lines(state, &app_id);
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        area,
    );
}

fn build_app_detail_lines<'a>(state: &'a TuiState, app_id: &str) -> Vec<Line<'a>> {
    let mut lines = Vec::new();
    let Some(entry) = state.app.catalog.get(app_id) else {
        lines.push(Line::from("Application not found in catalog."));
        return lines;
    };

    let installed = state.app.registry.get(app_id);
    let status_span = if installed.is_some() {
        Span::styled(" INSTALLED ", state.theme.badge_installed())
    } else {
        Span::styled(" AVAILABLE ", state.theme.badge_available())
    };

    lines.push(Line::from(vec![
        Span::styled(entry.name.clone(), state.theme.title()),
        Span::raw("  "),
        status_span,
    ]));
    lines.push(Line::from(Span::styled(
        entry.url.clone(),
        Style::default().fg(state.theme.secondary),
    )));
    if !entry.description.is_empty() {
        lines.push(Line::from(""));
        lines.push(Line::from(entry.description.clone()));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("ID: ", state.theme.muted()),
        Span::raw(entry.id.clone()),
        Span::styled("   Categories: ", state.theme.muted()),
        Span::raw(entry.categories.join(", ")),
    ]));

    // Browser info
    let browser_text = if let Some(inst) = installed {
        format!("{} ({})", inst.browser_name, inst.capability.description())
    } else if let Some(b) = state.app.effective_browser_for(app_id) {
        format!("{} ({})", b.display_name(), b.capability.description())
    } else {
        "No browser detected".to_string()
    };
    lines.push(Line::from(vec![
        Span::styled("Browser: ", state.theme.muted()),
        Span::raw(browser_text),
    ]));

    // Icon provenance
    if let Some(inst) = installed {
        let origin_style = if inst.icon_origin.is_official() {
            state.theme.badge_installed()
        } else {
            state.theme.badge_warning()
        };
        lines.push(Line::from(vec![
            Span::styled("Icon: ", state.theme.muted()),
            Span::styled(inst.icon_origin.label(), origin_style),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Icon Source: ", state.theme.muted()),
            Span::raw(inst.icon_source_label.clone()),
        ]));
        lines.push(Line::from(vec![
            Span::styled("Desktop File: ", state.theme.muted()),
            Span::raw(inst.desktop_file.display().to_string()),
        ]));
    } else {
        lines.push(Line::from(vec![
            Span::styled("Icon Source: ", state.theme.muted()),
            Span::raw(entry.icon.source_label.clone()),
        ]));
    }

    // Aliases
    let effective = state.app.aliases.effective_aliases(app_id, &entry.aliases);
    let custom_count = state.app.aliases.custom_aliases(app_id).len();
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled(
            format!("Aliases ({}, {} custom): ", effective.len(), custom_count),
            state.theme.muted(),
        ),
        Span::raw(effective.join(", ")),
    ]));

    lines.push(Line::from(""));
    let mut actions = vec![
        Span::styled("i", state.theme.keycap()),
        Span::styled(
            if installed.is_some() {
                " Reinstall  "
            } else {
                " Install  "
            },
            state.theme.muted(),
        ),
    ];
    if installed.is_some() {
        actions.push(Span::styled("l", state.theme.keycap()));
        actions.push(Span::styled(" Launch  ", state.theme.muted()));
        actions.push(Span::styled("d", state.theme.keycap()));
        actions.push(Span::styled(" Remove  ", state.theme.muted()));
    }
    actions.push(Span::styled("e", state.theme.keycap()));
    actions.push(Span::styled(" Edit  ", state.theme.muted()));
    actions.push(Span::styled("m", state.theme.keycap()));
    actions.push(Span::styled(" Aliases", state.theme.muted()));
    lines.push(Line::from(actions));

    lines
}

fn render_footer(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let kb = &state.app.config.keybindings;
    let spans = match &state.modal {
        Modal::None => {
            if state.focus == FocusPane::Search {
                vec![
                    Span::styled(" Type ", state.theme.keycap()),
                    Span::styled("Filter  ", state.theme.muted()),
                    Span::styled("Enter/↓ ", state.theme.keycap()),
                    Span::styled("Select  ", state.theme.muted()),
                    Span::styled("Esc ", state.theme.keycap()),
                    Span::styled("Clear & Exit Search", state.theme.muted()),
                ]
            } else {
                vec![
                    Span::styled(format!(" {} ", kb.search), state.theme.keycap()),
                    Span::styled("Search  ", state.theme.muted()),
                    Span::styled("Enter ", state.theme.keycap()),
                    Span::styled("Details  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.install), state.theme.keycap()),
                    Span::styled("Install  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.launch), state.theme.keycap()),
                    Span::styled("Launch  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.remove), state.theme.keycap()),
                    Span::styled("Remove  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.add), state.theme.keycap()),
                    Span::styled("Add  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.edit), state.theme.keycap()),
                    Span::styled("Edit  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.settings), state.theme.keycap()),
                    Span::styled("Settings  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.help), state.theme.keycap()),
                    Span::styled("Help  ", state.theme.muted()),
                    Span::styled(format!("{} ", kb.quit), state.theme.keycap()),
                    Span::styled("Quit", state.theme.muted()),
                ]
            }
        }
        _ => vec![
            Span::styled(" Esc ", state.theme.keycap()),
            Span::styled("Back / Cancel   ", state.theme.muted()),
            Span::styled("Enter ", state.theme.keycap()),
            Span::styled("Confirm   ", state.theme.muted()),
            Span::styled("Tab / ↑↓ ", state.theme.keycap()),
            Span::styled("Navigate", state.theme.muted()),
        ],
    };

    let footer = Paragraph::new(Line::from(spans)).block(
        Block::default()
            .borders(Borders::TOP)
            .border_style(state.theme.border(false))
            .style(state.theme.surface()),
    );
    frame.render_widget(footer, area);
}

fn render_details_modal(frame: &mut Frame<'_>, state: &TuiState, app_id: &str, area: Rect) {
    let rect = centered_rect(76, 76, 56, 16, area);
    frame.render_widget(Clear, rect);
    let lines = build_app_detail_lines(state, app_id);
    let block = Block::default()
        .title(Span::styled(
            " Application Details (Esc to close) ",
            state.theme.title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(true))
        .style(state.theme.surface());
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        rect,
    );
}

fn render_install_modal(
    frame: &mut Frame<'_>,
    state: &TuiState,
    app_id: &str,
    browser_idx: usize,
    refresh_icon: bool,
    is_reinstall: bool,
    area: Rect,
) {
    let rect = centered_rect(72, 68, 54, 15, area);
    frame.render_widget(Clear, rect);

    let name = state
        .app
        .catalog
        .get(app_id)
        .map(|e| e.name.as_str())
        .unwrap_or(app_id);
    let url = state
        .app
        .catalog
        .get(app_id)
        .map(|e| e.url.as_str())
        .unwrap_or("");
    let title = if is_reinstall {
        format!(" Reinstall {name} — Select Browser ")
    } else {
        format!(" Install {name} — Select Browser ")
    };

    let outer = Block::default()
        .title(Span::styled(title, state.theme.title()))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(true))
        .style(state.theme.surface());
    let inner = outer.inner(rect);
    frame.render_widget(outer, rect);

    if state.app.browsers.is_empty() {
        let msg = Paragraph::new(vec![
            Line::from(""),
            Line::from(Span::styled(
                "No supported browser was detected on this system.",
                state.theme.badge_error(),
            )),
            Line::from(""),
            Line::from("Install Chromium, Google Chrome, Brave, Microsoft Edge, Vivaldi, Firefox, or LibreWolf and restart SitePier."),
            Line::from(""),
            Line::from(Span::styled("Press Esc to go back.", state.theme.muted())),
        ])
        .wrap(Wrap { trim: true });
        frame.render_widget(msg, inner);
        return;
    }

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(4),
            Constraint::Length(3),
        ])
        .split(inner);

    let intro = Paragraph::new(vec![
        Line::from(vec![
            Span::styled("Target URL: ", state.theme.muted()),
            Span::styled(url, Style::default().fg(state.theme.secondary)),
        ]),
        Line::from(Span::styled(
            "Choose browser for this desktop web application (↑/↓):",
            state.theme.muted(),
        )),
    ]);
    frame.render_widget(intro, chunks[0]);

    let items: Vec<ListItem<'_>> = state
        .app
        .browsers
        .iter()
        .enumerate()
        .map(|(idx, b)| {
            let is_selected = idx == browser_idx.min(state.app.browsers.len().saturating_sub(1));
            let cap_style = if b.capability.is_standalone() {
                state.theme.badge_installed()
            } else {
                state.theme.badge_warning()
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!(" {:<22}", b.display_name()),
                    state.theme.item_name(is_selected, true),
                ),
                Span::styled(b.capability.description(), cap_style),
            ]))
        })
        .collect();

    let list = List::new(items)
        .highlight_style(state.theme.selected_row(true))
        .highlight_symbol("▸");
    let mut ls = ListState::default();
    ls.select(Some(
        browser_idx.min(state.app.browsers.len().saturating_sub(1)),
    ));
    frame.render_stateful_widget(list, chunks[1], &mut ls);

    let refresh_label = if refresh_icon { "[x]" } else { "[ ]" };
    let footer = Paragraph::new(vec![
        Line::from(vec![
            Span::styled("r ", state.theme.keycap()),
            Span::raw(format!("{refresh_label} Force re-download official icon")),
        ]),
        Line::from(vec![
            Span::styled("Enter ", state.theme.keycap()),
            Span::styled("Confirm Install   ", state.theme.muted()),
            Span::styled("Esc ", state.theme.keycap()),
            Span::styled("Cancel", state.theme.muted()),
        ]),
    ]);
    frame.render_widget(footer, chunks[2]);
}

fn render_remove_modal(frame: &mut Frame<'_>, state: &TuiState, app_id: &str, area: Rect) {
    let rect = centered_rect(68, 56, 52, 13, area);
    frame.render_widget(Clear, rect);

    let mut lines = Vec::new();
    if let Some(inst) = state.app.registry.get(app_id) {
        lines.push(Line::from(Span::styled(
            format!("Remove '{}'?", inst.name),
            state.theme.badge_error(),
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(
            "SitePier will safely remove only files it created and owns:",
        ));
        lines.push(Line::from(format!("  • {}", inst.desktop_file.display())));
        lines.push(Line::from(format!("  • {}", inst.app_dir.display())));
        lines.push(Line::from(format!(
            "  • {} managed hicolor icon file(s)",
            inst.owned_files
                .iter()
                .filter(|p| p.to_string_lossy().contains("hicolor"))
                .count()
        )));
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "Shared browser profiles and unrelated desktop entries will NOT be modified.",
            state.theme.badge_installed(),
        )));
    } else {
        lines.push(Line::from("Application is not currently installed."));
    }
    lines.push(Line::from(""));
    lines.push(Line::from(vec![
        Span::styled("Enter / y ", state.theme.badge_error()),
        Span::styled("Confirm Remove   ", state.theme.muted()),
        Span::styled("Esc / n ", state.theme.keycap()),
        Span::styled("Cancel", state.theme.muted()),
    ]));

    let block = Block::default()
        .title(Span::styled(
            " Confirm Safe Removal ",
            state.theme.badge_error(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(state.theme.error))
        .style(state.theme.surface());
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        rect,
    );
}

fn render_remove_all_modal(frame: &mut Frame<'_>, state: &TuiState, count: usize, area: Rect) {
    let rect = centered_rect(64, 46, 50, 12, area);
    frame.render_widget(Clear, rect);
    let lines = vec![
        Line::from(Span::styled(
            format!("Remove ALL {count} SitePier-managed application(s)?"),
            state.theme.badge_error(),
        )),
        Line::from(""),
        Line::from("Every SitePier .desktop launcher and managed app directory will be safely deleted."),
        Line::from(Span::styled(
            "Unrelated desktop entries, custom aliases, and shared browser profiles remain untouched.",
            state.theme.badge_installed(),
        )),
        Line::from(""),
        Line::from(vec![
            Span::styled("y ", state.theme.badge_error()),
            Span::styled("Remove All   ", state.theme.muted()),
            Span::styled("Esc / n ", state.theme.keycap()),
            Span::styled("Cancel", state.theme.muted()),
        ]),
    ];
    let block = Block::default()
        .title(Span::styled(
            " Remove All SitePier Apps ",
            state.theme.badge_error(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(Style::default().fg(state.theme.error))
        .style(state.theme.surface());
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        rect,
    );
}

fn render_app_form_modal(frame: &mut Frame<'_>, state: &TuiState, form: &AppFormState, area: Rect) {
    let rect = centered_rect(82, 86, 58, 20, area);
    frame.render_widget(Clear, rect);

    let title = if form.editing_id.is_some() {
        " Edit Web Application "
    } else {
        " Add Custom Website "
    };

    let url_hint = if form.url.value().trim().is_empty() {
        Span::styled(" (required: http:// or https://)", state.theme.muted())
    } else if validate_url(form.url.value()).is_ok() {
        Span::styled(" ✓ valid", state.theme.badge_installed())
    } else {
        Span::styled(" ✗ invalid HTTP/HTTPS URL", state.theme.badge_error())
    };

    let browser_name = if form.browser_choice == 0 {
        "System / Default Browser".to_string()
    } else {
        state
            .app
            .browsers
            .get(form.browser_choice - 1)
            .map(|b| b.display_name())
            .unwrap_or_else(|| "System / Default Browser".to_string())
    };

    let inner_w = rect.width.saturating_sub(2) as usize;
    let label_col_w = 18usize; // "▸ " (2) + label (16)

    let text_row = |idx: usize,
                    label: &str,
                    input: &crate::tui::input::TextInput,
                    extra: Option<Span<'static>>| {
        let active = form.active_field == idx;
        let prefix = if active { "▸ " } else { "  " };
        let label_style = if active {
            state.theme.title()
        } else {
            state.theme.muted()
        };
        let extra_len = extra
            .as_ref()
            .map(|s| s.content.chars().count())
            .unwrap_or(0);
        let viewport = inner_w.saturating_sub(label_col_w + extra_len + 1).max(12);

        let mut spans = vec![
            Span::styled(prefix, label_style),
            Span::styled(format!("{label:<16}"), label_style),
        ];
        spans.extend(input.render_spans(viewport, active, &state.theme));
        if let Some(ex) = extra {
            spans.push(ex);
        }
        Line::from(spans)
    };

    let static_row = |idx: usize, label: &str, value: &str, extra: Option<Span<'static>>| {
        let active = form.active_field == idx;
        let prefix = if active { "▸ " } else { "  " };
        let label_style = if active {
            state.theme.title()
        } else {
            state.theme.muted()
        };
        let mut spans = vec![
            Span::styled(prefix, label_style),
            Span::styled(format!("{label:<16}"), label_style),
            Span::styled(value.to_string(), Style::default().fg(state.theme.text)),
        ];
        if let Some(ex) = extra {
            spans.push(ex);
        }
        Line::from(spans)
    };

    let icon_status_line = match &form.icon_validation {
        IconValidationState::Empty => Line::from(vec![
            Span::raw("                  "),
            Span::styled(
                "Accepts: local path, HTTPS URL, raw <svg>...</svg>, or data:image/... URI",
                state.theme.muted(),
            ),
        ]),
        IconValidationState::Valid(preview) => Line::from(vec![
            Span::raw("                  "),
            Span::styled(
                format!("✓ {}", preview.summary),
                state.theme.badge_installed(),
            ),
        ]),
        IconValidationState::Invalid(reason) => Line::from(vec![
            Span::raw("                  "),
            Span::styled(format!("✗ {reason}"), state.theme.badge_error()),
        ]),
    };

    let mut lines = vec![
        text_row(0, "Name:", &form.name, None),
        text_row(1, "URL:", &form.url, Some(url_hint)),
        text_row(2, "Description:", &form.description, None),
        text_row(
            3,
            "Custom Aliases:",
            &form.aliases,
            Some(Span::styled(" (comma-separated)", state.theme.muted())),
        ),
        text_row(4, "Icon Source:", &form.icon_source, None),
        icon_status_line,
    ];

    // Show compact monochrome half-block icon preview when a local/inline/data-URI icon validates.
    if let IconValidationState::Valid(preview) = &form.icon_validation {
        if !preview.preview_rows.is_empty() && rect.height >= 22 {
            for (r_idx, row_str) in preview.preview_rows.iter().enumerate() {
                let caption = if r_idx == 0 {
                    "  Preview:"
                } else {
                    "          "
                };
                lines.push(Line::from(vec![
                    Span::styled(format!("        {caption}"), state.theme.muted()),
                    Span::styled(" │", state.theme.border(false)),
                    Span::styled(row_str.clone(), Style::default().fg(state.theme.primary)),
                    Span::styled("│", state.theme.border(false)),
                ]));
            }
        }
    }

    lines.push(static_row(
        5,
        "Browser:",
        &format!("◀ {browser_name} ▶"),
        Some(Span::styled(" (←/→)", state.theme.muted())),
    ));
    lines.push(static_row(
        6,
        if form.editing_id.is_some() {
            "Update Desktop:"
        } else {
            "Install Now:"
        },
        if form.install_after_save {
            "[x] Yes (Space to toggle)"
        } else {
            "[ ] Catalog only (Space to toggle)"
        },
        None,
    ));
    lines.push(Line::from(""));

    if let Some(err) = &form.error {
        lines.push(Line::from(Span::styled(
            format!("  Error: {err}"),
            state.theme.badge_error(),
        )));
        lines.push(Line::from(""));
    }

    lines.push(Line::from(vec![
        Span::styled("Tab/↑↓ ", state.theme.keycap()),
        Span::styled("Field  ", state.theme.muted()),
        Span::styled("Ctrl+S ", state.theme.keycap()),
        Span::styled("Save  ", state.theme.muted()),
        Span::styled("Ctrl+A/E/U/K/W ", state.theme.keycap()),
        Span::styled("Edit  ", state.theme.muted()),
        Span::styled("Ctrl+V/Z ", state.theme.keycap()),
        Span::styled("Paste/Undo  ", state.theme.muted()),
        Span::styled("Esc ", state.theme.keycap()),
        Span::styled("Cancel", state.theme.muted()),
    ]));

    let block = Block::default()
        .title(Span::styled(title, state.theme.title()))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(true))
        .style(state.theme.surface());
    frame.render_widget(
        Paragraph::new(lines)
            .wrap(Wrap { trim: false })
            .block(block),
        rect,
    );
}

fn render_alias_modal(frame: &mut Frame<'_>, state: &TuiState, am: &AliasManagerState, area: Rect) {
    let rect = centered_rect(72, 74, 54, 16, area);
    frame.render_widget(Clear, rect);

    let entry = state.app.catalog.get(&am.app_id);
    let name = entry.map(|e| e.name.as_str()).unwrap_or(&am.app_id);
    let builtin = entry.map(|e| e.aliases.as_slice()).unwrap_or(&[]);
    let effective = state.app.aliases.effective_aliases(&am.app_id, builtin);
    let custom = state.app.aliases.custom_aliases(&am.app_id);

    let outer = Block::default()
        .title(Span::styled(
            format!(" Manage Aliases — {name} "),
            state.theme.title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(true))
        .style(state.theme.surface());
    let inner = outer.inner(rect);
    frame.render_widget(outer, rect);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Min(5),
            Constraint::Length(3),
            Constraint::Length(2),
        ])
        .split(inner);

    let items: Vec<ListItem<'_>> = effective
        .iter()
        .enumerate()
        .map(|(idx, alias)| {
            let is_selected = idx == am.selected.min(effective.len().saturating_sub(1));
            let browse_focused = am.input_mode == AliasInputMode::Browse;
            let is_custom = custom.iter().any(|c| c.eq_ignore_ascii_case(alias));
            let tag = if is_custom {
                Span::styled("[custom]", state.theme.badge_installed())
            } else {
                Span::styled("[built-in]", state.theme.muted())
            };
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("  {:<24}", alias),
                    state.theme.item_name(is_selected, browse_focused),
                ),
                tag,
            ]))
        })
        .collect();

    let list = List::new(items)
        .highlight_style(
            state
                .theme
                .selected_row(am.input_mode == AliasInputMode::Browse),
        )
        .highlight_symbol("▸");
    let mut ls = ListState::default();
    if !effective.is_empty() {
        ls.select(Some(am.selected.min(effective.len() - 1)));
    }
    frame.render_stateful_widget(list, chunks[0], &mut ls);

    let input_w = (chunks[1].width as usize).saturating_sub(18).max(12);
    let input_line = match &am.input_mode {
        AliasInputMode::Browse => {
            if let Some(err) = &am.error {
                Line::from(Span::styled(
                    format!("Error: {err}"),
                    state.theme.badge_error(),
                ))
            } else {
                Line::from(Span::styled(
                    "Custom aliases are persisted separately and preserved across updates.",
                    state.theme.muted(),
                ))
            }
        }
        AliasInputMode::Adding => {
            let mut spans = vec![Span::styled("New alias: ", state.theme.title())];
            spans.extend(am.input.render_spans(input_w, true, &state.theme));
            Line::from(spans)
        }
        AliasInputMode::Editing { original } => {
            let prompt = format!("Edit '{original}' -> ");
            let w = (chunks[1].width as usize)
                .saturating_sub(prompt.len() + 2)
                .max(10);
            let mut spans = vec![Span::styled(prompt, state.theme.title())];
            spans.extend(am.input.render_spans(w, true, &state.theme));
            Line::from(spans)
        }
    };
    frame.render_widget(Paragraph::new(input_line), chunks[1]);

    let footer_spans = if am.input_mode == AliasInputMode::Browse {
        vec![
            Span::styled("a ", state.theme.keycap()),
            Span::styled("Add  ", state.theme.muted()),
            Span::styled("e ", state.theme.keycap()),
            Span::styled("Edit  ", state.theme.muted()),
            Span::styled("d ", state.theme.keycap()),
            Span::styled("Remove  ", state.theme.muted()),
            Span::styled("Esc ", state.theme.keycap()),
            Span::styled("Close", state.theme.muted()),
        ]
    } else {
        vec![
            Span::styled("Enter ", state.theme.keycap()),
            Span::styled("Save Alias   ", state.theme.muted()),
            Span::styled("Esc ", state.theme.keycap()),
            Span::styled("Cancel Input", state.theme.muted()),
        ]
    };
    frame.render_widget(Paragraph::new(Line::from(footer_spans)), chunks[2]);
}

fn render_settings_modal(
    frame: &mut Frame<'_>,
    state: &TuiState,
    settings: &SettingsState,
    area: Rect,
) {
    let rect = centered_rect(78, 80, 56, 17, area);
    frame.render_widget(Clear, rect);

    let tab_bar = Line::from(vec![
        Span::styled(
            " [1] Preferences ",
            if settings.tab == 0 {
                state.theme.title()
            } else {
                state.theme.muted()
            },
        ),
        Span::styled("  |  ", state.theme.muted()),
        Span::styled(
            " [2] System Doctor ",
            if settings.tab == 1 {
                state.theme.title()
            } else {
                state.theme.muted()
            },
        ),
        Span::styled("   (Tab / ←→ to switch)", state.theme.muted()),
    ]);

    let outer = Block::default()
        .title(Span::styled(
            " Settings & System Health ",
            state.theme.title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(true))
        .style(state.theme.surface());
    let inner = outer.inner(rect);
    frame.render_widget(outer, rect);

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(2),
            Constraint::Min(6),
            Constraint::Length(2),
        ])
        .split(inner);

    frame.render_widget(Paragraph::new(tab_bar), chunks[0]);

    if settings.tab == 0 {
        let default_browser = state
            .app
            .config
            .browser
            .default
            .as_deref()
            .unwrap_or("Auto (prefer standalone app mode)");
        let isolated = if state.app.config.browser.use_isolated_profiles {
            "Enabled (Chromium apps get dedicated SitePier profile)"
        } else {
            "Disabled (uses standard browser session, untouched on removal)"
        };
        let rows = [
            format!(
                "Terminal Palette Mode  : ◀ {} ▶  ({} native modes)",
                state.theme.name,
                THEME_PRESETS.len()
            ),
            format!("Default Browser        : ◀ {default_browser} ▶"),
            format!("Isolated Profiles      : ◀ {isolated} ▶"),
            format!(
                "Fuzzy Match Threshold  : ◀ {:.2} ▶  (lower = more typo tolerance)",
                state.app.config.search.fuzzy_threshold
            ),
            format!(
                "Remove All SitePier Apps ({} installed) — press Enter",
                state.app.registry.apps.len()
            ),
        ];

        let items: Vec<ListItem<'_>> = rows
            .iter()
            .enumerate()
            .map(|(i, text)| {
                let is_selected = i == settings.selected;
                let st = if i == 4 {
                    state.theme.badge_error()
                } else {
                    state.theme.item_name(is_selected, true)
                };
                ListItem::new(Line::from(Span::styled(format!("  {text}"), st)))
            })
            .collect();

        let list = List::new(items)
            .highlight_style(state.theme.selected_row(true))
            .highlight_symbol("▸");
        let mut ls = ListState::default();
        ls.select(Some(settings.selected));
        frame.render_stateful_widget(list, chunks[1], &mut ls);

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("↑↓ ", state.theme.keycap()),
                Span::styled("Select  ", state.theme.muted()),
                Span::styled("Enter / Space ", state.theme.keycap()),
                Span::styled("Cycle / Activate  ", state.theme.muted()),
                Span::styled("Esc ", state.theme.keycap()),
                Span::styled("Close", state.theme.muted()),
            ])),
            chunks[2],
        );
    } else {
        let doc = state.app.doctor();
        let mut lines = vec![
            Line::from(vec![
                Span::styled("Config: ", state.theme.muted()),
                Span::raw(doc.xdg.config_file().display().to_string()),
            ]),
            Line::from(vec![
                Span::styled("Desktop entries: ", state.theme.muted()),
                Span::raw(doc.xdg.applications_dir.display().to_string()),
            ]),
            Line::from(vec![
                Span::styled("Icon converter: ", state.theme.muted()),
                Span::styled(
                    "Built-in resvg (pure Rust, active)",
                    state.theme.badge_installed(),
                ),
            ]),
            Line::from(vec![
                Span::styled("Detected browsers: ", state.theme.muted()),
                Span::raw(if doc.browsers.is_empty() {
                    "None".to_string()
                } else {
                    doc.browsers
                        .iter()
                        .map(|b| b.display_name())
                        .collect::<Vec<_>>()
                        .join(", ")
                }),
            ]),
            Line::from(""),
        ];
        if doc.health_issues.is_empty() {
            lines.push(Line::from(Span::styled(
                "✓ All system health checks passed.",
                state.theme.badge_installed(),
            )));
        } else {
            lines.push(Line::from(Span::styled(
                "Notices / Issues:",
                state.theme.badge_warning(),
            )));
            for issue in doc.health_issues {
                lines.push(Line::from(format!("  • {issue}")));
            }
        }
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: true }), chunks[1]);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("Tab ", state.theme.keycap()),
                Span::styled("Back to Preferences  ", state.theme.muted()),
                Span::styled("Esc ", state.theme.keycap()),
                Span::styled("Close", state.theme.muted()),
            ])),
            chunks[2],
        );
    }
}

fn render_help_modal(frame: &mut Frame<'_>, state: &TuiState, area: Rect) {
    let rect = centered_rect(72, 76, 54, 17, area);
    frame.render_widget(Clear, rect);
    let kb = &state.app.config.keybindings;
    let lines = vec![
        Line::from(Span::styled("Navigation & Search", state.theme.title())),
        Line::from(format!(
            "  {}        Focus search bar (supports aliases & typos)",
            kb.search
        )),
        Line::from("  ↑ / ↓    Move selection (or j / k when not searching)"),
        Line::from("  Tab      Switch between Available and Installed panels"),
        Line::from("  Enter    Open full Application Details (or Add Custom)"),
        Line::from(""),
        Line::from(Span::styled("Application Actions", state.theme.title())),
        Line::from(format!(
            "  {}        Install or reinstall selected application",
            kb.install
        )),
        Line::from(format!(
            "  {}        Launch selected installed application",
            kb.launch
        )),
        Line::from(format!(
            "  {}        Safely remove selected installed application",
            kb.remove
        )),
        Line::from(format!("  {}        Add a new custom website", kb.add)),
        Line::from(format!(
            "  {}        Edit selected application metadata / browser",
            kb.edit
        )),
        Line::from("  m        Manage custom search aliases for selected app"),
        Line::from(""),
        Line::from(Span::styled(
            "Text Editing (Search, Forms, Aliases)",
            state.theme.title(),
        )),
        Line::from("  Ctrl+A / Ctrl+E / Home / End   Line start / end"),
        Line::from("  Ctrl+← / Ctrl+→                Move by word"),
        Line::from("  Shift+←/→ / Ctrl+Shift+←/→     Select by char / word"),
        Line::from("  Ctrl+U / Ctrl+K                Delete to start / end"),
        Line::from("  Ctrl+W / Ctrl+Bksp / Alt+Bksp  Delete previous word"),
        Line::from("  Ctrl+C / Ctrl+X / Ctrl+V       Copy / Cut / Paste"),
        Line::from("  Ctrl+Z / Ctrl+Y                Undo / Redo"),
        Line::from(""),
        Line::from(Span::styled("Global", state.theme.title())),
        Line::from(format!(
            "  {}        Open Settings, Theme & System Doctor",
            kb.settings
        )),
        Line::from(format!("  {}        Toggle this help screen", kb.help)),
        Line::from("  Esc      Go back / cancel modal / clear search"),
        Line::from(format!("  {}        Quit SitePier cleanly", kb.quit)),
    ];

    let block = Block::default()
        .title(Span::styled(
            " Keyboard Shortcuts (Esc to close) ",
            state.theme.title(),
        ))
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(state.theme.border(true))
        .style(state.theme.surface());
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(block),
        rect,
    );
}

fn truncate(s: &str, max_chars: usize) -> String {
    if s.chars().count() <= max_chars {
        s.to_string()
    } else if max_chars > 1 {
        let mut out: String = s.chars().take(max_chars - 1).collect();
        out.push('…');
        out
    } else {
        s.chars().take(max_chars).collect()
    }
}
