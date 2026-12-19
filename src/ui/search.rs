use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::App;
use crate::models::UserRelation;
use crate::ui::{centered_rect, render_input_line};

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup = centered_rect(62, 19, area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(Line::from(Span::styled(" Search Users & Add Friends ", theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [input_area, sep_area, list_area, footer_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(3),
        Constraint::Length(1),
    ])
    .areas(inner);

    let input_block = Block::default()
        .title(Span::styled(" Username filter (leave empty to browse all) ", theme.title))
        .borders(Borders::ALL)
        .border_style(theme.border);
    let input_inner = input_block.inner(input_area);
    frame.render_widget(input_block, input_area);
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.search_input,
            input_inner.width as usize,
            true,
            false,
            "Type username...",
            theme,
        )),
        input_inner,
    );

    let status_hdr = if app.search_loading {
        " Searching Supabase... ".to_string()
    } else {
        format!(" Results ({}) ", app.search_results.len())
    };
    frame.render_widget(Paragraph::new(status_hdr).style(theme.muted), sep_area);

    app.hitboxes.search_results_area = list_area;

    if app.search_results.is_empty() {
        let msg = if app.search_loading {
            "Loading..."
        } else {
            "No matching users found"
        };
        frame.render_widget(
            Paragraph::new(msg)
                .style(theme.muted)
                .alignment(Alignment::Center),
            list_area,
        );
    } else {
        let max_rows = list_area.height as usize;
        let scroll = if app.search_selected >= max_rows {
            app.search_selected + 1 - max_rows
        } else {
            0
        };

        let w = list_area.width as usize;
        let mut lines = Vec::new();
        for (idx, user) in app
            .search_results
            .iter()
            .enumerate()
            .skip(scroll)
            .take(max_rows)
        {
            let selected = idx == app.search_selected;
            let row_style = if selected {
                theme.selected_row
            } else {
                theme.text
            };
            let dot = if user.is_online { "●" } else { "○" };
            let dot_style = if user.is_online {
                theme.success
            } else {
                theme.muted
            };

            let (badge_text, badge_style) = match user.relation {
                UserRelation::None => ("[+ Add Friend]", theme.accent),
                UserRelation::Outgoing => ("[Pending]", theme.warning),
                UserRelation::Incoming => ("[Accept Req]", theme.success),
                UserRelation::Friends => ("[Friends • Chat]", theme.muted),
            };

            let left = format!(" @{}", user.username);
            let pad = w.saturating_sub(2 + left.chars().count() + badge_text.len() + 1);
            lines.push(Line::from(vec![
                Span::styled(if selected { "▌" } else { " " }, theme.accent),
                Span::styled(dot, dot_style),
                Span::styled(left, row_style),
                Span::styled(" ".repeat(pad), row_style),
                Span::styled(badge_text, badge_style),
                Span::styled(" ", row_style),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), list_area);
    }

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("↑/↓", theme.key),
            Span::styled(": select   ", theme.muted),
            Span::styled("Enter", theme.key),
            Span::styled(": add / accept / chat   ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": close", theme.muted),
        ]))
        .alignment(Alignment::Center),
        footer_area,
    );
}
