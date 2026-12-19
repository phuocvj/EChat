use ratatui::{
    layout::{Alignment, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::App;
use crate::ui::centered_rect;

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup_w = 62u16.min(area.width.saturating_sub(2).max(46));
    let popup_h = 13u16.min(area.height.saturating_sub(2).max(11));
    let popup = centered_rect(popup_w, popup_h, area);
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(Line::from(Span::styled(" 🗑 Xóa tin nhắn ", theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(theme.error);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    app.hitboxes.delete_btn_for_me = Rect::default();
    app.hitboxes.delete_btn_for_all = Rect::default();
    app.hitboxes.delete_btn_cancel = Rect::default();

    let preview_raw = app
        .delete_target
        .as_ref()
        .map(|t| t.preview.as_str())
        .unwrap_or("Tin nhắn");
    let max_preview = inner.width.saturating_sub(14) as usize;
    let preview: String = if preview_raw.chars().count() > max_preview {
        let mut s: String = preview_raw
            .chars()
            .take(max_preview.saturating_sub(1))
            .collect();
        s.push('…');
        s
    } else {
        preview_raw.to_string()
    };

    // Row 0: message preview
    let preview_rect = Rect {
        x: inner.x + 1,
        y: inner.y + 1,
        width: inner.width.saturating_sub(2),
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Tin nhắn: ", theme.muted),
            Span::styled(preview, theme.text),
        ])),
        preview_rect,
    );

    // Option 1: Xóa ở phía tôi
    let opt1_rect = Rect {
        x: inner.x + 1,
        y: inner.y + 3,
        width: inner.width.saturating_sub(2),
        height: 2,
    };
    app.hitboxes.delete_btn_for_me = opt1_rect;
    let opt1_selected = app.delete_choice == 0;
    let opt1_title_style = if opt1_selected {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Rgb(120, 195, 255))
            .add_modifier(Modifier::BOLD)
    } else {
        theme.accent
    };
    let opt1_lines = vec![
        Line::from(Span::styled(
            format!(
                "{} [1] Xóa ở phía tôi ",
                if opt1_selected { " ▸" } else { "  " }
            ),
            opt1_title_style,
        )),
        Line::from(Span::styled(
            "     Chỉ ẩn ở màn hình của bạn, người khác vẫn thấy.",
            theme.muted,
        )),
    ];
    frame.render_widget(Paragraph::new(opt1_lines), opt1_rect);

    // Option 2: Xóa tất cả mọi người
    let opt2_rect = Rect {
        x: inner.x + 1,
        y: inner.y + 6,
        width: inner.width.saturating_sub(2),
        height: 2,
    };
    app.hitboxes.delete_btn_for_all = opt2_rect;
    let opt2_selected = app.delete_choice == 1;
    let opt2_title_style = if opt2_selected {
        Style::default()
            .fg(Color::White)
            .bg(Color::Rgb(190, 48, 56))
            .add_modifier(Modifier::BOLD)
    } else {
        theme.error
    };
    let opt2_lines = vec![
        Line::from(Span::styled(
            format!(
                "{} [2] Xóa tất cả mọi người ",
                if opt2_selected { " ▸" } else { "  " }
            ),
            opt2_title_style,
        )),
        Line::from(Span::styled(
            "     Xóa vĩnh viễn cho tất cả mọi người trong cuộc trò chuyện.",
            theme.muted,
        )),
    ];
    frame.render_widget(Paragraph::new(opt2_lines), opt2_rect);

    // Footer bar: hint + clickable Cancel
    let footer_y = inner.y + inner.height.saturating_sub(1);
    let cancel_label = " [ Hủy (Esc) ] ";
    let cancel_w = cancel_label.chars().count() as u16;
    let cancel_rect = Rect {
        x: inner.x + inner.width.saturating_sub(cancel_w + 1),
        y: footer_y,
        width: cancel_w.min(inner.width),
        height: 1,
    };
    app.hitboxes.delete_btn_cancel = cancel_rect;

    let hint_rect = Rect {
        x: inner.x + 1,
        y: footer_y,
        width: inner.width.saturating_sub(cancel_w + 3),
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("↑/↓", theme.key),
            Span::styled(" chọn • ", theme.muted),
            Span::styled("Enter", theme.key),
            Span::styled(" xóa • ", theme.muted),
            Span::styled("Click", theme.key),
            Span::styled(" vào lựa chọn", theme.muted),
        ])),
        hint_rect,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(cancel_label, theme.muted)).alignment(Alignment::Right),
        cancel_rect,
    );
}
