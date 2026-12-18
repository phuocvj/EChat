use ratatui::{
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::{App, AuthField, AuthMode};
use crate::ui::{centered_rect, render_input_line};

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup = centered_rect(54, 17, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" EChat • Welcome ")
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let x = inner.x + 2;
    let w = inner.width.saturating_sub(4);

    // Subtitle
    frame.render_widget(
        Paragraph::new("Fast terminal chat powered by Supabase")
            .style(theme.muted)
            .alignment(Alignment::Center),
        Rect {
            x,
            y: inner.y + 1,
            width: w,
            height: 1,
        },
    );

    // Mode Tabs: [ Login ]  [ Register ]
    let half = w / 2;
    let login_rect = Rect {
        x,
        y: inner.y + 3,
        width: half,
        height: 1,
    };
    let register_rect = Rect {
        x: x + half,
        y: inner.y + 3,
        width: w.saturating_sub(half),
        height: 1,
    };
    app.hitboxes.auth_tab_login = login_rect;
    app.hitboxes.auth_tab_register = register_rect;

    let (login_style, reg_style) = match app.auth_mode {
        AuthMode::Login => (theme.status_normal, theme.muted),
        AuthMode::Register => (theme.muted, theme.status_input),
    };
    frame.render_widget(
        Paragraph::new(Span::styled("   Login   ", login_style)).alignment(Alignment::Center),
        login_rect,
    );
    frame.render_widget(
        Paragraph::new(Span::styled("  Register  ", reg_style)).alignment(Alignment::Center),
        register_rect,
    );

    // Username field
    let user_rect = Rect {
        x,
        y: inner.y + 5,
        width: w,
        height: 3,
    };
    app.hitboxes.auth_user_field = user_rect;
    let user_focused = app.auth_field == AuthField::Username;
    let user_block = Block::default()
        .title(" Username ")
        .borders(Borders::ALL)
        .border_style(if user_focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let user_inner = user_block.inner(user_rect);
    frame.render_widget(user_block, user_rect);
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.auth_username,
            user_inner.width as usize,
            user_focused,
            false,
            "e.g. phuoc_dev (3-24 chars)",
            theme,
        )),
        user_inner,
    );

    // Password field
    let pass_rect = Rect {
        x,
        y: inner.y + 8,
        width: w,
        height: 3,
    };
    app.hitboxes.auth_pass_field = pass_rect;
    let pass_focused = app.auth_field == AuthField::Password;
    let pass_block = Block::default()
        .title(" Password ")
        .borders(Borders::ALL)
        .border_style(if pass_focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let pass_inner = pass_block.inner(pass_rect);
    frame.render_widget(pass_block, pass_rect);
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.auth_password,
            pass_inner.width as usize,
            pass_focused,
            true,
            "min 4 characters",
            theme,
        )),
        pass_inner,
    );

    // Submit button
    let submit_rect = Rect {
        x,
        y: inner.y + 12,
        width: w,
        height: 1,
    };
    app.hitboxes.auth_submit_btn = submit_rect;
    let (btn_text, btn_style) = if app.busy_label.is_some() {
        (" [ Please wait... ] ", theme.status_select)
    } else {
        match app.auth_mode {
            AuthMode::Login => (" [ Sign In (Enter) ] ", theme.status_normal),
            AuthMode::Register => (" [ Create Account (Enter) ] ", theme.status_input),
        }
    };
    frame.render_widget(
        Paragraph::new(Span::styled(btn_text, btn_style)).alignment(Alignment::Center),
        submit_rect,
    );

    // Bottom server config link
    let cfg_rect = Rect {
        x,
        y: inner.y + 14,
        width: w,
        height: 1,
    };
    app.hitboxes.auth_config_btn = cfg_rect;
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("F2", theme.key),
            Span::styled(": switch Login/Register   ", theme.muted),
            Span::styled("F1", theme.key),
            Span::styled(": Supabase config", theme.muted),
        ]))
        .alignment(Alignment::Center),
        cfg_rect,
    );
}
