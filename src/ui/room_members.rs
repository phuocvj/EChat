use chrono::Local;
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::{App, MembersTab};
use crate::ui::centered_rect;

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let is_owner = app.active_room().is_some_and(|r| r.is_owner);
    let popup = centered_rect(68, 19, area);

    let title = match app.active_room() {
        Some(r) => {
            if let Some(code) = &r.invite_code {
                format!(
                    "{} [Mã: {}] • {}/{} TV ({} online)",
                    r.name, code, r.member_count, r.max_members, r.online_count
                )
            } else {
                format!(
                    "{} • {}/{} thành viên ({} online)",
                    r.name, r.member_count, r.max_members, r.online_count
                )
            }
        }
        None => "Thành viên phòng".to_string(),
    };

    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(Line::from(Span::styled(format!(" {title} "), theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let (list_area, footer_area) = if is_owner {
        let [tabs_area, sep_area, list, footer] = Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(3),
            Constraint::Length(1),
        ])
        .areas(inner);

        let (m_style, b_style) = match app.room_members_tab {
            MembersTab::Members => (theme.status_normal, theme.muted),
            MembersTab::Banned => (theme.muted, theme.status_select),
        };
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" "),
                Span::styled(format!(" Thành viên ({}) ", app.room_members.len()), m_style),
                Span::raw("   "),
                Span::styled(format!(" Đã Ban ({}) ", app.room_bans.len()), b_style),
                Span::raw("   "),
                Span::styled("[Chủ phòng]", theme.warning),
            ])),
            tabs_area,
        );
        frame.render_widget(
            Paragraph::new("─".repeat(sep_area.width as usize)).style(theme.muted),
            sep_area,
        );
        (list, footer)
    } else {
        let [list, footer] =
            Layout::vertical([Constraint::Min(3), Constraint::Length(1)]).areas(inner);
        (list, footer)
    };

    app.hitboxes.room_members_list_area = list_area;

    if app.room_members_loading && app.room_members.is_empty() {
        frame.render_widget(
            Paragraph::new("Đang tải danh sách...")
                .style(theme.muted)
                .alignment(Alignment::Center),
            list_area,
        );
    } else if is_owner && app.room_members_tab == MembersTab::Banned {
        render_banned_list(frame, list_area, app);
    } else {
        render_members_list(frame, list_area, app);
    }

    let footer_spans = if is_owner {
        match app.room_members_tab {
            MembersTab::Members => vec![
                Span::styled("M", theme.key),
                Span::styled(": Mute  ", theme.muted),
                Span::styled("K", theme.key),
                Span::styled(": Xóa  ", theme.muted),
                Span::styled("B", theme.key),
                Span::styled(": Ban  ", theme.muted),
                Span::styled("Enter", theme.key),
                Span::styled(": KB/DM  ", theme.muted),
                Span::styled("Tab", theme.key),
                Span::styled(": Đã Ban  ", theme.muted),
                Span::styled("Esc", theme.key),
                Span::styled(": Đóng", theme.muted),
            ],
            MembersTab::Banned => vec![
                Span::styled("U/Enter", theme.key),
                Span::styled(": Gỡ Ban   ", theme.muted),
                Span::styled("Tab", theme.key),
                Span::styled(": Thành viên   ", theme.muted),
                Span::styled("Esc", theme.key),
                Span::styled(": Đóng", theme.muted),
            ],
        }
    } else {
        vec![
            Span::styled("j/k", theme.key),
            Span::styled(": chọn   ", theme.muted),
            Span::styled("Enter", theme.key),
            Span::styled(": kết bạn / chat riêng   ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": đóng", theme.muted),
        ]
    };

    frame.render_widget(
        Paragraph::new(Line::from(footer_spans)).alignment(Alignment::Center),
        footer_area,
    );
}

fn render_members_list(frame: &mut Frame, list_area: Rect, app: &App) {
    let theme = &app.theme;
    if app.room_members.is_empty() {
        frame.render_widget(
            Paragraph::new("Chưa có thành viên nào trong phòng này")
                .style(theme.muted)
                .alignment(Alignment::Center),
            list_area,
        );
        return;
    }

    let max_rows = list_area.height as usize;
    let scroll = if app.room_members_selected >= max_rows {
        app.room_members_selected + 1 - max_rows
    } else {
        0
    };

    let w = list_area.width as usize;
    let mut lines = Vec::new();
    for (idx, m) in app
        .room_members
        .iter()
        .enumerate()
        .skip(scroll)
        .take(max_rows)
    {
        let selected = idx == app.room_members_selected;
        let row_style = if selected {
            theme.selected_row
        } else {
            theme.text
        };
        let dot = if m.is_online { "●" } else { "○" };
        let dot_style = if m.is_online {
            theme.success
        } else {
            theme.muted
        };

        let role_tag = if m.is_owner {
            " [Chủ phòng]"
        } else if m.is_muted {
            " [MUTED]"
        } else {
            ""
        };
        let role_style = if m.is_owner {
            theme.warning
        } else {
            theme.error
        };

        let (badge_text, badge_style) = match m.relation.as_str() {
            "self" => ("[Bạn]", theme.accent),
            "friends" => ("[Bạn bè • Chat]", theme.success),
            "outgoing" => ("[Đã gửi KB]", theme.warning),
            "incoming" => ("[Chấp nhận KB]", theme.success),
            _ => ("[+ Kết bạn]", theme.accent),
        };

        let left = format!(" @{}", m.username);
        let used = 2 + left.chars().count() + role_tag.chars().count() + badge_text.chars().count() + 1;
        let pad = w.saturating_sub(used);

        let mut spans = vec![
            Span::styled(if selected { "▌" } else { " " }, theme.accent),
            Span::styled(dot, dot_style),
            Span::styled(left, row_style),
        ];
        if !role_tag.is_empty() {
            spans.push(Span::styled(role_tag, role_style));
        }
        spans.push(Span::styled(" ".repeat(pad), row_style));
        spans.push(Span::styled(badge_text, badge_style));
        spans.push(Span::styled(" ", row_style));
        lines.push(Line::from(spans));
    }
    frame.render_widget(Paragraph::new(lines), list_area);
}

fn render_banned_list(frame: &mut Frame, list_area: Rect, app: &App) {
    let theme = &app.theme;
    if app.room_bans.is_empty() {
        frame.render_widget(
            Paragraph::new("Không có thành viên nào bị BAN trong phòng này")
                .style(theme.muted)
                .alignment(Alignment::Center),
            list_area,
        );
        return;
    }

    let max_rows = list_area.height as usize;
    let scroll = if app.room_members_selected >= max_rows {
        app.room_members_selected + 1 - max_rows
    } else {
        0
    };

    let w = list_area.width as usize;
    let mut lines = Vec::new();
    for (idx, b) in app
        .room_bans
        .iter()
        .enumerate()
        .skip(scroll)
        .take(max_rows)
    {
        let selected = idx == app.room_members_selected;
        let row_style = if selected {
            theme.selected_row
        } else {
            theme.text
        };
        let ts = b
            .banned_at
            .with_timezone(&Local)
            .format("%m-%d %H:%M")
            .to_string();
        let left = format!(" @{}", b.username);
        let right = format!("[BANNED {ts}]");
        let pad = w.saturating_sub(2 + left.chars().count() + right.len() + 1);

        lines.push(Line::from(vec![
            Span::styled(if selected { "▌" } else { " " }, theme.accent),
            Span::styled("✖", theme.error),
            Span::styled(left, row_style),
            Span::styled(" ".repeat(pad), row_style),
            Span::styled(right, theme.error),
            Span::styled(" ", row_style),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), list_area);
}
