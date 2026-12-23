use ratatui::{
    layout::Rect,
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use crate::app::{App, ChatFocus, Overlay, Screen, SidebarTab, UpdateState};
use crate::config::ChatUiStyle;

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    app.hitboxes.status_update_badge = Rect::default();
    app.hitboxes.status_notify_badge = Rect::default();
    app.hitboxes.status_ui_style_badge = Rect::default();
    app.hitboxes.status_help_badge = Rect::default();

    let (mode_text, mode_style, hints) = if app.show_update_modal {
        (
            "UPDATE",
            theme.status_select,
            "Enter: update / restart  Esc: close",
        )
    } else {
        match app.screen {
            Screen::Setup => (
                "SETUP",
                theme.status_select,
                "Tab: switch field  Enter: connect & save  Esc: cancel",
            ),
            Screen::Auth => (
                "AUTH",
                theme.status_input,
                if cfg!(target_os = "macos") {
                    "Tab: ô nhập  Ctrl+T: Login/Register  Enter: gửi  Ctrl+S: server  Ctrl+U: update"
                } else {
                    "Tab: field  F2: Login/Register  Enter: submit  F1: server  F3: update"
                },
            ),
            Screen::Chat => match &app.overlay {
                Overlay::Effects(_) => ("HIỆU ỨNG", theme.status_select, "↑/↓: chọn   Enter/Click: áp dụng   Esc: đóng"),
                Overlay::Help => ("HELP", theme.status_help, "any key or click: close"),
                Overlay::Confirm(_) => (
                    "CONFIRM",
                    theme.status_select,
                    "y/Enter: confirm  n/Esc: cancel",
                ),
                Overlay::Search => (
                    "SEARCH",
                    theme.status_select,
                    "Type to search  ↑↓: select  Enter: add/chat  Esc: close",
                ),
                Overlay::Requests => (
                    "REQUESTS",
                    theme.status_select,
                    "Tab: incoming/outgoing  a/Enter: accept  x: decline  Esc: close",
                ),
                Overlay::RoomMembers => (
                    "MEMBERS",
                    theme.status_select,
                    "j/k: select  M: mute  K: kick  B: ban  Tab: bans  Enter: KB/DM  Esc: close",
                ),
                Overlay::CreatePrivateRoom => (
                    "NEW ROOM",
                    theme.status_input,
                    "Tab: field  Enter: create private room  Esc: cancel",
                ),
                Overlay::JoinPrivateRoom => (
                    "JOIN CODE",
                    theme.status_input,
                    "Type 6-char code  Enter: join room  Esc: cancel",
                ),
                Overlay::SetAnnouncement => (
                    "ANNOUNCE",
                    theme.status_select,
                    "Enter: pin announcement on top (empty clears)  Esc: cancel",
                ),
                Overlay::SendImages => (
                    "PHOTOS",
                    theme.status_input,
                    if cfg!(target_os = "macos") {
                        "Ctrl+O: chọn tối đa 9 ảnh  ⌫/Ctrl+D: bỏ  Enter: gửi  Esc: huỷ"
                    } else {
                        "Ctrl+O: pick up to 9 photos  Del: remove  Enter: send  Esc: cancel"
                    },
                ),
                Overlay::ImageViewer => (
                    "GALLERY",
                    theme.status_select,
                    "+/-/Click: zoom  0: 100%  ←/→: đổi ảnh/pan  d: tải gốc  D: tải tất cả  o: mở ngoài  Esc: đóng",
                ),
                Overlay::SendFiles => (
                    "FILES",
                    theme.status_input,
                    if cfg!(target_os = "macos") {
                        "Ctrl+O: chọn file (tối đa 5)  ⌫/Ctrl+D: bỏ  Enter: gửi  Esc: huỷ"
                    } else {
                        "Ctrl+O: pick docs (max 5)  Del: remove  Enter: send  Esc: cancel"
                    },
                ),
                Overlay::MyFiles => (
                    "STORAGE",
                    theme.status_select,
                    if cfg!(target_os = "macos") {
                        "↑/↓: chọn  x/⌫: xóa dọn bộ nhớ  d: tải  o: mở  r: làm mới  Esc: đóng"
                    } else {
                        "↑/↓: select  x/Del: delete & free space  d: download  o: open  r: refresh  Esc: close"
                    },
                ),
                Overlay::Settings => (
                    "SETTINGS",
                    theme.status_select,
                    if cfg!(target_os = "macos") {
                        "↑/↓: chọn  Space/Enter/Click: bật/tắt  t: gửi thử  Esc: đóng"
                    } else {
                        "↑/↓: select  Space/Enter/Click: toggle  t: test toast  Esc: close"
                    },
                ),
                Overlay::DeleteMessage => (
                    "DELETE",
                    theme.status_select,
                    "1/2 hoặc ↑/↓: chọn phạm vi xóa  Enter/Click: xóa  Esc: hủy",
                ),
                Overlay::SocialMenu(_) => (
                    "SOCIAL MENU",
                    theme.status_help,
                    "↑/↓: chọn chức năng  Enter/Click: thực hiện  Esc/F2: đóng",
                ),
                Overlay::None => match app.chat_focus {
                    ChatFocus::Composer => ("INSERT", theme.status_input, ""),
                    ChatFocus::Sidebar => match app.sidebar_tab {
                        SidebarTab::Friends => ("NORMAL", theme.status_normal, ""),
                        SidebarTab::Rooms => ("SERVERS", theme.status_normal, ""),
                        SidebarTab::Private => ("PRIVATE", theme.status_normal, ""),
                        SidebarTab::Social => ("SOCIAL", theme.status_help, ""),
                    },
                },
            },
        }
    };

    let mut spans = vec![
        Span::styled(format!(" {mode_text} "), mode_style),
        Span::raw(" "),
    ];

    if let Some(session) = &app.session {
        let dot = if app.connected { "●" } else { "○" };
        let dot_style = if app.connected {
            theme.success
        } else {
            theme.warning
        };
        spans.push(Span::styled(dot, dot_style));
        spans.push(Span::raw(" "));
        spans.push(Span::styled(format!("@{}", session.username), theme.text));
        spans.push(Span::raw(" "));

        // Clickable notification toggle badge [🔔] / [🔕]
        let used_x: u16 = spans.iter().map(|s| s.width() as u16).sum();
        let (bell_label, bell_style) = if app.settings.notifications_enabled {
            ("[🔔ON]", theme.success)
        } else {
            ("[🔕OFF]", theme.muted)
        };
        let bell_span = Span::styled(bell_label, bell_style);
        let bell_w = bell_span.width() as u16;
        app.hitboxes.status_notify_badge = Rect {
            x: area.x + used_x,
            y: area.y,
            width: bell_w,
            height: 1,
        };
        spans.push(bell_span);
        spans.push(Span::raw(" "));

        // Clickable UI layout toggle pill [🎨Hiện đại] / [🎨Cơ bản]
        let ui_x: u16 = spans.iter().map(|s| s.width() as u16).sum();
        let (ui_label, ui_style) = match app.settings.chat_ui_style {
            ChatUiStyle::Modern => ("[🎨2bên]", theme.accent),
            ChatUiStyle::Basic => ("[🎨1bên]", theme.muted),
        };
        let ui_span = Span::styled(ui_label, ui_style);
        let ui_w = ui_span.width() as u16;
        app.hitboxes.status_ui_style_badge = Rect {
            x: area.x + ui_x,
            y: area.y,
            width: ui_w,
            height: 1,
        };
        spans.push(ui_span);
        spans.push(Span::raw("  "));
    } else {
        spans.push(Span::styled("EChat", theme.accent));
        spans.push(Span::raw("  "));
    }

    if let UpdateState::Available(rel) = &app.update_state {
        let used_x: u16 = spans.iter().map(|s| s.width() as u16).sum();
        let pill = format!(" ↑ v{} [U] ", rel.version);
        let pill_w = pill.chars().count() as u16;
        app.hitboxes.status_update_badge = Rect {
            x: area.x + used_x,
            y: area.y,
            width: pill_w,
            height: 1,
        };
        spans.push(Span::styled(pill, theme.badge_unread));
        spans.push(Span::raw("  "));
    }

    if let Some(busy) = &app.busy_label {
        spans.push(Span::styled(busy.clone(), theme.warning));
        spans.push(Span::raw("  "));
    } else if let Some(notice) = app.active_status() {
        let style = if notice.is_error {
            theme.error
        } else {
            theme.success
        };
        spans.push(Span::styled(notice.text.clone(), style));
        spans.push(Span::raw("  "));
    }

    if !hints.is_empty() {
        spans.push(Span::styled(hints, theme.muted));
    } else if let Some(tip) = app.hovered_action_hint {
        spans.push(Span::styled(tip, theme.accent));
    }

    // In Chat screen, show a single ultra-clean clickable help pill on the right
    if app.screen == Screen::Chat && !app.show_update_modal {
        let help_label = if cfg!(target_os = "macos") {
            " [?: Chức năng] "
        } else {
            " [F1/?: Chức năng] "
        };
        let help_span = Span::styled(help_label, theme.key);
        let help_w = help_span.width() as u16;
        if area.width > help_w + 4 {
            let left_area = Rect {
                x: area.x,
                y: area.y,
                width: area.width.saturating_sub(help_w),
                height: 1,
            };
            let right_area = Rect {
                x: area.x + area.width.saturating_sub(help_w),
                y: area.y,
                width: help_w,
                height: 1,
            };
            app.hitboxes.status_help_badge = right_area;
            frame.render_widget(Paragraph::new(Line::from(spans)), left_area);
            frame.render_widget(Paragraph::new(Line::from(vec![help_span])), right_area);
            return;
        }
    }

    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}
