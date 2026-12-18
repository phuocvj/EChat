use ratatui::{
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::{App, SetupField};
use crate::ui::{centered_rect, render_input_line};

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup = centered_rect(68, 17, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" EChat • Supabase Server Setup ")
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let x = inner.x + 2;
    let w = inner.width.saturating_sub(4);

    // Intro text
    let intro = Paragraph::new(vec![
        Line::from(vec![
            Span::styled("Connect to your ", theme.muted),
            Span::styled("Supabase", theme.accent),
            Span::styled(" project (Settings -> API).", theme.muted),
        ]),
        Line::from(vec![
            Span::styled("Make sure ", theme.muted),
            Span::styled("supabase/schema.sql", theme.key),
            Span::styled(" has been run once in SQL Editor.", theme.muted),
        ]),
    ]);
    frame.render_widget(
        intro,
        Rect {
            x,
            y: inner.y + 1,
            width: w,
            height: 2,
        },
    );

    // URL input box
    let url_rect = Rect {
        x,
        y: inner.y + 4,
        width: w,
        height: 3,
    };
    app.hitboxes.setup_url_field = url_rect;
    let url_focused = app.setup_field == SetupField::Url;
    let url_block = Block::default()
        .title(" Supabase Project URL ")
        .borders(Borders::ALL)
        .border_style(if url_focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let url_inner = url_block.inner(url_rect);
    frame.render_widget(url_block, url_rect);
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.setup_url,
            url_inner.width as usize,
            url_focused,
            false,
            "https://xxxxxxxxxxxx.supabase.co",
            theme,
        )),
        url_inner,
    );

    // Anon Key input box
    let key_rect = Rect {
        x,
        y: inner.y + 8,
        width: w,
        height: 3,
    };
    app.hitboxes.setup_key_field = key_rect;
    let key_focused = app.setup_field == SetupField::AnonKey;
    let key_block = Block::default()
        .title(" Supabase Anon Public Key ")
        .borders(Borders::ALL)
        .border_style(if key_focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let key_inner = key_block.inner(key_rect);
    frame.render_widget(key_block, key_rect);
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.setup_key,
            key_inner.width as usize,
            key_focused,
            false,
            "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9...",
            theme,
        )),
        key_inner,
    );

    // Connect button
    let btn_rect = Rect {
        x,
        y: inner.y + 12,
        width: w,
        height: 1,
    };
    app.hitboxes.setup_submit_btn = btn_rect;
    let btn_label = if app.busy_label.is_some() {
        " [ Connecting... ] "
    } else {
        " [ Connect & Save to echat.toml ] "
    };
    frame.render_widget(
        Paragraph::new(Span::styled(btn_label, theme.status_input)).alignment(Alignment::Center),
        btn_rect,
    );

    let hint_rect = Rect {
        x,
        y: inner.y + 14,
        width: w,
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(format!("Config file: {}", app.config_path.display()))
            .style(theme.muted)
            .alignment(Alignment::Center),
        hint_rect,
    );
}
