use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::App;
use crate::config::ChatUiStyle;
use crate::ui::centered_rect;

struct SettingRow<'a> {
    badge: &'a str,
    badge_accent: bool,
    label: &'a str,
    description: &'a str,
    dimmed: bool,
}

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup = centered_rect(74.min(area.width.saturating_sub(2).max(52)), 25, area);

    app.hitboxes.settings_list_area = Rect::default();
    app.hitboxes.settings_btn_test = Rect::default();

    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(Line::from(Span::styled(" Cài Đặt Giao Diện & Thông Báo (Settings) ", theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [list_area, test_area, info_area, footer_area] = Layout::vertical([
        Constraint::Length(16),
        Constraint::Length(3),
        Constraint::Min(1),
        Constraint::Length(1),
    ])
    .areas(inner);

    let s = &app.settings;
    let master_off = !s.notifications_enabled;

    let rows = [
        SettingRow {
            badge: match s.chat_ui_style {
                ChatUiStyle::Modern => "[2 BÊN]",
                ChatUiStyle::Basic => "[1 BÊN]",
            },
            badge_accent: true,
            label: match s.chat_ui_style {
                ChatUiStyle::Modern => "Giao diện chat: Hiện đại (người gửi bên trái, mình bên phải)",
                ChatUiStyle::Basic => "Giao diện chat: Cơ bản (tất cả cùng 1 bên trái)",
            },
            description: "Nhấn phím nhanh u ở ngoài chat hoặc click [🎨...] dưới thanh trạng thái để đổi",
            dimmed: false,
        },
        SettingRow {
            badge: if s.notifications_enabled { "[✓ BẬT]" } else { "[✗ TẮT]" },
            badge_accent: s.notifications_enabled,
            label: if cfg!(target_os = "macos") {
                "Thông báo màn hình (macOS Notification)"
            } else {
                "Thông báo màn hình (Windows Toast)"
            },
            description: "Bật / tắt toàn bộ thông báo nổi góc màn hình khi có tin nhắn mới",
            dimmed: false,
        },
        SettingRow {
            badge: if s.notify_only_when_hidden { "[✓ BẬT]" } else { "[✗ TẮT]" },
            badge_accent: s.notify_only_when_hidden,
            label: "Chỉ gửi khi EChat đang chạy ẩn / thu nhỏ",
            description: if s.notify_only_when_hidden {
                "Đang bật: chỉ hiện Toast khi chuyển sang cửa sổ khác hoặc thu nhỏ EChat"
            } else {
                "Đang tắt: luôn hiện Toast kể cả khi đang mở cửa sổ EChat"
            },
            dimmed: master_off,
        },
        SettingRow {
            badge: if s.notify_sound { "[✓ BẬT]" } else { "[✗ TẮT]" },
            badge_accent: s.notify_sound,
            label: "Âm thanh thông báo",
            description: if cfg!(target_os = "macos") {
                "Phát âm thanh mặc định của macOS khi thông báo xuất hiện"
            } else {
                "Phát âm thanh mặc định của Windows khi thông báo xuất hiện"
            },
            dimmed: master_off,
        },
        SettingRow {
            badge: if s.notify_dm { "[✓ BẬT]" } else { "[✗ TẮT]" },
            badge_accent: s.notify_dm,
            label: "Tin nhắn cá nhân 1-1 (DM) & Lời mời kết bạn",
            description: "Nhận thông báo khi bạn bè nhắn tin hoặc có lời mời kết bạn mới",
            dimmed: master_off,
        },
        SettingRow {
            badge: if s.notify_servers { "[✓ BẬT]" } else { "[✗ TẮT]" },
            badge_accent: s.notify_servers,
            label: "Máy chủ cộng đồng (Máy chủ 1 - 10)",
            description: "Nhận thông báo khi có tin nhắn mới trong máy chủ bạn đã tham gia",
            dimmed: master_off,
        },
        SettingRow {
            badge: if s.notify_private { "[✓ BẬT]" } else { "[✗ TẮT]" },
            badge_accent: s.notify_private,
            label: "Phòng chat Private",
            description: "Nhận thông báo khi có tin nhắn mới trong các phòng riêng của bạn",
            dimmed: master_off,
        },
        SettingRow {
            badge: if s.notify_friend_presence { "[✓ BẬT]" } else { "[✗ TẮT]" },
            badge_accent: s.notify_friend_presence,
            label: "Trạng thái bạn bè (Online / Offline)",
            description: "Gửi thông báo ngay khi bạn bè chuyển sang Online hoặc Offline",
            dimmed: master_off,
        },
    ];

    app.hitboxes.settings_list_area = list_area;

    let mut lines: Vec<Line<'static>> = Vec::with_capacity(16);
    for (idx, row) in rows.iter().enumerate() {
        let selected = idx == app.settings_selected;
        let toggle_style = if row.dimmed {
            theme.muted
        } else if idx == 0 {
            theme.accent
        } else if row.badge_accent {
            theme.success
        } else {
            theme.error
        };
        let label_style = if selected {
            theme.selected_row
        } else if row.dimmed {
            theme.muted
        } else {
            theme.text
        };

        lines.push(Line::from(vec![
            Span::styled(if selected { "▌ " } else { "  " }, theme.accent),
            Span::styled(row.badge.to_string(), toggle_style),
            Span::raw("  "),
            Span::styled(row.label.to_string(), label_style),
        ]));
        lines.push(Line::from(vec![
            Span::raw("           "),
            Span::styled(row.description.to_string(), theme.muted),
        ]));
    }
    frame.render_widget(Paragraph::new(lines), list_area);

    // Clickable test notification button
    let btn_y = test_area.y + 1;
    let btn_rect = Rect {
        x: test_area.x + 2,
        y: btn_y,
        width: test_area.width.saturating_sub(4),
        height: 1,
    };
    app.hitboxes.settings_btn_test = btn_rect;
    frame.render_widget(
        Paragraph::new(Span::styled(
            if cfg!(target_os = "macos") {
                " [ t / Click: Gửi thông báo thử ra góc màn hình macOS ] "
            } else {
                " [ t / Click: Gửi thông báo thử ra góc màn hình Windows ] "
            },
            theme.status_input,
        ))
        .alignment(Alignment::Center),
        btn_rect,
    );

    // Persistence note
    frame.render_widget(
        Paragraph::new(if cfg!(target_os = "macos") {
            "Cài đặt tự động lưu vào ~/Library/Application Support/echat/settings.toml"
        } else {
            "Cài đặt tự động lưu vào %APPDATA%\\echat\\settings.toml"
        })
            .style(theme.muted)
            .alignment(Alignment::Center),
        info_area,
    );

    // Footer hints
    let footer = Line::from(vec![
        Span::styled("↑/↓", theme.key),
        Span::styled(": chọn  ", theme.muted),
        Span::styled("Space/Enter/Click", theme.key),
        Span::styled(": bật/tắt  ", theme.muted),
        Span::styled("t", theme.key),
        Span::styled(": gửi thử  ", theme.muted),
        Span::styled("Esc", theme.key),
        Span::styled(": đóng", theme.muted),
    ]);
    frame.render_widget(
        Paragraph::new(footer).alignment(Alignment::Center),
        footer_area,
    );
}
