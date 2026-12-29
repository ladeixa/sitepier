use ratatui::layout::{Constraint, Direction, Layout, Rect};

/// Computed responsive regions of the main SitePier dashboard.
pub struct DashboardAreas {
    pub header: Rect,
    pub search: Rect,
    pub banner: Option<Rect>,
    pub catalog: Rect,
    pub installed: Rect,
    pub inspector: Option<Rect>,
    pub footer: Rect,
}

/// Minimum usable terminal dimensions before rendering the compact resize notice.
pub const MIN_WIDTH: u16 = 52;
pub const MIN_HEIGHT: u16 = 15;

/// Compute responsive Material-inspired dashboard regions for any terminal size.
pub fn compute_dashboard(area: Rect, has_banner: bool) -> DashboardAreas {
    let banner_height = if has_banner { 2 } else { 0 };
    let vertical = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),             // Header
            Constraint::Length(3),             // Search bar
            Constraint::Length(banner_height), // Notification / progress banner
            Constraint::Min(7),                // Main content body
            Constraint::Length(2),             // Footer shortcut bar
        ])
        .split(area);

    let header = vertical[0];
    let search = vertical[1];
    let banner = if has_banner { Some(vertical[2]) } else { None };
    let body = vertical[3];
    let footer = vertical[4];

    // Wide layout (>= 96 cols): two-column split with live right-hand inspector.
    if area.width >= 96 {
        let cols = Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Percentage(58), Constraint::Percentage(42)])
            .split(body);

        let left_rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(60), Constraint::Percentage(40)])
            .split(cols[0]);

        DashboardAreas {
            header,
            search,
            banner,
            catalog: left_rows[0],
            installed: left_rows[1],
            inspector: Some(cols[1]),
            footer,
        }
    } else {
        // Compact / narrow layout: single-column stacked Catalog + Installed panes.
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Percentage(62), Constraint::Percentage(38)])
            .split(body);

        DashboardAreas {
            header,
            search,
            banner,
            catalog: rows[0],
            installed: rows[1],
            inspector: None,
            footer,
        }
    }
}

/// Center a modal rectangle cleanly inside `area`, clamped so it never overflows small terminals.
pub fn centered_rect(percent_x: u16, percent_y: u16, min_w: u16, min_h: u16, area: Rect) -> Rect {
    let target_w = ((area.width as u32 * percent_x as u32) / 100)
        .max(min_w as u32)
        .min(area.width.saturating_sub(2) as u32) as u16;
    let target_h = ((area.height as u32 * percent_y as u32) / 100)
        .max(min_h as u32)
        .min(area.height.saturating_sub(2) as u32) as u16;

    let x = area.x + area.width.saturating_sub(target_w) / 2;
    let y = area.y + area.height.saturating_sub(target_h) / 2;
    Rect::new(x, y, target_w, target_h)
}
