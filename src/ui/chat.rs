use crate::effects::{self, Effect};
use chrono::{DateTime, Local, Utc};
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, ChatFocus, MessageActionTarget, Overlay, ReplyTarget, SidebarTab};
use crate::config::ChatUiStyle;
use crate::media::{decode_square_image, file_type_badge, format_bytes, render_square_thumb_lines};
use crate::models::AttachmentMeta;
use crate::ui::render_multiline_input;
use ratatui_image::picker::Picker;
use ratatui_image::protocol::Protocol;
use ratatui_image::{FilterType, Image as RatatuiImage, Resize};
use std::collections::HashMap;
use uuid::Uuid;

const RECALLED_TEXT: &str = "🚫 Tin nhắn này đã bị thu hồi";
const EDIT_BTN: &str = "Sửa";
const RECALL_BTN: &str = "Thu hồi";
const DELETE_BTN: &str = "Xóa";
const EDITED_TAG: &str = "đã chỉnh sửa";

#[derive(Clone, Copy)]
enum ChatHit {
    Image(uuid::Uuid),
    File(uuid::Uuid),
}

#[derive(Clone)]
struct OwnMsgAction {
    message_id: i64,
    is_recalled: bool,
    target: MessageActionTarget,
    /// True on the dedicated action row directly under this own message.
    is_action_row: bool,
    /// Column offsets from `msg_inner.x` for compact `Sửa · Thu hồi · Xóa`.
    edit_x: u16,
    recall_x: u16,
    delete_x: u16,
}

struct RenderedChatLine {
    animation: Option<(Effect, usize, usize)>, // Effect, body column, body width
    line: Line<'static>,
    hit: Option<ChatHit>,
    /// Per-column clickable image/file hitboxes: (col_offset_from_msg_inner_x, width, hit)
    col_hits: Vec<(u16, u16, ChatHit)>,
    /// Native terminal HD pixel image anchors starting on this row:
    /// (col_offset_from_msg_inner_x, width_cols, height_rows, attachment_id)
    graphic_anchors: Vec<(u16, u16, u16, Uuid)>,
    msg_text: Option<String>,
    reply_target: Option<ReplyTarget>,
    own_action: Option<OwnMsgAction>,
}

impl RenderedChatLine {
    fn plain(line: Line<'static>) -> Self {
        Self {
            animation: None,
            line,
            hit: None,
            col_hits: Vec::new(),
            graphic_anchors: Vec::new(),
            msg_text: None,
            reply_target: None,
            own_action: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ChatCacheKey {
    conv_kind: u8,
    conv_id_lo: u64,
    conv_id_hi: u64,
    msg_count: usize,
    first_id: i64,
    last_id: i64,
    read_count: usize,
    recalled_count: usize,
    edited_sig: i64,
    peer_last_read_id: i64,
    pane_width: usize,
    ui_style: ChatUiStyle,
    has_more: bool,
    loading_older: bool,
    thumb_cache_rev: u64,
}

/// O(1) viewport-cached rendered lines for ultra-smooth infinite scrolling across thousands of messages.
#[derive(Default)]
pub struct ChatLayoutCache {
    key: Option<ChatCacheKey>,
    lines: Vec<RenderedChatLine>,
}

impl ChatLayoutCache {
    pub fn invalidate(&mut self) {
        self.key = None;
        self.lines.clear();
    }
}

pub fn render(frame: &mut Frame, area: Rect, app: &mut App) {
    let sidebar_width = area.width.clamp(30, 38);
    let [sidebar_area, _gutter, chat_area] = Layout::horizontal([
        Constraint::Length(sidebar_width),
        Constraint::Length(1),
        Constraint::Min(24),
    ])
    .areas(area);

    app.hitboxes.sidebar_area = sidebar_area;
    app.social.hitboxes.clear_frame();
    app.hitboxes.btn_join_room = Rect::default();
    app.hitboxes.btn_search = Rect::default();
    app.hitboxes.btn_requests = Rect::default();
    app.hitboxes.btn_create_private = Rect::default();
    app.hitboxes.btn_join_private = Rect::default();
    app.hitboxes.chat_image_hitboxes.clear();
    app.hitboxes.chat_file_hitboxes.clear();
    app.hitboxes.chat_msg_hitboxes.clear();
    app.hitboxes.chat_msg_reply_hitboxes.clear();
    app.hitboxes.chat_edit_hitboxes.clear();
    app.hitboxes.chat_recall_hitboxes.clear();
    app.hitboxes.chat_delete_hitboxes.clear();
    app.hovered_action_hint = None;
    app.hitboxes.chat_messages_inner = Rect::default();
    app.hitboxes.chat_jump_bottom_btn = Rect::default();
    app.hitboxes.btn_effects = Rect::default();
    app.hitboxes.btn_paste_clipboard = Rect::default();
    app.hitboxes.btn_cancel_reply = Rect::default();
    app.chat_screen_rows.clear();
    app.chat_max_scroll = 0;

    render_sidebar(frame, sidebar_area, app);
    match app.sidebar_tab {
        SidebarTab::Friends => render_friend_chat_pane(frame, chat_area, app),
        SidebarTab::Rooms | SidebarTab::Private => render_room_chat_pane(frame, chat_area, app),
        SidebarTab::Social => crate::ui::social::render_main_pane(frame, chat_area, app),
    }
}

fn render_sidebar(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let sidebar_focused = app.chat_focus == ChatFocus::Sidebar;

    let title = match &app.session {
        Some(s) => format!(" EChat • @{} ", s.username),
        None => " EChat ".to_string(),
    };
    let block = Block::default()
        .title(Line::from(Span::styled(title, theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(if sidebar_focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 5 || inner.width < 12 {
        return;
    }

    let [tabs_area, actions_area, divider_area, list_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(inner);

    // 4 Top Tabs: [1:DM] [2:Srv] [3:Prv] [4:Net]
    let [tab_friends, tab_rooms, tab_private, tab_social] = Layout::horizontal([
        Constraint::Ratio(1, 4),
        Constraint::Ratio(1, 4),
        Constraint::Ratio(1, 4),
        Constraint::Ratio(1, 4),
    ])
    .areas(tabs_area);

    app.hitboxes.tab_friends = tab_friends;
    app.hitboxes.tab_rooms = tab_rooms;
    app.hitboxes.tab_private = tab_private;
    app.hitboxes.tab_social = tab_social;

    let f_unread = app.total_friend_unread();
    let r_unread = app.total_room_unread();
    let p_unread = app.total_private_unread();

    let friends_label = if f_unread > 0 {
        format!("1:DM({f_unread})")
    } else {
        "1:DM".to_string()
    };
    let rooms_label = if r_unread > 0 {
        format!("2:Srv({r_unread})")
    } else {
        "2:Srv".to_string()
    };
    let priv_label = if p_unread > 0 {
        format!("3:Prv({p_unread})")
    } else {
        "3:Prv".to_string()
    };
    let social_label = "4:Net";

    let f_style = if app.sidebar_tab == SidebarTab::Friends {
        theme.status_normal
    } else {
        theme.muted
    };
    let r_style = if app.sidebar_tab == SidebarTab::Rooms {
        theme.status_normal
    } else {
        theme.muted
    };
    let p_style = if app.sidebar_tab == SidebarTab::Private {
        theme.status_select
    } else {
        theme.muted
    };
    let s_style = if app.sidebar_tab == SidebarTab::Social {
        theme.status_help
    } else {
        theme.muted
    };

    frame.render_widget(
        Paragraph::new(Span::styled(format!(" {friends_label} "), f_style))
            .alignment(Alignment::Center),
        tab_friends,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(format!(" {rooms_label} "), r_style))
            .alignment(Alignment::Center),
        tab_rooms,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(format!(" {priv_label} "), p_style))
            .alignment(Alignment::Center),
        tab_private,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(format!(" {social_label} "), s_style))
            .alignment(Alignment::Center),
        tab_social,
    );

    // Quick Action Bar (adapts for Private, Social, vs Friends/Servers)
    let half = actions_area.width / 2;
    let left_btn = Rect {
        x: actions_area.x,
        y: actions_area.y,
        width: half,
        height: 1,
    };
    let right_btn = Rect {
        x: actions_area.x + half,
        y: actions_area.y,
        width: actions_area.width.saturating_sub(half),
        height: 1,
    };

    if app.sidebar_tab == SidebarTab::Social {
        app.social.hitboxes.btn_new_post = left_btn;
        app.social.hitboxes.btn_refresh = right_btn;

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" c", theme.key),
                Span::styled(" Đăng bài", theme.success),
            ])),
            left_btn,
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("r", theme.key),
                Span::styled(" Làm mới ", theme.accent),
            ]))
            .alignment(Alignment::Right),
            right_btn,
        );
    } else if app.sidebar_tab == SidebarTab::Private {
        app.hitboxes.btn_create_private = left_btn;
        app.hitboxes.btn_join_private = right_btn;

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" n", theme.key),
                Span::styled(" Tạo phòng", theme.accent),
            ])),
            left_btn,
        );
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("J", theme.key),
                Span::styled(" Nhập mã ", theme.success),
            ]))
            .alignment(Alignment::Right),
            right_btn,
        );
    } else {
        app.hitboxes.btn_search = left_btn;
        app.hitboxes.btn_requests = right_btn;

        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(" /", theme.key),
                Span::styled(" Find", theme.accent),
            ])),
            left_btn,
        );

        let pending_in = app.overview.incoming_requests.len();
        let req_line = if pending_in > 0 {
            Line::from(vec![
                Span::styled("f ", theme.key),
                Span::styled(format!("Reqs ({pending_in})"), theme.warning),
            ])
        } else {
            Line::from(vec![
                Span::styled("f ", theme.key),
                Span::styled("Reqs", theme.muted),
            ])
        };
        frame.render_widget(
            Paragraph::new(req_line).alignment(Alignment::Right),
            right_btn,
        );
    }

    // Subtle divider
    let sep = "─".repeat(divider_area.width as usize);
    frame.render_widget(Paragraph::new(sep).style(theme.muted), divider_area);

    app.hitboxes.sidebar_friends_area = list_area;

    match app.sidebar_tab {
        SidebarTab::Friends => render_friends_list(frame, list_area, app),
        SidebarTab::Rooms => render_rooms_list(frame, list_area, app),
        SidebarTab::Private => render_private_rooms_list(frame, list_area, app),
        SidebarTab::Social => crate::ui::social::render_sidebar_list(frame, list_area, app),
    }
}

