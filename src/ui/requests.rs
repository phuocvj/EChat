use chrono::Local;
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::{App, RequestsTab};
use crate::ui::centered_rect;

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup = centered_rect(58, 16, area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(Line::from(Span::styled(" Friend Requests ", theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [tabs_area, sep_area, list_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(inner);

    let in_count = app.overview.incoming_requests.len();
    let out_count = app.overview.outgoing_requests.len();
    let (in_style, out_style) = match app.requests_tab {
        RequestsTab::Incoming => (theme.status_normal, theme.muted),
        RequestsTab::Outgoing => (theme.muted, theme.status_select),
    };

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::raw(" "),
            Span::styled(format!(" Incoming ({in_count}) "), in_style),
            Span::raw("   "),
            Span::styled(format!(" Outgoing ({out_count}) "), out_style),
        ])),
        tabs_area,
    );

    frame.render_widget(
        Paragraph::new("─".repeat(sep_area.width as usize)).style(theme.muted),
        sep_area,
    );

    app.hitboxes.requests_list_area = list_area;
    let items = app.current_requests();

    if items.is_empty() {
        let msg = match app.requests_tab {
            RequestsTab::Incoming => "No incoming friend requests",
            RequestsTab::Outgoing => "No outgoing pending requests",
        };
        frame.render_widget(
            Paragraph::new(msg)
                .style(theme.muted)
                .alignment(Alignment::Center),
            list_area,
        );
    } else {
        let w = list_area.width as usize;
        let max_rows = list_area.height as usize;
        let mut lines = Vec::new();
        for (idx, req) in items.iter().enumerate().take(max_rows) {
            let selected = idx == app.requests_selected;
            let row_style = if selected {
                theme.selected_row
            } else {
                theme.text
            };
            let ts = req
                .created_at
                .with_timezone(&Local)
                .format("%m-%d %H:%M")
                .to_string();
            let left = format!(" @{}", req.username);
            let pad = w.saturating_sub(1 + left.chars().count() + ts.len() + 2);
            lines.push(Line::from(vec![
                Span::styled(if selected { "▌" } else { " " }, theme.accent),
                Span::styled(left, row_style),
                Span::styled(" ".repeat(pad), row_style),
                Span::styled(ts, theme.muted),
                Span::styled(" ", row_style),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), list_area);
    }

    let footer_line = match app.requests_tab {
        RequestsTab::Incoming => Line::from(vec![
            Span::styled("a/Enter", theme.key),
            Span::styled(": accept   ", theme.muted),
            Span::styled("x", theme.key),
            Span::styled(": decline   ", theme.muted),
            Span::styled("Tab", theme.key),
            Span::styled(": tab   ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": close", theme.muted),
        ]),
        RequestsTab::Outgoing => Line::from(vec![
            Span::styled("x", theme.key),
            Span::styled(": cancel request   ", theme.muted),
            Span::styled("Tab", theme.key),
            Span::styled(": tab   ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": close", theme.muted),
        ]),
    };
    frame.render_widget(
        Paragraph::new(footer_line).alignment(Alignment::Center),
        footer_area,
    );
}