fn render_friends_list(frame: &mut Frame, list_area: Rect, app: &mut App) {
    let theme = &app.theme;
    if app.overview.friends.is_empty() {
        let empty = vec![
            Line::default(),
            Line::from(Span::styled("Chưa có bạn bè", theme.muted)),
            Line::default(),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("/", theme.key),
                Span::styled(" để tìm bạn", theme.muted),
            ]),
            Line::from(vec![
                Span::styled("hoặc ", theme.muted),
                Span::styled("2", theme.key),
                Span::styled(" / ", theme.muted),
                Span::styled("3", theme.key),
                Span::styled(" vào phòng!", theme.muted),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(empty).alignment(Alignment::Center),
            list_area,
        );
        return;
    }

    let visible_friends = (list_area.height as usize / 2).max(1);
    if app.selected_friend_idx < app.sidebar_scroll {
        app.sidebar_scroll = app.selected_friend_idx;
    } else if app.selected_friend_idx >= app.sidebar_scroll + visible_friends {
        app.sidebar_scroll = app.selected_friend_idx + 1 - visible_friends;
    }

    let w = list_area.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    for (idx, friend) in app
        .overview
        .friends
        .iter()
        .enumerate()
        .skip(app.sidebar_scroll)
        .take(visible_friends)
    {
        let is_selected = idx == app.selected_friend_idx;
        let dot = if friend.is_online { "●" } else { "○" };
        let dot_style = if friend.is_online {
            theme.success
        } else {
            theme.muted
        };

        let badge = if friend.unread_count > 0 {
            format!(" {} ", friend.unread_count)
        } else {
            String::new()
        };

        let name_budget = w.saturating_sub(3 + badge.len());
        let name_str = truncate_str(&format!("@{}", friend.username), name_budget);
        let pad_len = w.saturating_sub(3 + str_width(&name_str) + badge.len());

        let base_row_style = if is_selected {
            theme.selected_row
        } else {
            theme.text
        };

        let mut row1 = vec![
            Span::styled(if is_selected { "▌" } else { " " }, theme.accent),
            Span::styled(dot, dot_style),
            Span::styled(" ", base_row_style),
            Span::styled(name_str, base_row_style),
            Span::styled(" ".repeat(pad_len), base_row_style),
        ];
        if !badge.is_empty() {
            row1.push(Span::styled(badge, theme.badge_unread));
        }
        lines.push(Line::from(row1));

        let (preview_str, preview_style) = if friend.is_typing {
            (format!("✎ đang gõ{}", typing_dots()), theme.success)
        } else {
            let preview_raw = friend
                .last_message
                .as_deref()
                .unwrap_or("No messages yet")
                .replace("\r\n", " ")
                .replace(['\n', '\r'], " ");
            (truncate_str(&preview_raw, w.saturating_sub(3)), theme.muted)
        };
        lines.push(Line::from(vec![
            Span::styled("   ", theme.muted),
            Span::styled(preview_str, preview_style),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), list_area);
}

fn render_rooms_list(frame: &mut Frame, list_area: Rect, app: &mut App) {
    let theme = &app.theme;
    if app.overview.rooms.is_empty() {
        let empty = vec![
            Line::default(),
            Line::from(Span::styled("Chưa có máy chủ", theme.muted)),
            Line::from(Span::styled("Hãy chạy schema.sql mới", theme.muted)),
        ];
        frame.render_widget(
            Paragraph::new(empty).alignment(Alignment::Center),
            list_area,
        );
        return;
    }

    let visible_rooms = (list_area.height as usize / 2).max(1);
    if app.selected_room_idx < app.rooms_scroll {
        app.rooms_scroll = app.selected_room_idx;
    } else if app.selected_room_idx >= app.rooms_scroll + visible_rooms {
        app.rooms_scroll = app.selected_room_idx + 1 - visible_rooms;
    }

    let w = list_area.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    for (idx, room) in app
        .overview
        .rooms
        .iter()
        .enumerate()
        .skip(app.rooms_scroll)
        .take(visible_rooms)
    {
        let is_selected = idx == app.selected_room_idx;
        let is_full = room.member_count >= room.max_members;

        let (icon, icon_style) = if room.is_joined {
            ("★", theme.success)
        } else if is_full {
            ("✖", theme.error)
        } else {
            ("#", theme.muted)
        };

        let right_tag = if room.is_joined && room.unread_count > 0 {
            format!(" {} ", room.unread_count)
        } else {
            format!("{}/{}", room.member_count, room.max_members)
        };
        let right_style = if room.is_joined && room.unread_count > 0 {
            theme.badge_unread
        } else if is_full {
            theme.error
        } else {
            theme.muted
        };

        let name_budget = w.saturating_sub(3 + right_tag.len() + 1);
        let name_str = truncate_str(&room.name, name_budget);
        let pad_len = w.saturating_sub(3 + str_width(&name_str) + right_tag.len() + 1);

        let base_row_style = if is_selected {
            theme.selected_row
        } else {
            theme.text
        };

        lines.push(Line::from(vec![
            Span::styled(if is_selected { "▌" } else { " " }, theme.accent),
            Span::styled(icon, icon_style),
            Span::styled(" ", base_row_style),
            Span::styled(name_str, base_row_style),
            Span::styled(" ".repeat(pad_len), base_row_style),
            Span::styled(right_tag, right_style),
            Span::styled(" ", base_row_style),
        ]));

        let preview_raw = if !room.is_joined {
            if is_full {
                format!("Đã đầy ({}/{})", room.member_count, room.max_members)
            } else {
                format!("{} online • Enter để tham gia", room.online_count)
            }
        } else if let (Some(sender), Some(msg)) = (&room.last_sender, &room.last_message) {
            let clean = msg.replace("\r\n", " ").replace(['\n', '\r'], " ");
            format!("@{sender}: {clean}")
        } else {
            format!(
                "{}/{} TV • {} online",
                room.member_count, room.max_members, room.online_count
            )
        };
        let preview = truncate_str(&preview_raw, w.saturating_sub(3));
        lines.push(Line::from(vec![
            Span::styled("   ", theme.muted),
            Span::styled(preview, theme.muted),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), list_area);
}

fn render_private_rooms_list(frame: &mut Frame, list_area: Rect, app: &mut App) {
    let theme = &app.theme;
    if app.overview.private_rooms.is_empty() {
        let empty = vec![
            Line::default(),
            Line::from(Span::styled("Chưa có phòng riêng", theme.muted)),
            Line::default(),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("n", theme.key),
                Span::styled(" tạo phòng mới", theme.muted),
            ]),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("J", theme.key),
                Span::styled(" nhập mã 6 ký tự", theme.muted),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(empty).alignment(Alignment::Center),
            list_area,
        );
        return;
    }

    let visible = (list_area.height as usize / 2).max(1);
    if app.selected_private_idx < app.private_scroll {
        app.private_scroll = app.selected_private_idx;
    } else if app.selected_private_idx >= app.private_scroll + visible {
        app.private_scroll = app.selected_private_idx + 1 - visible;
    }

    let w = list_area.width as usize;
    let mut lines: Vec<Line<'static>> = Vec::new();

    for (idx, room) in app
        .overview
        .private_rooms
        .iter()
        .enumerate()
        .skip(app.private_scroll)
        .take(visible)
    {
        let is_selected = idx == app.selected_private_idx;
        let (icon, icon_style) = if room.is_owner {
            ("★", theme.warning)
        } else {
            ("◆", theme.accent)
        };

        let right_tag = if room.unread_count > 0 {
            format!(" {} ", room.unread_count)
        } else {
            format!("{} TV", room.member_count)
        };
        let right_style = if room.unread_count > 0 {
            theme.badge_unread
        } else {
            theme.muted
        };

        let name_budget = w.saturating_sub(3 + right_tag.len() + 1);
        let name_str = truncate_str(&room.name, name_budget);
        let pad_len = w.saturating_sub(3 + str_width(&name_str) + right_tag.len() + 1);

        let base_row_style = if is_selected {
            theme.selected_row
        } else {
            theme.text
        };

        lines.push(Line::from(vec![
            Span::styled(if is_selected { "▌" } else { " " }, theme.accent),
            Span::styled(icon, icon_style),
            Span::styled(" ", base_row_style),
            Span::styled(name_str, base_row_style),
            Span::styled(" ".repeat(pad_len), base_row_style),
            Span::styled(right_tag, right_style),
            Span::styled(" ", base_row_style),
        ]));

        let code = room.invite_code.as_deref().unwrap_or("------");
        let sub = if room.is_muted {
            format!("Mã: {code} • [MUTED]")
        } else if room.is_owner {
            format!("Mã: {code} • Chủ phòng")
        } else {
            format!("Mã: {code} • {} online", room.online_count)
        };
        let preview = truncate_str(&sub, w.saturating_sub(3));
        lines.push(Line::from(vec![
            Span::styled("   ", theme.muted),
            Span::styled(preview, theme.muted),
        ]));
    }

    frame.render_widget(Paragraph::new(lines), list_area);
}

fn render_friend_chat_pane(frame: &mut Frame, area: Rect, app: &mut App) {
    let active_friend = app.active_friend().cloned();
    let typing_text = active_friend
        .as_ref()
        .filter(|f| f.is_typing)
        .map(|f| format!(" ✎ @{} đang gõ{}", f.username, typing_dots()));

    let composer_h = composer_height(app, active_friend.is_some(), area.height);
    let typing_h = if typing_text.is_some() { 1 } else { 0 };
    let [messages_outer, typing_area, composer_outer] = Layout::vertical([
        Constraint::Min(5),
        Constraint::Length(typing_h),
        Constraint::Length(composer_h),
    ])
    .areas(area);

    app.hitboxes.chat_messages_area = messages_outer;
    app.hitboxes.chat_composer_area = composer_outer;

    let theme = &app.theme;
    if let Some(txt) = &typing_text {
        frame.render_widget(
            Paragraph::new(Span::styled(
                truncate_str(txt, typing_area.width as usize),
                theme.success.add_modifier(Modifier::ITALIC),
            )),
            typing_area,
        );
    }

    let header_title = match &active_friend {
        Some(f) => {
            let e2ee_badge = if f.public_key.is_some() {
                "🔐 E2EE"
            } else {
                "⚠ Chờ E2EE"
            };
            if f.is_online {
                format!(" @{} • ● Online • {e2ee_badge} ", f.username)
            } else {
                format!(
                    " @{} • ○ Last seen {} • {e2ee_badge} ",
                    f.username,
                    format_short_time(f.last_seen_at)
                )
            }
        }
        None => " Chat 1-1 • 🔐 E2EE ".to_string(),
    };

    let chat_active = app.chat_focus == ChatFocus::Composer && app.overlay == Overlay::None;
    let msg_block = Block::default()
        .title(Line::from(Span::styled(header_title, theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(if chat_active {
            theme.border
        } else {
            theme.border_inactive
        });
    let msg_inner = msg_block.inner(messages_outer);
    frame.render_widget(msg_block, messages_outer);

    if let Some(friend) = active_friend {
        let messages = app
            .messages_by_friend
            .get(&friend.user_id)
            .map_or(&[][..], Vec::as_slice);
        if messages.is_empty() {
            let empty = vec![
                Line::default(),
                Line::default(),
                Line::from(Span::styled(
                    format!("Start chatting with @{}", friend.username),
                    theme.accent,
                )),
                Line::default(),
                Line::from(vec![
                    Span::styled("Press ", theme.muted),
                    Span::styled("i", theme.key),
                    Span::styled(" or ", theme.muted),
                    Span::styled("Enter", theme.key),
                    Span::styled(" to type your first message.", theme.muted),
                ]),
            ];
            frame.render_widget(
                Paragraph::new(empty).alignment(Alignment::Center),
                msg_inner,
            );
        } else {
            let my_id = app.session.as_ref().map(|s| s.user_id);
            let pane_width = msg_inner.width as usize;
            let ui_style = app.settings.chat_ui_style;
            let has_more = app.active_has_more_older();
            let loading_older = app.active_is_loading_older();
            let (id_hi, id_lo) = friend.user_id.as_u64_pair();
            let read_count = messages.iter().filter(|m| m.read_at.is_some()).count();
            let recalled_count = messages.iter().filter(|m| m.is_recalled).count();
            let edited_sig: i64 = messages.iter().fold(0i64, |acc, m| {
                if let Some(et) = m.edited_at {
                    acc.wrapping_add(et.timestamp_millis().wrapping_mul(31 ^ m.id))
                } else {
                    acc
                }
            });
            let peer_last_read_id = friend.peer_last_read_id;
    let font_size = app.image_picker.font_size();
    let cache_key = ChatCacheKey {
        conv_kind: 0,
        conv_id_lo: id_lo,
        conv_id_hi: id_hi,
        msg_count: messages.len(),
        first_id: messages.first().map_or(0, |m| m.id),
        last_id: messages.last().map_or(0, |m| m.id),
        read_count,
        recalled_count,
        edited_sig,
        peer_last_read_id,
        pane_width,
        ui_style,
        has_more,
        loading_older,
        thumb_cache_rev: app.thumb_cache_rev,
    };

            if app.chat_layout_cache.key.as_ref() != Some(&cache_key) {
                let mut rendered_lines: Vec<RenderedChatLine> =
                    Vec::with_capacity(messages.len().saturating_mul(3) + 4);
                push_history_header(
                    &mut rendered_lines,
                    has_more,
                    loading_older,
                    messages.len(),
                    theme,
                );

                let mut last_date: Option<String> = None;
                let mut prev_sender: Option<uuid::Uuid> = None;
                let mut prev_time: Option<DateTime<Utc>> = None;

                for (idx, msg) in messages.iter().enumerate() {
                    let local_dt = msg.created_at.with_timezone(&Local);
                    let divider_added = push_date_divider_if_needed(
                        &mut rendered_lines,
                        &mut last_date,
                        local_dt,
                        theme,
                    );

                    let same_group = !divider_added
                        && prev_sender == Some(msg.sender_id)
                        && prev_time
                            .is_some_and(|pt| (msg.created_at - pt).num_seconds().abs() <= 300);
                    let show_header = !same_group;

                    let is_me = Some(msg.sender_id) == my_id;
                    let time_str = local_dt.format("%H:%M").to_string();
                    let (sender_label, sender_style) = if is_me {
                        ("You".to_string(), theme.self_sender)
                    } else {
                        (format!("@{}", friend.username), theme.peer_sender)
                    };

                    // Live sent (✓) / seen (✓✓) status placed at bottom-right corner below self message
                    let is_seen = msg.read_at.is_some() || msg.id <= peer_last_read_id;
                    let next_same_group_and_state = messages.get(idx + 1).is_some_and(|next| {
                        let next_seen = next.read_at.is_some() || next.id <= peer_last_read_id;
                        next.sender_id == msg.sender_id
                            && (next.created_at - msg.created_at).num_seconds().abs() <= 300
                            && next.created_at.with_timezone(&Local).date_naive()
                                == local_dt.date_naive()
                            && next_seen == is_seen
                    });
                    let bottom_tick = if is_me && !next_same_group_and_state {
                        Some(if is_seen {
                            ("✓✓", theme.accent)
                        } else {
                            ("✓", theme.muted)
                        })
                    } else {
                        None
                    };

                    let reply_quote = if msg.is_recalled {
                        None
                    } else {
                        build_reply_quote(
                            msg.reply_to_id,
                            msg.reply_to_sender_id,
                            msg.reply_to_sender_username.as_deref(),
                            msg.reply_to_content.as_deref(),
                            msg.reply_to_recalled,
                            msg.reply_to_has_attachments,
                            my_id,
                        )
                    };

                    let target = ReplyTarget {
                        message_id: msg.id,
                        sender_label: sender_label.clone(),
                        preview: if msg.is_recalled {
                            "Tin nhắn này đã bị thu hồi".to_string()
                        } else {
                            preview_for_reply(&msg.content, &msg.attachments)
                        },
                    };

                    let action_target = if is_me {
                        Some(MessageActionTarget {
                            message_id: msg.id,
                            is_room: false,
                            friend_id: Some(friend.user_id),
                            room_id: None,
                            preview: target.preview.clone(),
                            full_content: msg.content.clone(),
                        })
                    } else {
                        None
                    };

                    push_chat_message(
                        &mut rendered_lines,
                        ui_style,
                        is_me,
                        msg.is_recalled,
                        msg.edited_at.is_some(),
                        show_header,
                        divider_added,
                        sender_label,
                        sender_style,
                        time_str,
                        bottom_tick,
                        reply_quote,
                        target,
                        action_target,
                        msg.effect,
                        &msg.content,
                        &msg.attachments,
                        pane_width,
                        font_size,
                        theme,
                        &app.thumb_cache,
                        &mut app.inline_thumb_lines,
                    );

                    prev_sender = Some(msg.sender_id);
                    prev_time = Some(msg.created_at);
                }
                app.chat_layout_cache.lines = rendered_lines;
                app.chat_layout_cache.key = Some(cache_key);
            }

            let selection = app.normalized_chat_selection();
            let hover_pos = if app.overlay == Overlay::None
                && !app.show_update_modal
                && app.chat_selection.is_none()
            {
                app.mouse_pos
            } else {
                None
            };
            let suppress_graphics = app.overlay != Overlay::None || app.show_update_modal;
            render_scrolled_lines(
                frame,
                msg_inner,
                &app.chat_layout_cache.lines,
                &mut app.chat_scroll_from_bottom,
                &mut app.chat_max_scroll,
                &mut app.hitboxes.chat_messages_inner,
                &mut app.hitboxes.chat_jump_bottom_btn,
                &mut app.hitboxes.chat_image_hitboxes,
                &mut app.hitboxes.chat_file_hitboxes,
                &mut app.hitboxes.chat_msg_hitboxes,
                &mut app.hitboxes.chat_msg_reply_hitboxes,
                &mut app.hitboxes.chat_edit_hitboxes,
                &mut app.hitboxes.chat_recall_hitboxes,
                &mut app.hitboxes.chat_delete_hitboxes,
                &mut app.hovered_action_hint,
                hover_pos,
                &mut app.chat_screen_rows,
                selection,
                &app.theme,
                &app.thumb_cache,
                &app.image_picker,
                &mut app.inline_image_protocols,
                suppress_graphics,
            );
        }
    } else {
        let welcome = vec![
            Line::default(),
            Line::default(),
            Line::from(Span::styled("Welcome to EChat!", theme.accent)),
            Line::default(),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("2", theme.key),
                Span::styled(" vào ", theme.muted),
                Span::styled("Máy chủ 1 - 10", theme.accent),
                Span::styled("  •  ", theme.muted),
                Span::styled("3", theme.key),
                Span::styled(" vào ", theme.muted),
                Span::styled("Phòng Private", theme.warning),
            ]),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("/", theme.key),
                Span::styled(" tìm người dùng  •  ", theme.muted),
                Span::styled("n", theme.key),
                Span::styled(" tạo phòng riêng  •  ", theme.muted),
                Span::styled("J", theme.key),
                Span::styled(" nhập mã 6 ký tự", theme.muted),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(welcome).alignment(Alignment::Center),
            msg_inner,
        );
    }

    render_composer(
        frame,
        composer_outer,
        app,
        app.active_friend_id.is_some(),
        false,
        if cfg!(target_os = "macos") {
            "Nhập tin nhắn... (Enter: gửi • Ctrl+J / ⌥Enter: xuống dòng)"
        } else {
            "Nhập tin nhắn... (Enter: gửi • Ctrl+Enter / Ctrl+J: xuống dòng)"
        },
        "Chọn một bạn bè để bắt đầu trò chuyện",
    );
}

fn render_room_chat_pane(frame: &mut Frame, area: Rect, app: &mut App) {
    let active_room = app.active_room().cloned();
    let typing_text = active_room
        .as_ref()
        .filter(|r| r.is_joined)
        .and_then(|r| format_room_typing(&r.typing_users, typing_dots()))
        .map(|s| format!(" {s}"));

    let can_type_room = active_room
        .as_ref()
        .is_some_and(|r| r.is_joined && !r.is_muted);
    let composer_h = composer_height(app, can_type_room, area.height);
    let typing_h = if typing_text.is_some() { 1 } else { 0 };
    let [messages_outer, typing_area, composer_outer] = Layout::vertical([
        Constraint::Min(5),
        Constraint::Length(typing_h),
        Constraint::Length(composer_h),
    ])
    .areas(area);

    app.hitboxes.chat_messages_area = messages_outer;
    app.hitboxes.chat_composer_area = composer_outer;

    let theme = &app.theme;
    if let Some(txt) = &typing_text {
        frame.render_widget(
            Paragraph::new(Span::styled(
                truncate_str(txt, typing_area.width as usize),
                theme.success.add_modifier(Modifier::ITALIC),
            )),
            typing_area,
        );
    }

    let header_title = match &active_room {
        Some(r) if r.is_private => {
            let code = r.invite_code.as_deref().unwrap_or("------");
            let role = if r.is_owner {
                "Chủ phòng"
            } else if r.is_muted {
                "MUTED"
            } else {
                "Thành viên"
            };
            format!(
                " 🔒 {} • Mã: {} • {} TV ({} online) • [{}] • 🔐 ",
                r.name, code, r.member_count, r.online_count, role
            )
        }
        Some(r) => {
            let status = if r.is_joined {
                "Đã tham gia"
            } else if r.member_count >= r.max_members {
                "ĐÃ ĐẦY"
            } else {
                "Chưa tham gia"
            };
            format!(
                " #{} • {}/{} thành viên ({} online) • {} • 🔐 ",
                r.name, r.member_count, r.max_members, r.online_count, status
            )
        }
        None => {
            if app.sidebar_tab == SidebarTab::Private {
                " Phòng Private ".to_string()
            } else {
                " Phòng chat cộng đồng ".to_string()
            }
        }
    };

    let chat_active = app.chat_focus == ChatFocus::Composer && app.overlay == Overlay::None;
    let msg_block = Block::default()
        .title(Line::from(Span::styled(header_title, theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(if chat_active {
            theme.border
        } else {
            theme.border_inactive
        });
    let full_inner = msg_block.inner(messages_outer);
    frame.render_widget(msg_block, messages_outer);

    let Some(room) = active_room else {
        let lines = if app.sidebar_tab == SidebarTab::Private {
            vec![
                Line::default(),
                Line::default(),
                Line::from(Span::styled("Phòng Chat Private", theme.warning)),
                Line::default(),
                Line::from(vec![
                    Span::styled("Nhấn ", theme.muted),
                    Span::styled("n", theme.key),
                    Span::styled(" để tạo phòng riêng mới (tự sinh mã 6 ký tự duy nhất)", theme.text),
                ]),
                Line::from(vec![
                    Span::styled("Nhấn ", theme.muted),
                    Span::styled("J", theme.key),
                    Span::styled(" để nhập mã 6 ký tự tham gia phòng của bạn bè", theme.text),
                ]),
                Line::default(),
                Line::from(Span::styled(
                    "Chủ phòng có quyền: Xóa, Mute, Ban thành viên & Ghim thông báo trên top!",
                    theme.muted,
                )),
            ]
        } else {
            vec![
                Line::default(),
                Line::from(Span::styled(
                    "Chọn một máy chủ bên trái để tham gia trò chuyện.",
                    theme.muted,
                )),
            ]
        };
        frame.render_widget(
            Paragraph::new(lines).alignment(Alignment::Center),
            full_inner,
        );
        render_composer(
            frame,
            composer_outer,
            app,
            false,
            false,
            "",
            if app.sidebar_tab == SidebarTab::Private {
                "Nhấn n tạo phòng riêng hoặc J nhập mã 6 ký tự"
            } else {
                "Chọn một máy chủ cộng đồng"
            },
        );
        return;
    };

    if !room.is_joined {
        let is_full = room.member_count >= room.max_members;
        let bar_width = 24usize;
        let filled = ((room.member_count.max(0) as usize * bar_width)
            / room.max_members.max(1) as usize)
            .min(bar_width);
        let bar = format!(
            "[{}{}]",
            "█".repeat(filled),
            "░".repeat(bar_width.saturating_sub(filled))
        );
        let bar_style = if is_full {
            theme.error
        } else if room.member_count * 10 >= room.max_members * 8 {
            theme.warning
        } else {
            theme.success
        };

        let btn_line_y = full_inner.y + 8;
        let join_lines = vec![
            Line::default(),
            Line::from(Span::styled(format!("★  {}  ★", room.name), theme.accent)),
            Line::default(),
            Line::from(Span::styled(room.description.clone(), theme.text)),
            Line::default(),
            Line::from(vec![
                Span::styled(bar, bar_style),
                Span::raw("  "),
                Span::styled(
                    format!("{}/{} thành viên", room.member_count, room.max_members),
                    bar_style,
                ),
                Span::styled(format!(" ({} online)", room.online_count), theme.muted),
            ]),
            Line::default(),
            Line::default(),
            if is_full {
                Line::from(Span::styled(
                    " [ Máy chủ đã đạt giới hạn 500/500 thành viên ] ",
                    theme.error,
                ))
            } else {
                Line::from(Span::styled(
                    format!(" [ Nhấn Enter hoặc Click để tham gia {} ] ", room.name),
                    theme.status_input,
                ))
            },
            Line::default(),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("m", theme.key),
                Span::styled(" để xem danh sách thành viên hiện tại", theme.muted),
            ]),
        ];

        if !is_full && btn_line_y < full_inner.y + full_inner.height {
            app.hitboxes.btn_join_room = Rect {
                x: full_inner.x,
                y: btn_line_y,
                width: full_inner.width,
                height: 1,
            };
        }

        frame.render_widget(
            Paragraph::new(join_lines).alignment(Alignment::Center),
            full_inner,
        );

        render_composer(
            frame,
            composer_outer,
            app,
            false,
            false,
            "",
            if is_full {
                "Máy chủ đã đầy (500/500) - hãy chọn máy chủ khác"
            } else {
                "Nhấn Enter để tham gia máy chủ trước khi nhắn tin"
            },
        );
        return;
    }

    // Pinned Announcement Banner directly at the top under room title!
    let msg_inner = if !room.announcement.trim().is_empty() && full_inner.height >= 5 {
        let banner_w = full_inner.width.saturating_sub(2) as usize;
        let wrapped = wrap_text(&format!("📌 THÔNG BÁO: {}", room.announcement.trim()), banner_w.max(12));
        let banner_lines_count = wrapped.len().min(3) as u16;
        let [banner_area, sep_area, body_area] = Layout::vertical([
            Constraint::Length(banner_lines_count),
            Constraint::Length(1),
            Constraint::Min(1),
        ])
        .areas(full_inner);

        let styled_banner: Vec<Line<'static>> = wrapped
            .into_iter()
            .take(3)
            .enumerate()
            .map(|(i, line_text)| {
                if i == 0 {
                    Line::from(Span::styled(format!(" {line_text}"), theme.warning))
                } else {
                    Line::from(Span::styled(format!(" {line_text}"), theme.text))
                }
            })
            .collect();
        frame.render_widget(Paragraph::new(styled_banner), banner_area);
        frame.render_widget(
            Paragraph::new("─".repeat(sep_area.width as usize)).style(theme.warning),
            sep_area,
        );
        body_area
    } else {
        full_inner
    };

    // Joined room: render chat transcript
    let messages = app
        .room_messages
        .get(&room.id)
        .map_or(&[][..], Vec::as_slice);
    if messages.is_empty() {
        let mut empty = vec![
            Line::default(),
            Line::from(Span::styled(
                format!("Chào mừng đến với {}!", room.name),
                theme.accent,
            )),
            Line::default(),
        ];
        if let Some(code) = &room.invite_code {
            empty.push(Line::from(vec![
                Span::styled("Mã mời phòng 6 ký tự: ", theme.muted),
                Span::styled(format!(" {code} "), theme.status_select),
                Span::styled("  (chia sẻ để bạn bè nhấn J vào phòng)", theme.muted),
            ]));
            empty.push(Line::default());
        }
        empty.push(Line::from(vec![
            Span::styled("Nhấn ", theme.muted),
            Span::styled("i", theme.key),
            Span::styled(" / ", theme.muted),
            Span::styled("Enter", theme.key),
            Span::styled(" để gửi tin nhắn đầu tiên.", theme.muted),
        ]));
        if room.is_owner {
            empty.push(Line::from(vec![
                Span::styled("Chủ phòng: ", theme.warning),
                Span::styled("a", theme.key),
                Span::styled(" ghim thông báo  •  ", theme.muted),
                Span::styled("m", theme.key),
                Span::styled(" quản lý TV (Mute / Xóa / Ban)", theme.muted),
            ]));
        } else {
            empty.push(Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("m", theme.key),
                Span::styled(" xem thành viên  •  ", theme.muted),
                Span::styled("D", theme.key),
                Span::styled(" rời phòng", theme.muted),
            ]));
        }
        frame.render_widget(
            Paragraph::new(empty).alignment(Alignment::Center),
            msg_inner,
        );
    } else {
        let my_id = app.session.as_ref().map(|s| s.user_id);
        let pane_width = msg_inner.width as usize;
        let ui_style = app.settings.chat_ui_style;
        let has_more = app.active_has_more_older();
        let loading_older = app.active_is_loading_older();
        let peer_last_read_id = room.peer_last_read_id;
        let recalled_count = messages.iter().filter(|m| m.is_recalled).count();
        let edited_sig: i64 = messages.iter().fold(0i64, |acc, m| {
            if let Some(et) = m.edited_at {
                acc.wrapping_add(et.timestamp_millis().wrapping_mul(31 ^ m.id))
            } else {
                acc
            }
        });
        let font_size = app.image_picker.font_size();
        let cache_key = ChatCacheKey {
            conv_kind: 1,
            conv_id_lo: room.id as u64,
            conv_id_hi: 0,
            msg_count: messages.len(),
            first_id: messages.first().map_or(0, |m| m.id),
            last_id: messages.last().map_or(0, |m| m.id),
            read_count: 0,
            recalled_count,
            edited_sig,
            peer_last_read_id,
            pane_width,
            ui_style,
            has_more,
            loading_older,
            thumb_cache_rev: app.thumb_cache_rev,
        };

        if app.chat_layout_cache.key.as_ref() != Some(&cache_key) {
            let mut rendered_lines: Vec<RenderedChatLine> =
                Vec::with_capacity(messages.len().saturating_mul(3) + 4);
            push_history_header(
                &mut rendered_lines,
                has_more,
                loading_older,
                messages.len(),
                theme,
            );

            let mut last_date: Option<String> = None;
            let mut prev_sender: Option<uuid::Uuid> = None;
            let mut prev_time: Option<DateTime<Utc>> = None;

            for (idx, msg) in messages.iter().enumerate() {
                let local_dt = msg.created_at.with_timezone(&Local);
                let divider_added = push_date_divider_if_needed(
                    &mut rendered_lines,
                    &mut last_date,
                    local_dt,
                    theme,
                );

                let same_group = !divider_added
                    && prev_sender == Some(msg.sender_id)
                    && prev_time
                        .is_some_and(|pt| (msg.created_at - pt).num_seconds().abs() <= 300);
                let show_header = !same_group;

                let is_me = Some(msg.sender_id) == my_id;
                let time_str = local_dt.format("%H:%M").to_string();
                let (sender_label, sender_style) = if is_me {
                    ("You".to_string(), theme.self_sender)
                } else {
                    (
                        format!("@{}", msg.sender_username),
                        color_for_username(&msg.sender_username),
                    )
                };

                let is_seen = msg.id <= peer_last_read_id;
                let next_same_group_and_state = messages.get(idx + 1).is_some_and(|next| {
                    let next_seen = next.id <= peer_last_read_id;
                    next.sender_id == msg.sender_id
                        && (next.created_at - msg.created_at).num_seconds().abs() <= 300
                        && next.created_at.with_timezone(&Local).date_naive()
                            == local_dt.date_naive()
                        && next_seen == is_seen
                });
                let bottom_tick = if is_me && !next_same_group_and_state {
                    Some(if is_seen {
                        ("✓✓", theme.accent)
                    } else {
                        ("✓", theme.muted)
                    })
                } else {
                    None
                };

                let reply_quote = if msg.is_recalled {
                    None
                } else {
                    build_reply_quote(
                        msg.reply_to_id,
                        msg.reply_to_sender_id,
                        msg.reply_to_sender_username.as_deref(),
                        msg.reply_to_content.as_deref(),
                        msg.reply_to_recalled,
                        msg.reply_to_has_attachments,
                        my_id,
                    )
                };

                let target = ReplyTarget {
                    message_id: msg.id,
                    sender_label: sender_label.clone(),
                    preview: if msg.is_recalled {
                        "Tin nhắn này đã bị thu hồi".to_string()
                    } else {
                        preview_for_reply(&msg.content, &msg.attachments)
                    },
                };

                let action_target = if is_me {
                    Some(MessageActionTarget {
                        message_id: msg.id,
                        is_room: true,
                        friend_id: None,
                        room_id: Some(room.id),
                        preview: target.preview.clone(),
                        full_content: msg.content.clone(),
                    })
                } else {
                    None
                };

                push_chat_message(
                    &mut rendered_lines,
                    ui_style,
                    is_me,
                    msg.is_recalled,
                    msg.edited_at.is_some(),
                    show_header,
                    divider_added,
                    sender_label,
                    sender_style,
                    time_str,
                    bottom_tick,
                    reply_quote,
                    target,
                    action_target,
                    msg.effect,
                    &msg.content,
                    &msg.attachments,
                    pane_width,
                    font_size,
                    theme,
                    &app.thumb_cache,
                    &mut app.inline_thumb_lines,
                );

                prev_sender = Some(msg.sender_id);
                prev_time = Some(msg.created_at);
            }
            app.chat_layout_cache.lines = rendered_lines;
            app.chat_layout_cache.key = Some(cache_key);
        }

        let selection = app.normalized_chat_selection();
        let hover_pos = if app.overlay == Overlay::None
            && !app.show_update_modal
            && app.chat_selection.is_none()
        {
            app.mouse_pos
        } else {
            None
        };
        let suppress_graphics = app.overlay != Overlay::None || app.show_update_modal;
        render_scrolled_lines(
            frame,
            msg_inner,
            &app.chat_layout_cache.lines,
            &mut app.chat_scroll_from_bottom,
            &mut app.chat_max_scroll,
            &mut app.hitboxes.chat_messages_inner,
            &mut app.hitboxes.chat_jump_bottom_btn,
            &mut app.hitboxes.chat_image_hitboxes,
            &mut app.hitboxes.chat_file_hitboxes,
            &mut app.hitboxes.chat_msg_hitboxes,
            &mut app.hitboxes.chat_msg_reply_hitboxes,
            &mut app.hitboxes.chat_edit_hitboxes,
            &mut app.hitboxes.chat_recall_hitboxes,
            &mut app.hitboxes.chat_delete_hitboxes,
            &mut app.hovered_action_hint,
            hover_pos,
            &mut app.chat_screen_rows,
            selection,
            &app.theme,
            &app.thumb_cache,
            &app.image_picker,
            &mut app.inline_image_protocols,
            suppress_graphics,
        );
    }

    let can_chat = !room.is_muted;
    render_composer(
        frame,
        composer_outer,
        app,
        can_chat,
        room.is_muted,
        &if cfg!(target_os = "macos") {
            format!("Nhắn vào {}... (Ctrl+J / ⌥Enter: xuống dòng)", room.name)
        } else {
            format!("Nhắn vào {}... (Ctrl+Enter / Ctrl+J: xuống dòng)", room.name)
        },
        "🔇 Bạn đang bị chủ phòng cấm chat (Muted) trong phòng này",
    );
}

fn composer_height(app: &App, can_type: bool, total_h: u16) -> u16 {
    let max_lines = (total_h as usize).saturating_sub(10).clamp(1, 6);
    let lines = if can_type {
        app.composer.line_count().clamp(1, max_lines)
    } else {
        1
    };
    let banner_h: u16 = if app.replying_to.is_some() || app.editing_message.is_some() {
        1
    } else {
        0
    };
    lines as u16 + 2 + banner_h
}

fn render_composer(
    frame: &mut Frame,
    composer_outer: Rect,
    app: &mut App,
    enabled: bool,
    is_muted: bool,
    enabled_placeholder: &str,
    disabled_placeholder: &str,
) {
    let theme = &app.theme;
    let composer_box = if let Some(edit) = app.editing_message.clone() {
        let [edit_bar, box_area] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(3)]).areas(composer_outer);

        let cancel_label = " [✕ Hủy] ";
        let cancel_w = str_width(cancel_label) as u16;
        let left_w = edit_bar.width.saturating_sub(cancel_w);
        let left_rect = Rect {
            x: edit_bar.x,
            y: edit_bar.y,
            width: left_w,
            height: 1,
        };
        let cancel_rect = Rect {
            x: edit_bar.x + left_w,
            y: edit_bar.y,
            width: cancel_w.min(edit_bar.width),
            height: 1,
        };
        app.hitboxes.btn_cancel_reply = cancel_rect;

        let prefix = " ✎ Đang chỉnh sửa: ";
        let preview_budget = (left_w as usize).saturating_sub(str_width(prefix) + 2);
        let preview = truncate_str(&edit.preview, preview_budget);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(prefix, theme.warning),
                Span::styled(preview, theme.muted),
            ])),
            left_rect,
        );
        frame.render_widget(
            Paragraph::new(Span::styled(cancel_label, theme.error)),
            cancel_rect,
        );
        box_area
    } else if let Some(reply) = app.replying_to.clone() {
        let [reply_bar, box_area] =
            Layout::vertical([Constraint::Length(1), Constraint::Min(3)]).areas(composer_outer);

        let cancel_label = " [✕ Hủy] ";
        let cancel_w = str_width(cancel_label) as u16;
        let left_w = reply_bar.width.saturating_sub(cancel_w);
        let left_rect = Rect {
            x: reply_bar.x,
            y: reply_bar.y,
            width: left_w,
            height: 1,
        };
        let cancel_rect = Rect {
            x: reply_bar.x + left_w,
            y: reply_bar.y,
            width: cancel_w.min(reply_bar.width),
            height: 1,
        };
        app.hitboxes.btn_cancel_reply = cancel_rect;

        let prefix = format!(" ↩ Trả lời {}: ", reply.sender_label);
        let preview_budget = (left_w as usize).saturating_sub(str_width(&prefix) + 2);
        let preview = truncate_str(&reply.preview, preview_budget);
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(prefix, theme.accent),
                Span::styled(preview, theme.muted),
            ])),
            left_rect,
        );
        frame.render_widget(
            Paragraph::new(Span::styled(cancel_label, theme.error)),
            cancel_rect,
        );
        box_area
    } else {
        composer_outer
    };

    let composer_focused = enabled && app.chat_focus == ChatFocus::Composer;
    let total_lines = app.composer.line_count();
    let (cur_line, _) = app.composer.cursor_line_col();
    let composer_title = if is_muted {
        " 🔇 Đã bị cấm chat (Muted) ".to_string()
    } else if app.editing_message.is_some() {
        if enabled && total_lines > 1 {
            format!(" ✎ Chỉnh sửa (Dòng {}/{total_lines} • Enter: lưu) ", cur_line + 1)
        } else {
            " ✎ Chỉnh sửa tin nhắn (Enter: lưu • Esc: hủy) ".to_string()
        }
    } else if app.replying_to.is_some() {
        if enabled && total_lines > 1 {
            format!(" ↩ Trả lời (Dòng {}/{total_lines}) ", cur_line + 1)
        } else {
            " ↩ Trả lời tin nhắn ".to_string()
        }
    } else if enabled && total_lines > 1 {
        format!(" Nhắn tin (Dòng {}/{total_lines}) ", cur_line + 1)
    } else {
        " Nhắn tin ".to_string()
    };

    let border_style = if is_muted {
        theme.error
    } else if app.editing_message.is_some() {
        theme.warning
    } else if app.replying_to.is_some() {
        theme.accent
    } else if composer_focused && app.overlay == Overlay::None {
        theme.border
    } else {
        theme.border_inactive
    };

    let composer_block = Block::default()
        .title(Span::styled(composer_title, theme.title))
        .borders(Borders::ALL)
        .border_style(border_style);
    let composer_inner = composer_block.inner(composer_box);
    frame.render_widget(composer_block, composer_box);

    // Compact clickable [ 📋 Dán ] pill on top-right of composer border
    if enabled && composer_box.width >= 26 {
        let paste_pill = " 📋 Dán ";
        let pill_w = str_width(paste_pill) as u16;
        let pill_rect = Rect {
            x: composer_box.x + composer_box.width.saturating_sub(pill_w + 2),
            y: composer_box.y,
            width: pill_w,
            height: 1,
        };
        let available = pill_rect.x.saturating_sub(composer_box.x + 2);
        let label = if available >= 34 {
            if app.composer_effect == Effect::Plain { " Hiệu ứng tin nhắn " } else { app.composer_effect.label() }
        } else { " FX " };
        let width = str_width(label) as u16;
        let button = Rect::new(pill_rect.x - width - 1, pill_rect.y, width, 1);
        frame.render_widget(Paragraph::new(Span::styled(label, theme.status_input)), button);
        app.hitboxes.btn_effects = button;
        app.hitboxes.btn_paste_clipboard = pill_rect;
        frame.render_widget(
            Paragraph::new(Span::styled(paste_pill, theme.status_select)),
            pill_rect,
        );
    }

    let placeholder = if enabled {
        enabled_placeholder
    } else {
        disabled_placeholder
    };
    frame.render_widget(
        Paragraph::new(render_multiline_input(
            &app.composer,
            composer_inner.width as usize,
            composer_inner.height.max(1) as usize,
            composer_focused,
            placeholder,
            theme,
        )),
        composer_inner,
    );
}

pub fn render_effects(frame: &mut Frame, area: Rect, app: &mut App, selected: usize) {
    let popup = super::centered_rect(46, 9, area);
    frame.render_widget(ratatui::widgets::Clear, popup);
    let panel = Block::default()
        .title(Line::from(Span::styled(" Hiệu ứng tin nhắn ", app.theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(app.theme.border);
    let inner = panel.inner(popup);
    frame.render_widget(panel, popup);
    app.hitboxes.effect_rows.clear();
    let start = (selected + 1).saturating_sub(inner.height as usize);
    let tick = effects::phase();
    let sample = "Xin chào! ✦";
    let sample_w = str_width(sample) as u16;
    for (row, effect) in Effect::ALL.iter().copied().skip(start).take(inner.height as usize).enumerate() {
        let rect = Rect::new(inner.x, inner.y + row as u16, inner.width, 1);
        let style = if start + row == selected { app.theme.selected_row } else { app.theme.text };
        let mark = if effect == app.composer_effect { "✓ " } else { "  " };
        let label = format!("{mark}{}", effect.label());
        frame.render_widget(Paragraph::new(label).style(style), rect);

        // Live animated tachyonfx preview on the right side of each effect row
        if effect != Effect::Plain && inner.width >= sample_w + 20 {
            let preview_x = inner.x + inner.width.saturating_sub(sample_w + 1);
            let preview_rect = Rect::new(preview_x, rect.y, sample_w, 1);
            frame.render_widget(Paragraph::new(sample).style(style), preview_rect);
            effects::paint(frame.buffer_mut(), preview_rect, effect, tick, row);
        }

        app.hitboxes.effect_rows.push((rect, effect));
    }
}

fn build_reply_quote(
    reply_to_id: Option<i64>,
    reply_to_sender_id: Option<uuid::Uuid>,
    reply_to_sender_username: Option<&str>,
    reply_to_content: Option<&str>,
    reply_to_recalled: bool,
    reply_to_has_attachments: bool,
    my_id: Option<uuid::Uuid>,
) -> Option<(String, String)> {
    reply_to_id?;
    let sender = if reply_to_sender_id.is_some() && reply_to_sender_id == my_id {
        "You".to_string()
    } else if let Some(u) = reply_to_sender_username {
        format!("@{u}")
    } else {
        "Tin nhắn gốc".to_string()
    };
    let text = reply_to_content.unwrap_or("").trim();
    let preview = if reply_to_recalled {
        "Tin nhắn này đã bị thu hồi".to_string()
    } else if !text.is_empty() {
        text.replace('\n', " ")
    } else if reply_to_has_attachments {
        "📎 Tệp đính kèm / Ảnh".to_string()
    } else {
        "[Tin nhắn đã bị xóa]".to_string()
    };
    Some((sender, preview))
}

fn preview_for_reply(content: &str, attachments: &[AttachmentMeta]) -> String {
    let t = content.trim();
    if !t.is_empty() {
        return t.replace('\n', " ");
    }
    if attachments.is_empty() {
        return "Tin nhắn".to_string();
    }
    let img_count = attachments.iter().filter(|a| a.is_image()).count();
    let file_count = attachments.len().saturating_sub(img_count);
    if img_count > 0 && file_count == 0 {
        format!("📷 {img_count} ảnh")
    } else if file_count == 1 && img_count == 0 {
        format!("📄 {}", attachments[0].filename)
    } else {
        format!("📎 {} tệp đính kèm", attachments.len())
    }
}

struct InlineVisualRow {
    spans: Vec<Span<'static>>,
    width: usize,
    hits: Vec<(usize, usize, Uuid)>,
    anchors: Vec<(usize, u16, u16, Uuid)>,
}

enum ModernBodyRow {
    Text {
        text: String,
        style: Style,
        hit: Option<ChatHit>,
    },
    Visual(InlineVisualRow),
}

fn build_placeholder_square(side_cols: usize, rows: usize) -> Vec<Vec<Span<'static>>> {
    let inner = side_cols.saturating_sub(2);
    let border_style = Style::default()
        .fg(Color::Rgb(84, 96, 118))
        .bg(Color::Rgb(22, 26, 36));
    let fill_style = Style::default()
        .fg(Color::Rgb(150, 164, 186))
        .bg(Color::Rgb(22, 26, 36));
    let mut out = Vec::with_capacity(rows);
    let mid = rows / 2;
    for r in 0..rows {
        if r == 0 {
            out.push(vec![Span::styled(
                format!("┌{}┐", "─".repeat(inner)),
                border_style,
            )]);
        } else if r + 1 == rows {
            out.push(vec![Span::styled(
                format!("└{}┘", "─".repeat(inner)),
                border_style,
            )]);
        } else if r == mid {
            let label = if inner >= 10 { "📷 Tải..." } else { "📷" };
            let lw = str_width(label);
            let left = inner.saturating_sub(lw) / 2;
            let right = inner.saturating_sub(lw + left);
            out.push(vec![
                Span::styled("│", border_style),
                Span::styled(
                    format!("{}{}{}", " ".repeat(left), label, " ".repeat(right)),
                    fill_style,
                ),
                Span::styled("│", border_style),
            ]);
        } else {
            out.push(vec![
                Span::styled("│", border_style),
                Span::styled(" ".repeat(inner), fill_style),
                Span::styled("│", border_style),
            ]);
        }
    }
    out
}

fn square_cell_size(font_size: (u16, u16), target_rows: usize, max_cols: usize) -> (usize, usize) {
    let fw = font_size.0.max(1) as f32;
    let fh = font_size.1.max(1) as f32;
    let mut rows = target_rows.max(4);
    let mut cols = ((rows as f32 * fh) / fw).round() as usize;
    if cols > max_cols {
        cols = max_cols.max(6);
        rows = ((cols as f32 * fw) / fh).round().max(3.0) as usize;
    }
    (cols.max(6), rows.max(3))
}

fn get_or_build_square_tile(
    att_id: Uuid,
    cols: u16,
    rows: u16,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    inline_cache: &mut HashMap<(Uuid, u16, u16), Vec<Line<'static>>>,
) -> Option<Vec<Line<'static>>> {
    let key = (att_id, cols, rows);
    if let Some(lines) = inline_cache.get(&key) {
        return Some(lines.clone());
    }
    let raw = thumb_cache.get(&att_id)?;
    let lines = render_square_thumb_lines(raw, cols, rows).ok()?;
    if lines.is_empty() {
        return None;
    }
    if inline_cache.len() >= 128 {
        inline_cache.clear();
    }
    inline_cache.insert(key, lines.clone());
    Some(lines)
}

fn build_inline_image_rows(
    images: &[&AttachmentMeta],
    max_cols: usize,
    font_size: (u16, u16),
    gap_bg: Option<Color>,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    inline_cache: &mut HashMap<(Uuid, u16, u16), Vec<Line<'static>>>,
) -> Vec<InlineVisualRow> {
    if images.is_empty() || max_cols < 8 {
        return Vec::new();
    }

    let (tile_cols, tile_rows, per_row) = if images.len() == 1 {
        let (c, r) = square_cell_size(font_size, 10, max_cols.min(24));
        (c, r, 1usize)
    } else {
        let (c2, r2) = square_cell_size(font_size, 7, max_cols);
        if c2 * 2 + 1 <= max_cols {
            (c2, r2, 2usize)
        } else {
            let (c1, r1) = square_cell_size(font_size, 8, max_cols.min(20));
            (c1, r1, 1usize)
        }
    };
    let gap_style = match gap_bg {
        Some(bg) => Style::default().bg(bg),
        None => Style::default(),
    };

    let mut out = Vec::new();
    for (chunk_idx, chunk) in images.chunks(per_row).enumerate() {
        if chunk_idx > 0 {
            out.push(InlineVisualRow {
                spans: vec![Span::styled(" ", gap_style)],
                width: 1,
                hits: Vec::new(),
                anchors: Vec::new(),
            });
        }

        let tiles: Vec<(Uuid, bool, Vec<Vec<Span<'static>>>)> = chunk
            .iter()
            .map(|att| {
                if let Some(lines) = get_or_build_square_tile(
                    att.id,
                    tile_cols as u16,
                    tile_rows as u16,
                    thumb_cache,
                    inline_cache,
                ) {
                    let rows_spans: Vec<Vec<Span<'static>>> =
                        lines.into_iter().map(|l| l.spans).collect();
                    (att.id, true, rows_spans)
                } else {
                    (att.id, false, build_placeholder_square(tile_cols, tile_rows))
                }
            })
            .collect();

        for r in 0..tile_rows {
            let mut spans = Vec::new();
            let mut hits = Vec::new();
            let mut anchors = Vec::new();
            let mut cur_col = 0usize;

            for (t_idx, (att_id, has_thumb, tile_lines)) in tiles.iter().enumerate() {
                if t_idx > 0 {
                    spans.push(Span::styled(" ", gap_style));
                    cur_col += 1;
                }
                if let Some(row_spans) = tile_lines.get(r) {
                    spans.extend(row_spans.iter().cloned());
                } else {
                    spans.push(Span::styled(" ".repeat(tile_cols), gap_style));
                }
                hits.push((cur_col, tile_cols, *att_id));
                if r == 0 && *has_thumb {
                    anchors.push((cur_col, tile_cols as u16, tile_rows as u16, *att_id));
                }
                cur_col += tile_cols;
            }

            out.push(InlineVisualRow {
                spans,
                width: cur_col,
                hits,
                anchors,
            });
        }
    }
    out
}

#[allow(clippy::too_many_arguments)]
fn push_chat_message(
    rendered_lines: &mut Vec<RenderedChatLine>,
    ui_style: ChatUiStyle,
    is_me: bool,
    is_recalled: bool,
    is_edited: bool,
    show_header: bool,
    just_added_divider: bool,
    sender_label: String,
    sender_style: Style,
    time_str: String,
    bottom_tick: Option<(&'static str, Style)>,
    reply_quote: Option<(String, String)>,
    reply_target: ReplyTarget,
    action_target: Option<MessageActionTarget>,
    effect: Effect,
    content: &str,
    attachments: &[AttachmentMeta],
    pane_width: usize,
    font_size: (u16, u16),
    theme: &crate::theme::Theme,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    inline_thumb_lines: &mut HashMap<(Uuid, u16, u16), Vec<Line<'static>>>,
) {
    let full_copy_text = if !is_recalled && !content.trim().is_empty() {
        Some(content.to_string())
    } else {
        None
    };
    let effective_reply_target = if is_recalled {
        None
    } else {
        Some(reply_target)
    };
    let edited_style = Style::default()
        .fg(Color::Rgb(128, 138, 156))
        .add_modifier(Modifier::ITALIC | Modifier::DIM);

    match ui_style {
        ChatUiStyle::Basic => {
            let edit_w = str_width(EDIT_BTN);
            let recall_w = str_width(RECALL_BTN);
            // Compact layout: "Sửa · Thu hồi · Xóa" (sep " · " = 3 cols)
            let edit_x = 7u16;
            let recall_x = (7 + edit_w + 3) as u16;
            let delete_x = if is_recalled {
                7u16
            } else {
                (7 + edit_w + 3 + recall_w + 3) as u16
            };
            let make_own = |is_action_row: bool| -> Option<OwnMsgAction> {
                action_target.as_ref().map(|t| OwnMsgAction {
                    message_id: t.message_id,
                    is_recalled,
                    target: t.clone(),
                    is_action_row,
                    edit_x,
                    recall_x,
                    delete_x,
                })
            };

            if show_header {
                let left_text = format!(" {time_str} ");
                let left_w = str_width(&left_text) + str_width(&sender_label);
                let mut header_spans = vec![
                    Span::styled(left_text, theme.muted),
                    Span::styled(sender_label, sender_style),
                ];
                if is_edited && !is_recalled {
                    let tag_w = str_width(EDITED_TAG) + 1;
                    let pad = pane_width.saturating_sub(left_w + tag_w).max(2);
                    header_spans.push(Span::raw(" ".repeat(pad)));
                    header_spans.push(Span::styled(format!("{EDITED_TAG} "), edited_style));
                }
                rendered_lines.push(RenderedChatLine {
                    animation: None,
                    line: Line::from(header_spans),
                    hit: None,
                    col_hits: Vec::new(),
                    graphic_anchors: Vec::new(),
                    msg_text: full_copy_text.clone(),
                    reply_target: effective_reply_target.clone(),
                    own_action: make_own(false),
                });
            } else if is_edited && !is_recalled {
                rendered_lines.push(RenderedChatLine {
                    animation: None,
                    line: Line::from(Span::styled(format!("{EDITED_TAG} "), edited_style))
                        .alignment(Alignment::Right),
                    hit: None,
                    col_hits: Vec::new(),
                    graphic_anchors: Vec::new(),
                    msg_text: full_copy_text.clone(),
                    reply_target: effective_reply_target.clone(),
                    own_action: make_own(false),
                });
            }

            let body_width = pane_width.saturating_sub(9).max(10);
            if is_recalled {
                rendered_lines.push(RenderedChatLine {
                    animation: None,
                    line: Line::from(vec![
                        Span::raw("       "),
                        Span::styled(
                            RECALLED_TEXT,
                            theme.muted.add_modifier(Modifier::ITALIC),
                        ),
                    ]),
                    hit: None,
                    col_hits: Vec::new(),
                    graphic_anchors: Vec::new(),
                    msg_text: None,
                    reply_target: None,
                    own_action: make_own(false),
                });
            } else {
                if let Some((q_sender, q_text)) = reply_quote {
                    let q_line = truncate_str(&format!("╭─ ↩ {q_sender}: {q_text}"), body_width);
                    rendered_lines.push(RenderedChatLine {
                        animation: None,
                        line: Line::from(vec![
                            Span::raw("       "),
                            Span::styled(q_line, theme.muted),
                        ]),
                        hit: None,
                        col_hits: Vec::new(),
                        graphic_anchors: Vec::new(),
                        msg_text: full_copy_text.clone(),
                        reply_target: effective_reply_target.clone(),
                        own_action: make_own(false),
                    });
                }

                if !content.is_empty() {
                    for wrapped in wrap_text(content, body_width) {
                        rendered_lines.push(RenderedChatLine {
                            animation: (effect != Effect::Plain).then(|| (effect, 7, str_width(&wrapped))),
                            line: Line::from(vec![
                                Span::raw("       "),
                                Span::styled(wrapped, theme.text),
                            ]),
                            hit: None,
                            col_hits: Vec::new(),
                            graphic_anchors: Vec::new(),
                            msg_text: full_copy_text.clone(),
                            reply_target: effective_reply_target.clone(),
                            own_action: make_own(false),
                        });
                    }
                }
                if !attachments.is_empty() {
                    push_attachment_lines(
                        rendered_lines,
                        attachments,
                        body_width,
                        font_size,
                        theme,
                        effective_reply_target.as_ref(),
                        make_own(false),
                        thumb_cache,
                        inline_thumb_lines,
                    );
                }
            }

            // Dedicated 1-row slot directly under own message (shows ✓/✓✓ always, reveals [Thu hồi] [Xóa] on hover)
            if action_target.is_some() {
                let row_line = match bottom_tick {
                    Some((ticks, tick_style)) => {
                        Line::from(Span::styled(format!("{ticks} "), tick_style))
                            .alignment(Alignment::Right)
                    }
                    None => Line::default(),
                };
                rendered_lines.push(RenderedChatLine {
                    animation: None,
                    line: row_line,
                    hit: None,
                    col_hits: Vec::new(),
                    graphic_anchors: Vec::new(),
                    msg_text: None,
                    reply_target: None,
                    own_action: make_own(true),
                });
            } else if let Some((ticks, tick_style)) = bottom_tick {
                rendered_lines.push(RenderedChatLine::plain(
                    Line::from(Span::styled(format!("{ticks} "), tick_style))
                        .alignment(Alignment::Right),
                ));
            }
        }
        ChatUiStyle::Modern => {
            // Add clean spacing between distinct sender groups (not between consecutive messages of the same user)
            if show_header && !just_added_divider && !rendered_lines.is_empty() {
                rendered_lines.push(RenderedChatLine::plain(Line::default()));
            }

            // Split 2-side modern chat bubbles: peer on LEFT, current user on RIGHT
            let bubble_max_inner = ((pane_width * 66) / 100)
                .min(pane_width.saturating_sub(6))
                .max(14);
            let bubble_bg_preview = if is_me {
                if is_recalled {
                    Color::Rgb(34, 38, 48)
                } else {
                    Color::Rgb(26, 62, 108)
                }
            } else {
                Color::Rgb(35, 39, 50)
            };

            let mut body_items: Vec<ModernBodyRow> = Vec::new();
            let text_fg = if is_me {
                Style::default().fg(Color::Rgb(245, 249, 255))
            } else {
                Style::default().fg(Color::Rgb(234, 240, 248))
            };
            let quote_fg = if is_me {
                Style::default().fg(Color::Rgb(176, 214, 255))
            } else {
                Style::default().fg(Color::Rgb(165, 180, 200))
            };

            let mut content_rows = 0..0;
            if is_recalled {
                let recalled_fg = Style::default()
                    .fg(Color::Rgb(155, 165, 182))
                    .add_modifier(Modifier::ITALIC);
                for wrapped in wrap_text(RECALLED_TEXT, bubble_max_inner) {
                    body_items.push(ModernBodyRow::Text {
                        text: wrapped,
                        style: recalled_fg,
                        hit: None,
                    });
                }
            } else {
                if let Some((q_sender, q_text)) = reply_quote {
                    let q_str = truncate_str(
                        &format!("┃ ↩ {q_sender}: {q_text}"),
                        bubble_max_inner,
                    );
                    body_items.push(ModernBodyRow::Text {
                        text: q_str,
                        style: quote_fg,
                        hit: None,
                    });
                }

                if !content.is_empty() {
                    let start = body_items.len();
                    for wrapped in wrap_text(content, bubble_max_inner) {
                        body_items.push(ModernBodyRow::Text {
                            text: wrapped,
                            style: text_fg,
                            hit: None,
                        });
                    }
                    content_rows = start..body_items.len();
                }

                if !attachments.is_empty() {
                    let images: Vec<&AttachmentMeta> =
                        attachments.iter().filter(|a| a.is_image()).collect();
                    let files: Vec<&AttachmentMeta> =
                        attachments.iter().filter(|a| !a.is_image()).collect();

                    if !images.is_empty() {
                        for vrow in build_inline_image_rows(
                            &images,
                            bubble_max_inner,
                            font_size,
                            Some(bubble_bg_preview),
                            thumb_cache,
                            inline_thumb_lines,
                        ) {
                            body_items.push(ModernBodyRow::Visual(vrow));
                        }
                        let total_orig: usize = images
                            .iter()
                            .map(|a| a.original_size.max(0) as usize)
                            .sum();
                        let first_id = images.first().map(|a| ChatHit::Image(a.id));
                        let summary = if images.len() == 1 {
                            format!(
                                "📷 {} • {} (bấm xem lớn)",
                                images[0].filename,
                                format_bytes(total_orig)
                            )
                        } else {
                            format!(
                                "📷 {} ảnh • {} (bấm ảnh xem lớn)",
                                images.len(),
                                format_bytes(total_orig)
                            )
                        };
                        for wrapped in wrap_text(&summary, bubble_max_inner) {
                            body_items.push(ModernBodyRow::Text {
                                text: wrapped,
                                style: theme.muted,
                                hit: first_id,
                            });
                        }
                    }

                    for f in files {
                        let badge = file_type_badge(&f.filename, &f.kind);
                        let size_str = format_bytes(f.original_size.max(0) as usize);
                        let line_text =
                            format!("📄 {badge} {} ({size_str})  [click tải]", f.filename);
                        for wrapped in wrap_text(&line_text, bubble_max_inner) {
                            body_items.push(ModernBodyRow::Text {
                                text: wrapped,
                                style: theme.accent,
                                hit: Some(ChatHit::File(f.id)),
                            });
                        }
                    }
                }
            }

            let block_w = body_items
                .iter()
                .map(|row| match row {
                    ModernBodyRow::Text { text, .. } => str_width(text),
                    ModernBodyRow::Visual(v) => v.width,
                })
                .max()
                .unwrap_or(0)
                .min(bubble_max_inner)
                .max(4);

            if is_me {
                // RIGHT-aligned self header & blue bubble (dark muted slate when recalled)
                let (bubble_bg, accent_fg) = if is_recalled {
                    (Color::Rgb(34, 38, 48), Color::Rgb(110, 120, 138))
                } else {
                    (Color::Rgb(26, 62, 108), Color::Rgb(86, 174, 255))
                };

                let edit_w = str_width(EDIT_BTN);
                let recall_w = str_width(RECALL_BTN);
                let delete_w = str_width(DELETE_BTN);
                let tick_suffix_w = match bottom_tick {
                    Some((ticks, _)) => 2 + str_width(ticks) + 1,
                    None => 1,
                };
                // Compact layout: "Sửa · Thu hồi · Xóa" (3 + 3 + 7 + 3 + 3 = 19 cols)
                let (edit_x, recall_x, delete_x) = if !is_recalled {
                    let bar_w = edit_w + 3 + recall_w + 3 + delete_w;
                    let ex = pane_width.saturating_sub(bar_w + tick_suffix_w);
                    let rx = ex + edit_w + 3;
                    let dx = rx + recall_w + 3;
                    (ex as u16, rx as u16, dx as u16)
                } else {
                    let dx = pane_width.saturating_sub(delete_w + tick_suffix_w);
                    (0u16, 0u16, dx as u16)
                };
                let make_own = |is_action_row: bool| -> Option<OwnMsgAction> {
                    action_target.as_ref().map(|t| OwnMsgAction {
                        message_id: t.message_id,
                        is_recalled,
                        target: t.clone(),
                        is_action_row,
                        edit_x,
                        recall_x,
                        delete_x,
                    })
                };

                if show_header {
                    let mut hdr_spans = vec![
                        Span::styled(sender_label, sender_style),
                        Span::styled(format!("  {time_str}"), theme.muted),
                    ];
                    if is_edited && !is_recalled {
                        hdr_spans.push(Span::styled(format!(" · {EDITED_TAG} "), edited_style));
                    } else {
                        hdr_spans.push(Span::raw(" "));
                    }
                    rendered_lines.push(RenderedChatLine {
                        animation: None,
                        line: Line::from(hdr_spans).alignment(Alignment::Right),
                        hit: None,
                        col_hits: Vec::new(),
                        graphic_anchors: Vec::new(),
                        msg_text: full_copy_text.clone(),
                        reply_target: effective_reply_target.clone(),
                        own_action: make_own(false),
                    });
                } else if is_edited && !is_recalled {
                    rendered_lines.push(RenderedChatLine {
                        animation: None,
                        line: Line::from(Span::styled(format!("{EDITED_TAG} "), edited_style))
                            .alignment(Alignment::Right),
                        hit: None,
                        col_hits: Vec::new(),
                        graphic_anchors: Vec::new(),
                        msg_text: full_copy_text.clone(),
                        reply_target: effective_reply_target.clone(),
                        own_action: make_own(false),
                    });
                }

                // Total rendered width of bubble = " " + block_w + " " + "▐" + " " = block_w + 4
                let left_pad = pane_width.saturating_sub(block_w + 4);
                let pad_prefix = " ".repeat(left_pad);
                let body_col = left_pad + 1; // One bubble padding cell before the text.

                for (index, item) in body_items.into_iter().enumerate() {
                    match item {
                        ModernBodyRow::Text { text, style: fg_style, hit } => {
                            let text_w = str_width(&text);
                            let inner_pad = block_w.saturating_sub(text_w);
                            let line = Line::from(vec![
                                Span::raw(pad_prefix.clone()),
                                Span::styled(" ", Style::default().bg(bubble_bg)),
                                Span::styled(text, fg_style.bg(bubble_bg)),
                                Span::styled(" ".repeat(inner_pad + 1), Style::default().bg(bubble_bg)),
                                Span::styled("▐", Style::default().fg(accent_fg).bg(bubble_bg)),
                                Span::raw(" "),
                            ]);
                            rendered_lines.push(RenderedChatLine {
                                animation: (effect != Effect::Plain && content_rows.contains(&index))
                                    .then_some((effect, body_col, text_w)),
                                line,
                                hit,
                                col_hits: Vec::new(),
                                graphic_anchors: Vec::new(),
                                msg_text: full_copy_text.clone(),
                                reply_target: effective_reply_target.clone(),
                                own_action: make_own(false),
                            });
                        }
                        ModernBodyRow::Visual(v) => {
                            let inner_pad = block_w.saturating_sub(v.width);
                            let mut spans = Vec::with_capacity(v.spans.len() + 5);
                            spans.push(Span::raw(pad_prefix.clone()));
                            spans.push(Span::styled(" ", Style::default().bg(bubble_bg)));
                            spans.extend(v.spans);
                            spans.push(Span::styled(
                                " ".repeat(inner_pad + 1),
                                Style::default().bg(bubble_bg),
                            ));
                            spans.push(Span::styled("▐", Style::default().fg(accent_fg).bg(bubble_bg)));
                            spans.push(Span::raw(" "));
                            let col_hits = v
                                .hits
                                .into_iter()
                                .map(|(off, w, id)| {
                                    ((body_col + off) as u16, w as u16, ChatHit::Image(id))
                                })
                                .collect();
                            let graphic_anchors = v
                                .anchors
                                .into_iter()
                                .map(|(off, cols, rows, id)| {
                                    ((body_col + off) as u16, cols, rows, id)
                                })
                                .collect();
                            rendered_lines.push(RenderedChatLine {
                                animation: None,
                                line: Line::from(spans),
                                hit: None,
                                col_hits,
                                graphic_anchors,
                                msg_text: full_copy_text.clone(),
                                reply_target: effective_reply_target.clone(),
                                own_action: make_own(false),
                            });
                        }
                    }
                }

                // Dedicated 1-row slot directly under bubble (shows ✓/✓✓ always, reveals [Thu hồi] [Xóa] on hover)
                if action_target.is_some() {
                    let row_line = match bottom_tick {
                        Some((ticks, tick_style)) => {
                            Line::from(Span::styled(format!("{ticks} "), tick_style))
                                .alignment(Alignment::Right)
                        }
                        None => Line::default(),
                    };
                    rendered_lines.push(RenderedChatLine {
                        animation: None,
                        line: row_line,
                        hit: None,
                        col_hits: Vec::new(),
                        graphic_anchors: Vec::new(),
                        msg_text: None,
                        reply_target: None,
                        own_action: make_own(true),
                    });
                } else if let Some((ticks, tick_style)) = bottom_tick {
                    rendered_lines.push(RenderedChatLine::plain(
                        Line::from(Span::styled(format!("{ticks} "), tick_style))
                            .alignment(Alignment::Right),
                    ));
                }
            } else {
                // LEFT-aligned peer header & dark slate bubble
                let bubble_bg = Color::Rgb(35, 39, 50);
                let accent_fg = if is_recalled {
                    Color::Rgb(110, 120, 138)
                } else {
                    sender_style.fg.unwrap_or(Color::Cyan)
                };

                if show_header {
                    let mut spans = vec![
                        Span::raw(" "),
                        Span::styled(sender_label, sender_style),
                        Span::styled(format!("  {time_str}"), theme.muted),
                    ];
                    if is_edited && !is_recalled {
                        spans.push(Span::styled(format!(" · {EDITED_TAG}"), edited_style));
                    }
                    rendered_lines.push(RenderedChatLine {
                        animation: None,
                        line: Line::from(spans),
                        hit: None,
                        col_hits: Vec::new(),
                        graphic_anchors: Vec::new(),
                        msg_text: full_copy_text.clone(),
                        reply_target: effective_reply_target.clone(),
                        own_action: None,
                    });
                } else if is_edited && !is_recalled {
                    let tag_w = str_width(EDITED_TAG);
                    let right_edge = (block_w + 4).min(pane_width);
                    let pad = right_edge.saturating_sub(tag_w).max(1);
                    rendered_lines.push(RenderedChatLine {
                        animation: None,
                        line: Line::from(vec![
                            Span::raw(" ".repeat(pad)),
                            Span::styled(EDITED_TAG, edited_style),
                        ]),
                        hit: None,
                        col_hits: Vec::new(),
                        graphic_anchors: Vec::new(),
                        msg_text: full_copy_text.clone(),
                        reply_target: effective_reply_target.clone(),
                        own_action: None,
                    });
                }

                for (index, item) in body_items.into_iter().enumerate() {
                    match item {
                        ModernBodyRow::Text { text, style: fg_style, hit } => {
                            let text_w = str_width(&text);
                            let inner_pad = block_w.saturating_sub(text_w);
                            let line = Line::from(vec![
                                Span::raw(" "),
                                Span::styled("▌", Style::default().fg(accent_fg).bg(bubble_bg)),
                                Span::styled(" ", Style::default().bg(bubble_bg)),
                                Span::styled(text, fg_style.bg(bubble_bg)),
                                Span::styled(" ".repeat(inner_pad + 1), Style::default().bg(bubble_bg)),
                            ]);
                            rendered_lines.push(RenderedChatLine {
                                animation: (effect != Effect::Plain && content_rows.contains(&index))
                                    .then_some((effect, 3, text_w)),
                                line,
                                hit,
                                col_hits: Vec::new(),
                                graphic_anchors: Vec::new(),
                                msg_text: full_copy_text.clone(),
                                reply_target: effective_reply_target.clone(),
                                own_action: None,
                            });
                        }
                        ModernBodyRow::Visual(v) => {
                            let inner_pad = block_w.saturating_sub(v.width);
                            let mut spans = Vec::with_capacity(v.spans.len() + 4);
                            spans.push(Span::raw(" "));
                            spans.push(Span::styled("▌", Style::default().fg(accent_fg).bg(bubble_bg)));
                            spans.push(Span::styled(" ", Style::default().bg(bubble_bg)));
                            spans.extend(v.spans);
                            spans.push(Span::styled(
                                " ".repeat(inner_pad + 1),
                                Style::default().bg(bubble_bg),
                            ));
                            let col_hits = v
                                .hits
                                .into_iter()
                                .map(|(off, w, id)| {
                                    ((3 + off) as u16, w as u16, ChatHit::Image(id))
                                })
                                .collect();
                            let graphic_anchors = v
                                .anchors
                                .into_iter()
                                .map(|(off, cols, rows, id)| ((3 + off) as u16, cols, rows, id))
                                .collect();
                            rendered_lines.push(RenderedChatLine {
                                animation: None,
                                line: Line::from(spans),
                                hit: None,
                                col_hits,
                                graphic_anchors,
                                msg_text: full_copy_text.clone(),
                                reply_target: effective_reply_target.clone(),
                                own_action: None,
                            });
                        }
                    }
                }
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn push_attachment_lines(
    rendered_lines: &mut Vec<RenderedChatLine>,
    attachments: &[AttachmentMeta],
    max_cols: usize,
    font_size: (u16, u16),
    theme: &crate::theme::Theme,
    reply_target: Option<&ReplyTarget>,
    own_action: Option<OwnMsgAction>,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    inline_thumb_lines: &mut HashMap<(Uuid, u16, u16), Vec<Line<'static>>>,
) {
    let images: Vec<&AttachmentMeta> = attachments.iter().filter(|a| a.is_image()).collect();
    let files: Vec<&AttachmentMeta> = attachments.iter().filter(|a| !a.is_image()).collect();

    if !images.is_empty() {
        for vrow in build_inline_image_rows(
            &images,
            max_cols,
            font_size,
            None,
            thumb_cache,
            inline_thumb_lines,
        ) {
            let mut spans = Vec::with_capacity(vrow.spans.len() + 1);
            spans.push(Span::raw("       "));
            spans.extend(vrow.spans);
            let col_hits = vrow
                .hits
                .into_iter()
                .map(|(off, w, id)| ((7 + off) as u16, w as u16, ChatHit::Image(id)))
                .collect();
            let graphic_anchors = vrow
                .anchors
                .into_iter()
                .map(|(off, cols, rows, id)| ((7 + off) as u16, cols, rows, id))
                .collect();
            rendered_lines.push(RenderedChatLine {
                animation: None,
                line: Line::from(spans),
                hit: None,
                col_hits,
                graphic_anchors,
                msg_text: None,
                reply_target: reply_target.cloned(),
                own_action: own_action.clone(),
            });
        }

        let total_orig: usize = images
            .iter()
            .map(|a| a.original_size.max(0) as usize)
            .sum();
        let first_id = images.first().map(|a| ChatHit::Image(a.id));
        let summary = if images.len() == 1 {
            format!(
                "📷 {} • {} (bấm ảnh hoặc nhấn v để xem lớn)",
                images[0].filename,
                format_bytes(total_orig)
            )
        } else {
            format!(
                "📷 {} ảnh • {} (bấm ảnh hoặc nhấn v để xem lớn)",
                images.len(),
                format_bytes(total_orig)
            )
        };
        for wrapped in wrap_text(&summary, max_cols) {
            rendered_lines.push(RenderedChatLine {
                animation: None,
                line: Line::from(vec![
                    Span::raw("       "),
                    Span::styled(wrapped, theme.muted),
                ]),
                hit: first_id,
                col_hits: Vec::new(),
                graphic_anchors: Vec::new(),
                msg_text: None,
                reply_target: reply_target.cloned(),
                own_action: own_action.clone(),
            });
        }
    }

    for f in files {
        let badge = file_type_badge(&f.filename, &f.kind);
        let size_str = format_bytes(f.original_size.max(0) as usize);
        let line_text = format!(
            "📄 {badge} {} ({size_str})  [click để tải về]",
            f.filename
        );
        for wrapped in wrap_text(&line_text, max_cols) {
            rendered_lines.push(RenderedChatLine {
                animation: None,
                line: Line::from(vec![
                    Span::raw("       "),
                    Span::styled(wrapped, theme.accent),
                ]),
                hit: Some(ChatHit::File(f.id)),
                col_hits: Vec::new(),
                graphic_anchors: Vec::new(),
                msg_text: None,
                reply_target: reply_target.cloned(),
                own_action: own_action.clone(),
            });
        }
    }
}

fn push_date_divider_if_needed(
    rendered_lines: &mut Vec<RenderedChatLine>,
    last_date: &mut Option<String>,
    local_dt: DateTime<Local>,
    theme: &crate::theme::Theme,
) -> bool {
    let date_key = local_dt.format("%Y-%m-%d").to_string();
    if last_date.as_deref() != Some(date_key.as_str()) {
        if last_date.is_some() {
            rendered_lines.push(RenderedChatLine::plain(Line::default()));
        }
        let today = Local::now().format("%Y-%m-%d").to_string();
        let label = if date_key == today {
            "Today".to_string()
        } else {
            date_key.clone()
        };
        rendered_lines.push(RenderedChatLine::plain(
            Line::from(Span::styled(format!("── {label} ──"), theme.muted))
                .alignment(Alignment::Center),
        ));
        *last_date = Some(date_key);
        true
    } else {
        false
    }
}

fn push_history_header(
    rendered_lines: &mut Vec<RenderedChatLine>,
    has_more: bool,
    loading_older: bool,
    loaded_count: usize,
    theme: &crate::theme::Theme,
) {
    if loading_older {
        rendered_lines.push(RenderedChatLine::plain(
            Line::from(Span::styled(
                "⏳ Đang tải thêm tin nhắn cũ hơn...",
                theme.warning,
            ))
            .alignment(Alignment::Center),
        ));
        rendered_lines.push(RenderedChatLine::plain(Line::default()));
    } else if has_more {
        rendered_lines.push(RenderedChatLine::plain(
            Line::from(Span::styled(
                "↑ Cuộn lên để tải thêm lịch sử cũ hơn (Infinite Scroll) ↑",
                theme.muted,
            ))
            .alignment(Alignment::Center),
        ));
        rendered_lines.push(RenderedChatLine::plain(Line::default()));
    } else if loaded_count >= crate::app::HISTORY_PAGE_SIZE as usize {
        rendered_lines.push(RenderedChatLine::plain(
            Line::from(Span::styled(
                format!("── Đã tải toàn bộ lịch sử ({loaded_count} tin nhắn) ──"),
                theme.muted,
            ))
            .alignment(Alignment::Center),
        ));
        rendered_lines.push(RenderedChatLine::plain(Line::default()));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_scrolled_lines(
    frame: &mut Frame,
    msg_inner: Rect,
    rendered_lines: &[RenderedChatLine],
    scroll_from_bottom: &mut usize,
    chat_max_scroll: &mut usize,
    inner_hitbox: &mut Rect,
    jump_bottom_hitbox: &mut Rect,
    image_hitboxes: &mut Vec<(Rect, uuid::Uuid)>,
    file_hitboxes: &mut Vec<(Rect, uuid::Uuid)>,
    msg_hitboxes: &mut Vec<(Rect, String)>,
    reply_hitboxes: &mut Vec<(Rect, ReplyTarget)>,
    edit_hitboxes: &mut Vec<(Rect, MessageActionTarget)>,
    recall_hitboxes: &mut Vec<(Rect, MessageActionTarget)>,
    delete_hitboxes: &mut Vec<(Rect, MessageActionTarget)>,
    hovered_action_hint: &mut Option<&'static str>,
    hover_pos: Option<(u16, u16)>,
    screen_rows: &mut Vec<(u16, Vec<(u16, String)>)>,
    selection: Option<((u16, u16), (u16, u16))>,
    theme: &crate::theme::Theme,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    image_picker: &Picker,
    inline_image_protocols: &mut HashMap<(Uuid, u16, u16), Protocol>,
    suppress_graphics: bool,
) {
    *inner_hitbox = msg_inner;
    let total_lines = rendered_lines.len();
    let viewport_h = msg_inner.height as usize;
    let max_scroll = total_lines.saturating_sub(viewport_h);
    *chat_max_scroll = max_scroll;
    *scroll_from_bottom = (*scroll_from_bottom).min(max_scroll);

    let top_idx = max_scroll.saturating_sub(*scroll_from_bottom);
    let end_idx = (top_idx + viewport_h).min(total_lines);
    let visible = &rendered_lines[top_idx..end_idx];
    let mut visible_slice: Vec<Line<'static>> = Vec::with_capacity(viewport_h);
    let mut visible_tiles: Vec<(Rect, Uuid)> = Vec::new();

    for (row_offset, item) in visible.iter().enumerate() {
        let row_y = msg_inner.y + row_offset as u16;
        let row_rect = Rect {
            x: msg_inner.x,
            y: row_y,
            width: msg_inner.width,
            height: 1,
        };
        if let Some(hit_kind) = item.hit {
            match hit_kind {
                ChatHit::Image(id) => image_hitboxes.push((row_rect, id)),
                ChatHit::File(id) => file_hitboxes.push((row_rect, id)),
            }
        }
        for &(col_off, w, hit_kind) in &item.col_hits {
            if col_off < msg_inner.width {
                let hit_rect = Rect {
                    x: msg_inner.x + col_off,
                    y: row_y,
                    width: w.min(msg_inner.width.saturating_sub(col_off)),
                    height: 1,
                };
                match hit_kind {
                    ChatHit::Image(id) => image_hitboxes.push((hit_rect, id)),
                    ChatHit::File(id) => file_hitboxes.push((hit_rect, id)),
                }
            }
        }
        if !suppress_graphics && selection.is_none() {
            for &(col_off, cols, rows, att_id) in &item.graphic_anchors {
                if row_offset + (rows as usize) <= viewport_h
                    && col_off + cols <= msg_inner.width
                    && thumb_cache.contains_key(&att_id)
                {
                    visible_tiles.push((
                        Rect::new(msg_inner.x + col_off, row_y, cols, rows),
                        att_id,
                    ));
                }
            }
        }
        if let Some(txt) = &item.msg_text {
            msg_hitboxes.push((row_rect, txt.clone()));
        }
        if let Some(rt) = &item.reply_target {
            reply_hitboxes.push((row_rect, rt.clone()));
        }
        visible_slice.push(item.line.clone());
    }

    frame.render_widget(Paragraph::new(visible_slice), msg_inner);

    // Snapshot rendered cell symbols BEFORE painting hover icons so drag-copy never captures `↺`/`✖`.
    let buf = frame.buffer_mut();
    let sel_bg = Color::Rgb(38, 117, 198);
    let sel_fg = Color::White;
    let inner_left = msg_inner.x;
    let inner_right = msg_inner.x + msg_inner.width.saturating_sub(1);

    for y in msg_inner.y..msg_inner.y + msg_inner.height {
        let mut row_cells = Vec::with_capacity(msg_inner.width as usize);
        let sel_range = selection.and_then(|(start, end)| {
            if y < start.1 || y > end.1 {
                None
            } else if start.1 == end.1 {
                Some((start.0, end.0))
            } else if y == start.1 {
                Some((start.0, inner_right))
            } else if y == end.1 {
                Some((inner_left, end.0))
            } else {
                Some((inner_left, inner_right))
            }
        });

        for x in msg_inner.x..msg_inner.x + msg_inner.width {
            if let Some(cell) = buf.cell_mut((x, y)) {
                let sym = cell.symbol().to_string();
                if !sym.is_empty() {
                    row_cells.push((x, sym));
                }
                if let Some((lo, hi)) = sel_range {
                    if x >= lo && x <= hi {
                        cell.set_bg(sel_bg).set_fg(sel_fg);
                    }
                }
            }
        }
        screen_rows.push((y, row_cells));
    }

    if selection.is_none() {
        let tick = effects::phase();
        for (row, item) in visible.iter().enumerate() {
            if let Some((effect, col, width)) = item.animation {
                let available = (msg_inner.width as usize).saturating_sub(col);
                if available > 0 {
                    let body = Rect::new(msg_inner.x + col as u16, msg_inner.y + row as u16, width.min(available) as u16, 1);
                    effects::paint(buf, body, effect, tick, top_idx + row);
                }
            }
        }
    }

    // Render crisp ratatui-image square thumbnails AFTER taking screen_rows snapshot
    // and painting text effects so drag-to-copy never captures terminal graphics escape codes.
    if !visible_tiles.is_empty() && !suppress_graphics && selection.is_none() {
        for (tile_rect, att_id) in visible_tiles {
            let key = (att_id, tile_rect.width, tile_rect.height);
            if !inline_image_protocols.contains_key(&key) {
                if let Some(raw) = thumb_cache.get(&att_id) {
                    if let Ok(sq_img) = decode_square_image(raw) {
                        if let Ok(proto) = image_picker.new_protocol(
                            sq_img,
                            Rect::new(0, 0, tile_rect.width, tile_rect.height),
                            Resize::Scale(Some(FilterType::Lanczos3)),
                        ) {
                            if inline_image_protocols.len() >= 96 {
                                inline_image_protocols.clear();
                            }
                            inline_image_protocols.insert(key, proto);
                        }
                    }
                }
            }
            if let Some(proto) = inline_image_protocols.get(&key) {
                frame.render_widget(RatatuiImage::new(proto), tile_rect);
            }
        }
    }

    // Compact hover-only text actions (`Sửa · Thu hồi · Xóa`) directly under hovered own message
    if let Some((mx, my)) = hover_pos {
        if mx >= msg_inner.x
            && mx < msg_inner.x + msg_inner.width
            && my >= msg_inner.y
            && my < msg_inner.y + msg_inner.height
        {
            let hovered_row = (my - msg_inner.y) as usize;
            if let Some(hovered_act) = visible
                .get(hovered_row)
                .and_then(|item| item.own_action.as_ref())
            {
                let hovered_id = hovered_act.message_id;
                if let Some((action_offset, action_act)) = visible
                    .iter()
                    .enumerate()
                    .find_map(|(i, item)| {
                        item.own_action
                            .as_ref()
                            .filter(|a| a.message_id == hovered_id && a.is_action_row)
                            .map(|a| (i, a))
                    })
                {
                    let action_y = msg_inner.y + action_offset as u16;
                    let max_x = msg_inner.x + msg_inner.width;
                    let edit_w = str_width(EDIT_BTN) as u16;
                    let recall_w = str_width(RECALL_BTN) as u16;
                    let delete_w = str_width(DELETE_BTN) as u16;
                    let sep_style = Style::default()
                        .fg(Color::Rgb(90, 98, 114))
                        .add_modifier(Modifier::DIM);

                    let del_x = msg_inner.x + action_act.delete_x;
                    let del_rect = Rect {
                        x: del_x,
                        y: action_y,
                        width: delete_w.min(max_x.saturating_sub(del_x)),
                        height: 1,
                    };
                    let over_del = del_rect.width > 0
                        && mx >= del_rect.x
                        && mx < del_rect.x + del_rect.width
                        && my == del_rect.y;

                    if !action_act.is_recalled {
                        let ed_x = msg_inner.x + action_act.edit_x;
                        let ed_rect = Rect {
                            x: ed_x,
                            y: action_y,
                            width: edit_w.min(max_x.saturating_sub(ed_x)),
                            height: 1,
                        };
                        let over_ed = ed_rect.width > 0
                            && mx >= ed_rect.x
                            && mx < ed_rect.x + ed_rect.width
                            && my == ed_rect.y;

                        if ed_rect.width == edit_w {
                            let ed_style = if over_ed {
                                Style::default()
                                    .fg(Color::Rgb(255, 214, 112))
                                    .add_modifier(Modifier::UNDERLINED)
                            } else {
                                Style::default()
                                    .fg(Color::Rgb(168, 178, 198))
                                    .add_modifier(Modifier::DIM)
                            };
                            frame.render_widget(
                                Paragraph::new(Span::styled(EDIT_BTN, ed_style)),
                                ed_rect,
                            );
                            edit_hitboxes.push((ed_rect, action_act.target.clone()));
                        }

                        // Subtle dot separator between Sửa and Thu hồi
                        let sep1_x = ed_x + edit_w;
                        if sep1_x + 3 <= max_x {
                            frame.render_widget(
                                Paragraph::new(Span::styled(" · ", sep_style)),
                                Rect::new(sep1_x, action_y, 3, 1),
                            );
                        }

                        let rec_x = msg_inner.x + action_act.recall_x;
                        let rec_rect = Rect {
                            x: rec_x,
                            y: action_y,
                            width: recall_w.min(max_x.saturating_sub(rec_x)),
                            height: 1,
                        };
                        let over_rec = rec_rect.width > 0
                            && mx >= rec_rect.x
                            && mx < rec_rect.x + rec_rect.width
                            && my == rec_rect.y;

                        if rec_rect.width == recall_w {
                            let rec_style = if over_rec {
                                Style::default()
                                    .fg(Color::Rgb(115, 200, 255))
                                    .add_modifier(Modifier::UNDERLINED)
                            } else {
                                Style::default()
                                    .fg(Color::Rgb(168, 178, 198))
                                    .add_modifier(Modifier::DIM)
                            };
                            frame.render_widget(
                                Paragraph::new(Span::styled(RECALL_BTN, rec_style)),
                                rec_rect,
                            );
                            recall_hitboxes.push((rec_rect, action_act.target.clone()));
                        }

                        // Subtle dot separator between Thu hồi and Xóa
                        let sep2_x = rec_x + recall_w;
                        if sep2_x + 3 <= max_x {
                            frame.render_widget(
                                Paragraph::new(Span::styled(" · ", sep_style)),
                                Rect::new(sep2_x, action_y, 3, 1),
                            );
                        }

                        if over_ed {
                            *hovered_action_hint = Some("Click Sửa để chỉnh sửa tin nhắn");
                        } else if over_rec {
                            *hovered_action_hint = Some("Click Thu hồi để thu hồi tin nhắn");
                        } else if over_del {
                            *hovered_action_hint =
                                Some("Click Xóa để chọn xóa phía tôi / tất cả mọi người");
                        }
                    } else if over_del {
                        *hovered_action_hint =
                            Some("Click Xóa để chọn xóa phía tôi / tất cả mọi người");
                    }

                    if del_rect.width == delete_w {
                        let del_style = if over_del {
                            Style::default()
                                .fg(Color::Rgb(255, 118, 126))
                                .add_modifier(Modifier::UNDERLINED)
                        } else {
                            Style::default()
                                .fg(Color::Rgb(196, 122, 128))
                                .add_modifier(Modifier::DIM)
                        };
                        frame.render_widget(
                            Paragraph::new(Span::styled(DELETE_BTN, del_style)),
                            del_rect,
                        );
                        delete_hitboxes.push((del_rect, action_act.target.clone()));
                    }
                }
            }
        }
    }

    // Floating clickable pill when scrolled up into history
    if *scroll_from_bottom > 0 && msg_inner.width >= 30 && msg_inner.height >= 2 {
        let pill = if cfg!(target_os = "macos") {
            " ↓ Về tin mới nhất (e) "
        } else {
            " ↓ Về tin mới nhất (End) "
        };
        let pill_w = str_width(pill) as u16;
        let pill_rect = Rect {
            x: msg_inner.x + msg_inner.width.saturating_sub(pill_w + 1),
            y: msg_inner.y + msg_inner.height.saturating_sub(1),
            width: pill_w,
            height: 1,
        };
        *jump_bottom_hitbox = pill_rect;
        frame.render_widget(
            Paragraph::new(Span::styled(pill, theme.status_input)),
            pill_rect,
        );
    }
}

fn typing_dots() -> &'static str {
    let ms = Utc::now().timestamp_millis();
    match (ms / 450) % 3 {
        0 => ".",
        1 => "..",
        _ => "...",
    }
}

pub fn format_room_typing(users: &[String], dots: &str) -> Option<String> {
    match users.len() {
        0 => None,
        1 => Some(format!("✎ @{} đang gõ{dots}", users[0])),
        2 => Some(format!("✎ @{}, @{} đang gõ{dots}", users[0], users[1])),
        3 => Some(format!(
            "✎ @{}, @{}, @{} đang gõ{dots}",
            users[0], users[1], users[2]
        )),
        n => Some(format!(
            "✎ @{}, @{}, @{} và {} người đang gõ{dots}",
            users[0],
            users[1],
            users[2],
            n - 3
        )),
    }
}

fn color_for_username(username: &str) -> Style {
    const PALETTE: &[Color] = &[
        Color::Green,
        Color::Cyan,
        Color::Yellow,
        Color::Magenta,
        Color::LightGreen,
        Color::LightCyan,
        Color::LightMagenta,
        Color::Rgb(255, 184, 108),
    ];
    let hash = username
        .bytes()
        .fold(0usize, |acc, b| acc.wrapping_mul(31).wrapping_add(b as usize));
    Style::default()
        .fg(PALETTE[hash % PALETTE.len()])
        .add_modifier(Modifier::BOLD)
}

fn format_short_time(dt: DateTime<Utc>) -> String {
    let local = dt.with_timezone(&Local);
    let now = Local::now();
    if local.date_naive() == now.date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%m-%d %H:%M").to_string()
    }
}

fn str_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

fn truncate_str(s: &str, max_cols: usize) -> String {
    if max_cols == 0 {
        return String::new();
    }
    if str_width(s) <= max_cols {
        return s.to_string();
    }
    let mut out = String::new();
    let mut cols = 0usize;
    let limit = max_cols.saturating_sub(1);
    for ch in s.chars() {
        let w = ch.width().unwrap_or(0);
        if cols + w > limit {
            break;
        }
        out.push(ch);
        cols += w;
    }
    out.push('…');
    out
}

fn wrap_text(text: &str, max_cols: usize) -> Vec<String> {
    let mut out = Vec::new();
    for raw_line in text.split('\n') {
        if raw_line.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut cur_w = 0usize;

        for word in raw_line.split_inclusive(' ') {
            let word_w = str_width(word);
            if cur_w > 0 && cur_w + word_w > max_cols {
                out.push(current.trim_end().to_string());
                current.clear();
                cur_w = 0;
            }
            if word_w > max_cols {
                for ch in word.chars() {
                    let cw = ch.width().unwrap_or(0);
                    if cur_w + cw > max_cols && !current.is_empty() {
                        out.push(current);
                        current = String::new();
                        cur_w = 0;
                    }
                    current.push(ch);
                    cur_w += cw;
                }
            } else {
                current.push_str(word);
                cur_w += word_w;
            }
        }
        if !current.is_empty() {
            out.push(current.trim_end().to_string());
        }
    }
    if out.is_empty() {
        out.push(String::new());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::{buffer::Buffer, widgets::Widget};

    #[test]
    fn snow_preserves_message_text_in_both_chat_layouts() {
        let theme = crate::theme::Theme::default();
        let area = Rect::new(0, 0, 40, 1);
        for layout in [ChatUiStyle::Modern, ChatUiStyle::Basic] {
            for is_me in [true, false] {
                for content in ["Chào bạn", "👋 Chào bạn"] {
                    let mut lines = Vec::new();
                    let empty_thumbs = HashMap::new();
                    let mut inline_cache = HashMap::new();
                    push_chat_message(
                        &mut lines,
                        layout,
                        is_me,
                        false,
                        false,
                        false,
                        false,
                        String::new(),
                        theme.text,
                        String::new(),
                        None,
                        None,
                        ReplyTarget {
                            message_id: 1,
                            sender_label: String::new(),
                            preview: content.to_owned(),
                        },
                        None,
                        Effect::Snow,
                        content,
                        &[],
                        area.width as usize,
                        (10, 20),
                        &theme,
                        &empty_thumbs,
                        &mut inline_cache,
                    );
                    let item = &lines[0];
                    let (effect, col, width) = item.animation.unwrap();
                    let body = Rect::new(col as u16, 0, width as u16, 1);
                    let mut before = Buffer::empty(area);
                    Paragraph::new(item.line.clone()).render(area, &mut before);
                    assert_eq!(before[(body.x - 1, 0)].symbol(), " ");
                    for tick in 0..5 {
                        let mut after = before.clone();
                        effects::paint(&mut after, body, effect, tick, 0);
                        for x in body.x..body.right() {
                            assert_eq!(after[(x, 0)].symbol(), before[(x, 0)].symbol());
                        }
                        if tick == 0 {
                            assert_eq!(after[(body.x - 1, 0)].symbol(), "˙");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn room_typing_formats_up_to_three_plus_remainder() {
        assert_eq!(format_room_typing(&[], "..."), None);
        assert_eq!(
            format_room_typing(&["dat".into()], "...").as_deref(),
            Some("✎ @dat đang gõ...")
        );
        assert_eq!(
            format_room_typing(&["dat".into(), "lan".into()], "...").as_deref(),
            Some("✎ @dat, @lan đang gõ...")
        );
        assert_eq!(
            format_room_typing(&["dat".into(), "lan".into(), "minh".into()], "...").as_deref(),
            Some("✎ @dat, @lan, @minh đang gõ...")
        );
        assert_eq!(
            format_room_typing(
                &[
                    "dat".into(),
                    "lan".into(),
                    "minh".into(),
                    "hung".into(),
                    "an".into(),
                ],
                "..."
            )
            .as_deref(),
            Some("✎ @dat, @lan, @minh và 2 người đang gõ...")
        );
    }
}
