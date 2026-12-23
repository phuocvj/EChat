use chrono::{DateTime, Local, Utc};
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use ratatui_image::{FilterType, Image as RatatuiImage, Resize};
use std::collections::HashMap;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};
use uuid::Uuid;

use crate::app::{App, ChatFocus, Overlay};
use crate::media::{decode_square_image, render_square_thumb_lines, MAX_IMAGES_PER_SEND};
use crate::models::{AttachmentMeta, SocialPost};
use crate::social::{flatten_comments_tree, SocialFeedFilter, SocialReplyTarget, MAX_COMMENT_DEPTH};
use crate::theme::Theme;
use crate::ui::{centered_rect, render_multiline_input, wrap_text_lines};

const POST_PLACEHOLDER: &str = "Bạn đang nghĩ gì? Click vào đây hoặc nhấn i để viết bài (Ctrl+Enter xuống dòng, Ctrl+P/Ctrl+V đính kèm ảnh)...";
const COMMENT_PLACEHOLDER_ROOT: &str = "Nhập bình luận (Cấp 1) rồi nhấn Enter để gửi...";
const COMMENT_PLACEHOLDER_REPLY: &str = "Nhập câu trả lời rồi nhấn Enter để gửi...";

#[derive(Clone)]
enum SocialRowHit {
    PostUpvote(i64),
    PostDownvote(i64),
    PostComment(i64),
    PostDelete(i64),
    PostImage(Uuid),
    CommentUpvote(i64),
    CommentDownvote(i64),
    CommentReply(SocialReplyTarget),
    CommentDelete(i64),
}

struct RenderedSocialLine {
    line: Line<'static>,
    card_post_id: Option<i64>,
    row_comment_id: Option<i64>,
    col_hits: Vec<(u16, u16, SocialRowHit)>,
    graphic_anchors: Vec<(u16, u16, u16, Uuid)>,
}

impl RenderedSocialLine {
    fn plain(line: Line<'static>) -> Self {
        Self {
            line,
            card_post_id: None,
            row_comment_id: None,
            col_hits: Vec::new(),
            graphic_anchors: Vec::new(),
        }
    }
}

/// Renders the Left Sidebar body when Menu #4 (Social Net) is active.
pub fn render_sidebar_list(frame: &mut Frame, list_area: Rect, app: &mut App) {
    let theme = &app.theme;
    if list_area.height < 5 || list_area.width < 10 {
        return;
    }

    let [filters_area, sep_area, posts_area] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Min(1),
    ])
    .areas(list_area);

    let filters = [
        (SocialFeedFilter::Latest, "🌐 Mới nhất"),
        (SocialFeedFilter::Top, "🔥 Nổi bật"),
        (SocialFeedFilter::Mine, "👤 Bài của tôi"),
    ];

    for (idx, (filt, label)) in filters.iter().enumerate() {
        let row_rect = Rect {
            x: filters_area.x,
            y: filters_area.y + idx as u16,
            width: filters_area.width,
            height: 1,
        };
        match filt {
            SocialFeedFilter::Latest => app.social.hitboxes.filter_latest = row_rect,
            SocialFeedFilter::Top => app.social.hitboxes.filter_top = row_rect,
            SocialFeedFilter::Mine => app.social.hitboxes.filter_mine = row_rect,
        }
        let active = app.social.filter == *filt;
        let row_style = if active {
            theme.selected_row
        } else {
            theme.text
        };
        let prefix = if active { "▌ " } else { "  " };
        let w = row_rect.width as usize;
        let text = format!("{prefix}{label}");
        let pad = w.saturating_sub(str_width(&text));
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(prefix, if active { theme.accent } else { theme.muted }),
                Span::styled(format!("{label}{}", " ".repeat(pad)), row_style),
            ])),
            row_rect,
        );
    }

    let count = app.social.posts.len();
    let sep_label = format!("─ Bài viết ({count}) ");
    let rem = (sep_area.width as usize).saturating_sub(str_width(&sep_label));
    frame.render_widget(
        Paragraph::new(format!("{sep_label}{}", "─".repeat(rem))).style(theme.muted),
        sep_area,
    );

    app.social.hitboxes.sidebar_posts_area = posts_area;
    if app.social.posts.is_empty() {
        let msg = if app.social.loading_initial {
            "⏳ Đang tải bảng tin..."
        } else {
            "Chưa có bài viết nào.\nNhấn c để đăng bài đầu tiên!"
        };
        frame.render_widget(
            Paragraph::new(msg)
                .style(theme.muted)
                .alignment(Alignment::Center),
            posts_area,
        );
        return;
    }

    let visible_items = (posts_area.height as usize / 2).max(1);
    let selected_idx = app
        .social
        .selected_post_id
        .and_then(|id| app.social.posts.iter().position(|p| p.id == id))
        .unwrap_or(0);

    if selected_idx < app.social.sidebar_scroll {
        app.social.sidebar_scroll = selected_idx;
    } else if selected_idx >= app.social.sidebar_scroll + visible_items {
        app.social.sidebar_scroll = selected_idx + 1 - visible_items;
    }
    let max_sb = app.social.posts.len().saturating_sub(visible_items);
    app.social.sidebar_scroll = app.social.sidebar_scroll.min(max_sb);

    let w = posts_area.width as usize;
    for (row_i, post) in app
        .social
        .posts
        .iter()
        .skip(app.social.sidebar_scroll)
        .take(visible_items)
        .enumerate()
    {
        let y = posts_area.y + (row_i * 2) as u16;
        if y + 1 >= posts_area.y + posts_area.height {
            break;
        }
        let item_rect = Rect {
            x: posts_area.x,
            y,
            width: posts_area.width,
            height: 2,
        };
        app.social.hitboxes.sidebar_post_rows.push((item_rect, post.id));

        let is_selected = Some(post.id) == app.social.selected_post_id;
        let is_opened = Some(post.id) == app.social.opened_post_id;
        let bg_style = if is_selected || is_opened {
            theme.selected_row
        } else {
            theme.text
        };
        let bar_style = if is_opened {
            theme.success
        } else if is_selected {
            theme.accent
        } else {
            theme.muted
        };

        let score_str = if post.score >= 0 {
            format!("▲{}", post.score)
        } else {
            format!("▼{}", post.score.abs())
        };
        let meta_right = format!("{score_str} 💬{}", post.comment_count);
        let author_budget = w.saturating_sub(str_width(&meta_right) + 4);
        let author_lbl = truncate_str(&format!("@{}", post.author_username), author_budget);
        let pad1 = w.saturating_sub(2 + str_width(&author_lbl) + str_width(&meta_right) + 1);

        let line1 = Line::from(vec![
            Span::styled(if is_selected || is_opened { "▌ " } else { "  " }, bar_style),
            Span::styled(author_lbl, bg_style),
            Span::styled(" ".repeat(pad1), bg_style),
            Span::styled(
                meta_right,
                if post.my_vote > 0 {
                    theme.success
                } else if post.my_vote < 0 {
                    theme.error
                } else {
                    theme.muted
                },
            ),
            Span::styled(" ", bg_style),
        ]);

        let single_line = post
            .content
            .replace("\r\n", " ")
            .replace(['\n', '\r'], " ");
        let snippet_raw = if !single_line.trim().is_empty() {
            if !post.attachments.is_empty() {
                format!("📷 {}", single_line.trim())
            } else {
                single_line.trim().to_string()
            }
        } else if !post.attachments.is_empty() {
            format!("📷 {} ảnh", post.attachments.len())
        } else {
            "(Không có nội dung)".to_string()
        };
        let snippet = truncate_str(&snippet_raw, w.saturating_sub(3));
        let pad2 = w.saturating_sub(2 + str_width(&snippet));
        let line2 = Line::from(vec![
            Span::styled(if is_selected || is_opened { "▌ " } else { "  " }, bar_style),
            Span::styled(
                format!("{snippet}{}", " ".repeat(pad2)),
                if is_selected || is_opened {
                    theme.selected_row
                } else {
                    theme.muted
                },
            ),
        ]);

        frame.render_widget(Paragraph::new(vec![line1, line2]), item_rect);
    }
}

/// Renders the Right Main Pane when Menu #4 (Social Net) is active.
pub fn render_main_pane(frame: &mut Frame, area: Rect, app: &mut App) {
    app.social.post_line_offsets.clear();
    app.social.comment_line_offsets.clear();

    if app.social.opened_post_id.is_some() {
        render_post_detail_pane(frame, area, app);
    } else {
        render_feed_pane(frame, area, app);
    }
}

fn render_feed_pane(frame: &mut Frame, area: Rect, app: &mut App) {
    let composer_h = social_composer_height(app, area.width, area.height);
    let [header_area, composer_area, feed_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(composer_h),
        Constraint::Min(5),
    ])
    .areas(area);

    render_feed_header(frame, header_area, app);
    render_post_composer(frame, composer_area, app);
    render_posts_feed(frame, feed_area, app);
}

fn render_feed_header(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let menu_btn = " [F2: Chức năng] ";
    let btn_w = str_width(menu_btn) as u16;
    let left_w = area.width.saturating_sub(btn_w + 1);

    if left_w > 0 {
        let title_str = format!(
            " 🌐 Social Net • {} ({} bài)",
            app.social.filter.label(),
            app.social.posts.len()
        );
        frame.render_widget(
            Paragraph::new(Span::styled(
                truncate_str(&title_str, left_w as usize),
                theme.title,
            )),
            Rect::new(area.x, area.y, left_w, 1),
        );
    }

    if area.width >= btn_w {
        let btn_rect = Rect::new(
            area.x + area.width.saturating_sub(btn_w),
            area.y,
            btn_w,
            1,
        );
        app.social.hitboxes.btn_social_menu = btn_rect;
        frame.render_widget(
            Paragraph::new(Span::styled(menu_btn, theme.status_help)),
            btn_rect,
        );
    }
}

/// Renders the F2 interactive popup menu listing all Social Net functions.
pub fn render_social_menu(frame: &mut Frame, area: Rect, app: &mut App, selected: usize) {
    let entries = app.social_menu_entries();
    let title = if app.social.opened_post_id.is_some() {
        " 🌐 Chức Năng Chi Tiết Bài Viết (F2) "
    } else {
        " 🌐 Chức Năng Social Net (F2) "
    };

    let popup_w = 62u16.min(area.width.saturating_sub(2).max(40));
    let popup_h = (entries.len() as u16 + 4).min(area.height.saturating_sub(1).max(8));
    let popup = centered_rect(popup_w, popup_h, area);
    frame.render_widget(Clear, popup);

    let theme = &app.theme;
    let bottom = Line::from(vec![
        Span::styled(" Chọn ", theme.muted),
        Span::styled("<↑/↓>", theme.key),
        Span::styled(" Thực hiện ", theme.muted),
        Span::styled("<Enter/Click>", theme.key),
        Span::styled(" Đóng ", theme.muted),
        Span::styled("<Esc/F2> ", theme.key),
    ])
    .centered();

    let block = Block::default()
        .title(Line::from(Span::styled(title, theme.title)).centered())
        .title_bottom(bottom)
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    app.social.hitboxes.menu_rows.clear();
    let w = inner.width as usize;

    for (idx, entry) in entries.iter().enumerate() {
        let row_y = inner.y + idx as u16;
        if row_y >= inner.y + inner.height {
            break;
        }
        let row_rect = Rect::new(inner.x, row_y, inner.width, 1);
        app.social.hitboxes.menu_rows.push((row_rect, entry.action));

        let is_sel = idx == selected;
        let row_style = if is_sel {
            theme.selected_row
        } else {
            theme.text
        };
        let key_badge = format!("[{}]", entry.key_hint);
        let key_w = str_width(&key_badge);
        let prefix = if is_sel { " ▌ " } else { "   " };
        let label_budget = w.saturating_sub(3 + key_w + 2);
        let label = truncate_str(entry.label, label_budget);
        let pad = w.saturating_sub(3 + str_width(&label) + key_w + 1);

        let line = Line::from(vec![
            Span::styled(prefix, if is_sel { theme.accent } else { theme.muted }),
            Span::styled(label, row_style),
            Span::styled(" ".repeat(pad), row_style),
            Span::styled(key_badge, if is_sel { theme.key } else { theme.accent }),
            Span::styled(" ", row_style),
        ]);
        frame.render_widget(Paragraph::new(line), row_rect);
    }
}

fn social_composer_height(app: &App, area_w: u16, total_h: u16) -> u16 {
    let focused = app.chat_focus == ChatFocus::Composer;
    let inner_w = area_w.saturating_sub(2).max(1) as usize;
    let placeholder_rows = if app.social.post_input.is_empty() && !focused {
        wrap_text_lines(POST_PLACEHOLDER, inner_w).len() as u16
    } else {
        0
    };
    let text_lines = app.social.post_input.line_count().clamp(1, 4) as u16;
    let input_rows = if focused {
        text_lines.max(2)
    } else {
        text_lines.max(placeholder_rows).max(1)
    };
    let img_strip: u16 = if app.social.pending_images.is_empty() && app.social.upload_status.is_none()
    {
        0
    } else {
        1
    };
    // 2 borders + input_rows + img_strip + 1 toolbar row
    let desired = 2 + input_rows + img_strip + 1;
    let max_h = total_h.saturating_sub(6).max(5);
    desired.min(max_h).max(4)
}

fn render_post_composer(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let focused = app.chat_focus == ChatFocus::Composer;
    app.social.hitboxes.composer_area = area;

    let char_count = app.social.post_input.as_str().chars().count();
    let img_count = app.social.pending_images.len();
    let title = if let Some(status) = &app.social.upload_status {
        format!(" ⏳ {status} ")
    } else if img_count > 0 {
        format!(" ✍ Đăng bài mới ({char_count}/8000 • 📷 {img_count}/{MAX_IMAGES_PER_SEND} ảnh) ")
    } else {
        format!(" ✍ Đăng bài mới ({char_count}/8000) ")
    };

    let block = Block::default()
        .title(Line::from(Span::styled(
            title,
            if app.social.uploading_post {
                theme.warning
            } else if focused {
                theme.accent
            } else {
                theme.title
            },
        )))
        .borders(Borders::ALL)
        .border_style(if focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 2 || inner.width < 12 {
        return;
    }

    let has_img_strip =
        !app.social.pending_images.is_empty() || app.social.upload_status.is_some();
    let (input_area, img_area_opt, toolbar_area) = if has_img_strip && inner.height >= 3 {
        let [inp, img, bar] = Layout::vertical([
            Constraint::Min(1),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(inner);
        (inp, Some(img), bar)
    } else {
        let [inp, bar] =
            Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
        (inp, None, bar)
    };

    let lines = render_multiline_input(
        &app.social.post_input,
        input_area.width as usize,
        input_area.height as usize,
        focused && !app.social.uploading_post,
        POST_PLACEHOLDER,
        theme,
    );
    frame.render_widget(Paragraph::new(lines), input_area);

    // Pending image chips strip (each chip clickable to remove)
    if let Some(img_area) = img_area_opt {
        if let Some(status) = &app.social.upload_status {
            frame.render_widget(
                Paragraph::new(Span::styled(format!("⏳ {status}"), theme.warning)),
                img_area,
            );
        } else {
            let mut spans: Vec<Span<'static>> = Vec::new();
            let mut cur_x = img_area.x;
            let max_x = img_area.x + img_area.width;

            let prefix = "📷 Đính kèm: ";
            spans.push(Span::styled(prefix, theme.accent));
            cur_x = cur_x.saturating_add(str_width(prefix) as u16);

            let clear_lbl = "[✕ Xóa ảnh]";
            let clear_w = str_width(clear_lbl) as u16;
            let chip_limit = max_x.saturating_sub(clear_w + 1);

            for (idx, img) in app.social.pending_images.iter().enumerate() {
                let short_name = truncate_str(&img.filename, 16);
                let chip = format!("[{short_name} ×]");
                let cw = str_width(&chip) as u16;
                if cur_x + cw + 1 > chip_limit {
                    let rem = app.social.pending_images.len() - idx;
                    spans.push(Span::styled(format!("+{rem} ảnh "), theme.muted));
                    break;
                }
                let chip_rect = Rect::new(cur_x, img_area.y, cw, 1);
                app.social.hitboxes.pending_img_remove_btns.push((chip_rect, idx));
                spans.push(Span::styled(
                    chip,
                    Style::default()
                        .fg(Color::Rgb(160, 220, 255))
                        .bg(Color::Rgb(34, 42, 58)),
                ));
                spans.push(Span::raw(" "));
                cur_x = cur_x.saturating_add(cw + 1);
            }

            if cur_x + clear_w <= max_x {
                let pad = max_x.saturating_sub(cur_x + clear_w) as usize;
                if pad > 0 {
                    spans.push(Span::raw(" ".repeat(pad)));
                }
                let clear_rect = Rect::new(max_x.saturating_sub(clear_w), img_area.y, clear_w, 1);
                app.social.hitboxes.btn_clear_images = clear_rect;
                spans.push(Span::styled(clear_lbl, theme.error));
            }
            frame.render_widget(Paragraph::new(Line::from(spans)), img_area);
        }
    }

    // Bottom toolbar with clickable buttons
    let img_btn = " [📷 +Ảnh] ";
    let paste_btn = " [📋 Dán] ";
    let post_btn = if app.social.uploading_post {
        " [⏳ Đang đăng...] "
    } else {
        " [🚀 Đăng bài] "
    };

    let img_w = str_width(img_btn) as u16;
    let paste_w = str_width(paste_btn) as u16;
    let post_w = str_width(post_btn) as u16;
    let total_w = toolbar_area.width;

    let mut cur_x = toolbar_area.x;
    if cur_x + img_w <= toolbar_area.x + total_w {
        let r = Rect::new(cur_x, toolbar_area.y, img_w, 1);
        app.social.hitboxes.btn_attach_image = r;
        frame.render_widget(
            Paragraph::new(Span::styled(
                img_btn,
                Style::default()
                    .fg(Color::Rgb(115, 210, 255))
                    .add_modifier(Modifier::BOLD),
            )),
            r,
        );
        cur_x += img_w + 1;
    }

    if cur_x + paste_w <= toolbar_area.x + total_w.saturating_sub(post_w + 1) {
        let r = Rect::new(cur_x, toolbar_area.y, paste_w, 1);
        app.social.hitboxes.btn_paste = r;
        frame.render_widget(
            Paragraph::new(Span::styled(paste_btn, theme.muted)),
            r,
        );
        cur_x += paste_w + 1;
    }

    let hint_budget = toolbar_area
        .x
        .saturating_add(total_w)
        .saturating_sub(post_w + 1)
        .saturating_sub(cur_x);
    if hint_budget >= 20 {
        let hint = if focused {
            "Enter: Đăng • Ctrl+Enter: Xuống dòng • Esc: Xem tin"
        } else {
            "Nhấn i/c hoặc click để soạn bài"
        };
        let hint_str = truncate_str(hint, hint_budget as usize);
        frame.render_widget(
            Paragraph::new(Span::styled(hint_str, theme.muted)),
            Rect::new(cur_x, toolbar_area.y, hint_budget, 1),
        );
    }

    if total_w >= post_w {
        let r = Rect::new(
            toolbar_area.x + total_w.saturating_sub(post_w),
            toolbar_area.y,
            post_w,
            1,
        );
        app.social.hitboxes.btn_publish_post = r;
        frame.render_widget(
            Paragraph::new(Span::styled(
                post_btn,
                if app.social.uploading_post {
                    theme.warning
                } else {
                    theme.status_input
                },
            )),
            r,
        );
    }
}

fn render_posts_feed(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let feed_focused = app.chat_focus == ChatFocus::Sidebar;
    let title = format!(
        " 📰 Bảng tin ({} bài • Cuộn vô hạn) ",
        app.social.posts.len()
    );
    let block = Block::default()
        .title(Line::from(Span::styled(title, theme.title)))
        .borders(Borders::ALL)
        .border_style(if feed_focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);

    app.social.hitboxes.feed_area = inner;
    if inner.width < 14 || inner.height < 2 {
        return;
    }

    if app.social.posts.is_empty() {
        let msg = if app.social.loading_initial {
            "⏳ Đang tải bảng tin Social Net..."
        } else {
            "Chưa có bài viết nào trong bảng tin!\nHãy viết bài đầu tiên ở khung phía trên (hỗ trợ đính kèm tối đa 9 ảnh)."
        };
        frame.render_widget(
            Paragraph::new(msg)
                .style(theme.muted)
                .alignment(Alignment::Center),
            inner,
        );
        app.social.feed_max_scroll = 0;
        app.social.feed_scroll = 0;
        return;
    }

    let my_id = app.session.as_ref().map(|s| s.user_id);
    let pane_w = inner.width as usize;
    let font_size = app.image_picker.font_size();
    let posts_snapshot: Vec<SocialPost> = app.social.posts.clone();
    let selected_id = app.social.selected_post_id;

    let mut rendered: Vec<RenderedSocialLine> = Vec::with_capacity(posts_snapshot.len() * 8);
    for post in &posts_snapshot {
        let start_line = rendered.len();
        app.social.post_line_offsets.insert(post.id, start_line);
        let is_selected = Some(post.id) == selected_id;
        push_post_card(
            &mut rendered,
            post,
            my_id,
            is_selected,
            pane_w,
            font_size,
            theme,
            &app.thumb_cache,
            &mut app.inline_thumb_lines,
            true,
        );
        rendered.push(RenderedSocialLine::plain(Line::default()));
    }

    // Infinite scroll footer indicator
    let footer_line = if app.social.loading_more {
        Line::from(Span::styled(
            "  ⏳ Đang tải thêm bài viết cũ hơn...",
            theme.warning,
        ))
    } else if app.social.has_more {
        Line::from(Span::styled(
            "  ↓ Cuộn xuống để tự động tải thêm bài viết...",
            theme.muted,
        ))
    } else {
        Line::from(Span::styled(
            "  ────────── Đã hiển thị toàn bộ bài viết ──────────",
            theme.muted,
        ))
    };
    rendered.push(RenderedSocialLine::plain(footer_line));

    let viewport_h = inner.height as usize;
    let max_scroll = rendered.len().saturating_sub(viewport_h);
    app.social.feed_max_scroll = max_scroll;
    app.social.feed_scroll = app.social.feed_scroll.min(max_scroll);

    let suppress_graphics = app.overlay != Overlay::None || app.show_update_modal;
    render_social_viewport(
        frame,
        inner,
        &rendered,
        app.social.feed_scroll,
        &mut app.social.hitboxes,
        &app.thumb_cache,
        &app.image_picker,
        &mut app.inline_image_protocols,
        suppress_graphics,
    );

    // Floating jump-to-top pill when scrolled down
    if app.social.feed_scroll > 0 && inner.width >= 24 && inner.height >= 2 {
        let pill = " ↑ Lên đầu (g) ";
        let pill_w = str_width(pill) as u16;
        let pill_rect = Rect::new(
            inner.x + inner.width.saturating_sub(pill_w + 1),
            inner.y + inner.height.saturating_sub(1),
            pill_w,
            1,
        );
        app.social.hitboxes.btn_jump_top = pill_rect;
        frame.render_widget(
            Paragraph::new(Span::styled(pill, app.theme.status_normal)),
            pill_rect,
        );
    }
}

fn render_post_detail_pane(frame: &mut Frame, area: Rect, app: &mut App) {
    let Some(post) = app.social.opened_post().cloned() else {
        app.social_close_post();
        return;
    };

    let comment_composer_h = social_comment_composer_height(app, area.width, area.height);
    let [top_bar, body_area, composer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length(comment_composer_h),
    ])
    .areas(area);

    // Compact 1-line top bar with clickable [← Quay lại] & [F2: Chức năng]
    {
        let theme = &app.theme;
        let back_lbl = " ← Quay lại (Esc) ";
        let back_w = str_width(back_lbl) as u16;
        let menu_lbl = " [F2: Chức năng] ";
        let menu_w = str_width(menu_lbl) as u16;

        if top_bar.width >= back_w {
            let r = Rect::new(top_bar.x, top_bar.y, back_w, 1);
            app.social.hitboxes.btn_back_to_feed = r;
            frame.render_widget(Paragraph::new(Span::styled(back_lbl, theme.status_normal)), r);
        }

        let mid_x = top_bar.x + back_w + 1;
        let right_edge = top_bar.x + top_bar.width.saturating_sub(menu_w + 1);
        if right_edge > mid_x {
            let mid_w = right_edge - mid_x;
            let info = format!(
                "Bài #{} • @{} • 💬 {} bình luận",
                post.id, post.author_username, post.comment_count
            );
            frame.render_widget(
                Paragraph::new(Span::styled(truncate_str(&info, mid_w as usize), theme.title)),
                Rect::new(mid_x, top_bar.y, mid_w, 1),
            );
        }

        if top_bar.width >= back_w + menu_w + 1 {
            let btn_rect = Rect::new(
                top_bar.x + top_bar.width.saturating_sub(menu_w),
                top_bar.y,
                menu_w,
                1,
            );
            app.social.hitboxes.btn_social_menu = btn_rect;
            frame.render_widget(Paragraph::new(Span::styled(menu_lbl, theme.status_help)), btn_rect);
        }
    }

    // Body: Full Post + 3-Level Nested Comments Tree
    {
        let theme = &app.theme;
        let detail_focused = app.chat_focus == ChatFocus::Sidebar;
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(if detail_focused {
                theme.border
            } else {
                theme.border_inactive
            });
        let inner = block.inner(body_area);
        frame.render_widget(block, body_area);
        app.social.hitboxes.detail_scroll_area = inner;

        if inner.width >= 14 && inner.height >= 2 {
            let my_id = app.session.as_ref().map(|s| s.user_id);
            let pane_w = inner.width as usize;
            let font_size = app.image_picker.font_size();
            let comments = app.social.opened_comments().to_vec();
            let flat_comments = flatten_comments_tree(&comments);
            let selected_cid = app.social.selected_comment_id;

            let mut rendered: Vec<RenderedSocialLine> = Vec::new();
            push_post_card(
                &mut rendered,
                &post,
                my_id,
                false,
                pane_w,
                font_size,
                theme,
                &app.thumb_cache,
                &mut app.inline_thumb_lines,
                false,
            );
            rendered.push(RenderedSocialLine::plain(Line::default()));

            // Comments section header
            let hdr_txt = format!(
                " ═══ 💬 Bình luận ({}) • Tối đa 3 cấp ═══ ",
                comments.len()
            );
            rendered.push(RenderedSocialLine::plain(Line::from(Span::styled(
                hdr_txt,
                theme.accent,
            ))));
            rendered.push(RenderedSocialLine::plain(Line::default()));

            if app.social.comments_loading && flat_comments.is_empty() {
                rendered.push(RenderedSocialLine::plain(Line::from(Span::styled(
                    "  ⏳ Đang tải bình luận...",
                    theme.warning,
                ))));
            } else if flat_comments.is_empty() {
                rendered.push(RenderedSocialLine::plain(Line::from(Span::styled(
                    "  Chưa có bình luận nào. Nhấn i hoặc click ô nhập bên dưới để bình luận đầu tiên!",
                    theme.muted,
                ))));
            } else {
                for item in &flat_comments {
                    let c = &item.comment;
                    let start_line = rendered.len();
                    app.social.comment_line_offsets.insert(c.id, start_line);
                    let is_sel = Some(c.id) == selected_cid;
                    let can_delete = my_id == Some(c.author_id) || my_id == Some(post.author_id);

                    push_comment_node(
                        &mut rendered,
                        item,
                        is_sel,
                        can_delete,
                        pane_w,
                        theme,
                    );
                    rendered.push(RenderedSocialLine::plain(Line::default()));
                }
            }

            let viewport_h = inner.height as usize;
            let max_scroll = rendered.len().saturating_sub(viewport_h);
            app.social.detail_max_scroll = max_scroll;
            app.social.detail_scroll = app.social.detail_scroll.min(max_scroll);

            let suppress_graphics = app.overlay != Overlay::None || app.show_update_modal;
            render_social_viewport(
                frame,
                inner,
                &rendered,
                app.social.detail_scroll,
                &mut app.social.hitboxes,
                &app.thumb_cache,
                &app.image_picker,
                &mut app.inline_image_protocols,
                suppress_graphics,
            );
        }
    }

    // Bottom Comment Composer (Level 1 or Reply to Level 1/2)
    render_comment_composer(frame, composer_area, app);
}

fn social_comment_composer_height(app: &App, area_w: u16, total_h: u16) -> u16 {
    let focused = app.chat_focus == ChatFocus::Composer;
    let inner_w = area_w.saturating_sub(2).max(1) as usize;
    let placeholder = if app.social.replying_comment.is_some() {
        COMMENT_PLACEHOLDER_REPLY
    } else {
        COMMENT_PLACEHOLDER_ROOT
    };
    let placeholder_rows = if app.social.comment_input.is_empty() && !focused {
        wrap_text_lines(placeholder, inner_w).len() as u16
    } else {
        0
    };
    let reply_row: u16 = if app.social.replying_comment.is_some() {
        1
    } else {
        0
    };
    let text_lines = app.social.comment_input.line_count().clamp(1, 3) as u16;
    let input_rows = text_lines.max(placeholder_rows).max(1);
    let desired = 2 + reply_row + input_rows + 1;
    let max_h = total_h.saturating_sub(6).max(5);
    desired.min(max_h).max(4)
}

fn render_comment_composer(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let focused = app.chat_focus == ChatFocus::Composer;
    app.social.hitboxes.comment_composer_area = area;

    let title = match &app.social.replying_comment {
        Some(rt) => format!(
            " ↩ Trả lời @{} (Cấp {} → Cấp {}) ",
            rt.author_username,
            rt.depth,
            rt.depth + 1
        ),
        None => " 💬 Viết bình luận mới (Cấp 1) ".to_string(),
    };

    let block = Block::default()
        .title(Line::from(Span::styled(
            title,
            if focused { theme.accent } else { theme.title },
        )))
        .borders(Borders::ALL)
        .border_style(if focused {
            theme.border
        } else {
            theme.border_inactive
        });
    let inner = block.inner(area);
    frame.render_widget(block, area);

    if inner.height < 2 || inner.width < 12 {
        return;
    }

    let (reply_area_opt, input_area, bar_area) =
        if app.social.replying_comment.is_some() && inner.height >= 3 {
            let [rep, inp, bar] = Layout::vertical([
                Constraint::Length(1),
                Constraint::Min(1),
                Constraint::Length(1),
            ])
            .areas(inner);
            (Some(rep), inp, bar)
        } else {
            let [inp, bar] =
                Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(inner);
            (None, inp, bar)
        };

    if let (Some(rep_area), Some(rt)) = (reply_area_opt, &app.social.replying_comment) {
        let cancel_lbl = "[✕ Hủy]";
        let cancel_w = str_width(cancel_lbl) as u16;
        let info_budget = (rep_area.width as usize).saturating_sub(cancel_w as usize + 2);
        let info_txt = truncate_str(
            &format!("↩ @{}: \"{}\"", rt.author_username, rt.preview),
            info_budget,
        );
        let pad = (rep_area.width as usize)
            .saturating_sub(str_width(&info_txt) + cancel_w as usize);
        let cancel_rect = Rect::new(
            rep_area.x + rep_area.width.saturating_sub(cancel_w),
            rep_area.y,
            cancel_w,
            1,
        );
        app.social.hitboxes.btn_cancel_comment_reply = cancel_rect;
        frame.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(info_txt, theme.warning),
                Span::raw(" ".repeat(pad)),
                Span::styled(cancel_lbl, theme.error),
            ])),
            rep_area,
        );
    }

    let placeholder = if app.social.replying_comment.is_some() {
        COMMENT_PLACEHOLDER_REPLY
    } else {
        COMMENT_PLACEHOLDER_ROOT
    };
    let lines = render_multiline_input(
        &app.social.comment_input,
        input_area.width as usize,
        input_area.height as usize,
        focused && !app.social.sending_comment,
        placeholder,
        theme,
    );
    frame.render_widget(Paragraph::new(lines), input_area);

    let send_btn = if app.social.sending_comment {
        " [⏳ Đang gửi...] "
    } else {
        " [💬 Gửi bình luận] "
    };
    let send_w = str_width(send_btn) as u16;
    let hint_w = bar_area.width.saturating_sub(send_w + 1);
    if hint_w >= 14 {
        let hint = truncate_str(
            "Enter: Gửi • Ctrl+Enter: Xuống dòng • Esc: Hủy/Thoát",
            hint_w as usize,
        );
        frame.render_widget(
            Paragraph::new(Span::styled(hint, theme.muted)),
            Rect::new(bar_area.x, bar_area.y, hint_w, 1),
        );
    }
    if bar_area.width >= send_w {
        let r = Rect::new(
            bar_area.x + bar_area.width.saturating_sub(send_w),
            bar_area.y,
            send_w,
            1,
        );
        app.social.hitboxes.btn_send_comment = r;
        frame.render_widget(
            Paragraph::new(Span::styled(send_btn, theme.status_input)),
            r,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn push_post_card(
    out: &mut Vec<RenderedSocialLine>,
    post: &SocialPost,
    my_id: Option<Uuid>,
    is_selected: bool,
    pane_w: usize,
    font_size: (u16, u16),
    theme: &Theme,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    inline_thumb_lines: &mut HashMap<(Uuid, u16, u16), Vec<Line<'static>>>,
    show_comment_button: bool,
) {
    let border_style = if is_selected {
        theme.accent
    } else {
        theme.border_inactive
    };
    let rail = if is_selected { "┃ " } else { "│ " };
    let body_w = pane_w.saturating_sub(4).max(16);
    let is_owner = my_id == Some(post.author_id);

    // 1. Card top header line
    let time_str = format_short_time(post.created_at);
    let author_style = if is_owner {
        theme.self_sender
    } else {
        color_for_username(&post.author_username)
    };
    let mut header_spans = vec![
        Span::styled(if is_selected { "┏─ " } else { "╭─ " }, border_style),
        Span::styled(format!("@{}", post.author_username), author_style),
        Span::styled(format!(" · {time_str}  #{}", post.id), theme.muted),
    ];
    let mut header_col_hits = Vec::new();
    let used_hdr = 3
        + str_width(&format!("@{}", post.author_username))
        + str_width(&format!(" · {time_str}  #{}", post.id));

    if is_owner {
        let del_lbl = "[🗑 Xóa]";
        let del_w = str_width(del_lbl);
        if used_hdr + del_w + 2 <= pane_w {
            let gap = pane_w.saturating_sub(used_hdr + del_w + 1);
            header_spans.push(Span::raw(" ".repeat(gap)));
            let del_x = (used_hdr + gap) as u16;
            header_spans.push(Span::styled(del_lbl, theme.error));
            header_col_hits.push((del_x, del_w as u16, SocialRowHit::PostDelete(post.id)));
        }
    }
    out.push(RenderedSocialLine {
        line: Line::from(header_spans),
        card_post_id: Some(post.id),
        row_comment_id: None,
        col_hits: header_col_hits,
        graphic_anchors: Vec::new(),
    });

    // 2. Post text body (multi-paragraph word-wrapped)
    if !post.content.trim().is_empty() {
        for para in post.content.split('\n') {
            let trimmed_end = para.trim_end_matches('\r');
            if trimmed_end.is_empty() {
                out.push(RenderedSocialLine {
                    line: Line::from(Span::styled(rail, border_style)),
                    card_post_id: Some(post.id),
                    row_comment_id: None,
                    col_hits: Vec::new(),
                    graphic_anchors: Vec::new(),
                });
                continue;
            }
            for wrapped in wrap_text(trimmed_end, body_w) {
                out.push(RenderedSocialLine {
                    line: Line::from(vec![
                        Span::styled(rail, border_style),
                        Span::styled(wrapped, theme.text),
                    ]),
                    card_post_id: Some(post.id),
                    row_comment_id: None,
                    col_hits: Vec::new(),
                    graphic_anchors: Vec::new(),
                });
            }
        }
    }

    // 3. Inline image thumbnails (HD graphics or halfblocks, clickable to HD Image Viewer)
    let img_atts: Vec<&AttachmentMeta> = post.attachments.iter().filter(|a| a.is_image()).collect();
    if !img_atts.is_empty() {
        push_inline_images(
            out,
            post.id,
            &img_atts,
            body_w,
            rail,
            border_style,
            font_size,
            theme,
            thumb_cache,
            inline_thumb_lines,
        );
    }

    // 4. Reactions (UpVote / DownVote) + Comments Action Bar
    let up_lbl = format!(" ▲ UpVote {} ", post.upvotes);
    let down_lbl = format!(" ▼ DownVote {} ", post.downvotes);
    let score_lbl = if post.score >= 0 {
        format!(" Điểm: +{} ", post.score)
    } else {
        format!(" Điểm: {} ", post.score)
    };
    let cmt_lbl = format!(" 💬 Bình luận ({}) ", post.comment_count);

    let up_style = if post.my_vote == 1 {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Green)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::Green)
            .bg(Color::Rgb(24, 38, 30))
    };
    let down_style = if post.my_vote == -1 {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Red)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default()
            .fg(Color::LightRed)
            .bg(Color::Rgb(44, 24, 28))
    };
    let cmt_style = Style::default()
        .fg(Color::LightBlue)
        .bg(Color::Rgb(24, 34, 48))
        .add_modifier(Modifier::BOLD);

    let mut act_spans = vec![Span::styled(rail, border_style)];
    let mut act_hits = Vec::new();
    let mut cur_col = str_width(rail) as u16;

    let up_w = str_width(&up_lbl) as u16;
    act_spans.push(Span::styled(up_lbl, up_style));
    act_hits.push((cur_col, up_w, SocialRowHit::PostUpvote(post.id)));
    cur_col += up_w;

    act_spans.push(Span::raw(" "));
    cur_col += 1;

    let down_w = str_width(&down_lbl) as u16;
    act_spans.push(Span::styled(down_lbl, down_style));
    act_hits.push((cur_col, down_w, SocialRowHit::PostDownvote(post.id)));
    cur_col += down_w;

    act_spans.push(Span::raw(" "));
    cur_col += 1;

    let score_w = str_width(&score_lbl) as u16;
    act_spans.push(Span::styled(
        score_lbl,
        if post.score > 0 {
            theme.success
        } else if post.score < 0 {
            theme.error
        } else {
            theme.muted
        },
    ));
    cur_col += score_w;

    if show_comment_button {
        act_spans.push(Span::raw(" "));
        cur_col += 1;
        let cmt_w = str_width(&cmt_lbl) as u16;
        act_spans.push(Span::styled(cmt_lbl, cmt_style));
        act_hits.push((cur_col, cmt_w, SocialRowHit::PostComment(post.id)));
    }

    out.push(RenderedSocialLine {
        line: Line::from(act_spans),
        card_post_id: Some(post.id),
        row_comment_id: None,
        col_hits: act_hits,
        graphic_anchors: Vec::new(),
    });

    // 5. Card bottom border
    let rule_w = pane_w.saturating_sub(3).min(72);
    out.push(RenderedSocialLine {
        line: Line::from(Span::styled(
            format!(
                "{}{}",
                if is_selected { "┗" } else { "╰" },
                "─".repeat(rule_w)
            ),
            border_style,
        )),
        card_post_id: Some(post.id),
        row_comment_id: None,
        col_hits: Vec::new(),
        graphic_anchors: Vec::new(),
    });
}

#[allow(clippy::too_many_arguments)]
fn push_inline_images(
    out: &mut Vec<RenderedSocialLine>,
    post_id: i64,
    images: &[&AttachmentMeta],
    max_cols: usize,
    rail: &'static str,
    border_style: Style,
    font_size: (u16, u16),
    theme: &Theme,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    inline_cache: &mut HashMap<(Uuid, u16, u16), Vec<Line<'static>>>,
) {
    if images.is_empty() || max_cols < 8 {
        return;
    }

    let (tile_cols, tile_rows, per_row) = if images.len() == 1 {
        let (c, r) = square_cell_size(font_size, 10, max_cols.min(24));
        (c, r, 1usize)
    } else {
        let (c2, r2) = square_cell_size(font_size, 7, max_cols);
        if c2 * 3 + 2 <= max_cols && images.len() >= 3 {
            (c2, r2, 3usize)
        } else if c2 * 2 + 1 <= max_cols {
            (c2, r2, 2usize)
        } else {
            let (c1, r1) = square_cell_size(font_size, 8, max_cols.min(20));
            (c1, r1, 1usize)
        }
    };

    let rail_w = str_width(rail) as u16;
    for (chunk_idx, chunk) in images.chunks(per_row).enumerate() {
        if chunk_idx > 0 {
            out.push(RenderedSocialLine {
                line: Line::from(Span::styled(rail, border_style)),
                card_post_id: Some(post_id),
                row_comment_id: None,
                col_hits: Vec::new(),
                graphic_anchors: Vec::new(),
            });
        }

        let tiles: Vec<(Uuid, bool, Vec<Vec<Span<'static>>>)> = chunk
            .iter()
            .map(|att| {
                let key = (att.id, tile_cols as u16, tile_rows as u16);
                let cached = if let Some(lines) = inline_cache.get(&key) {
                    Some(lines.clone())
                } else if let Some(raw) = thumb_cache.get(&att.id) {
                    if let Ok(lines) =
                        render_square_thumb_lines(raw, tile_cols as u16, tile_rows as u16)
                    {
                        if !lines.is_empty() {
                            if inline_cache.len() >= 128 {
                                inline_cache.clear();
                            }
                            inline_cache.insert(key, lines.clone());
                            Some(lines)
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                } else {
                    None
                };

                if let Some(lines) = cached {
                    let spans = lines.into_iter().map(|l| l.spans).collect();
                    (att.id, true, spans)
                } else {
                    (att.id, false, build_placeholder_square(tile_cols, tile_rows))
                }
            })
            .collect();

        for r in 0..tile_rows {
            let mut spans = vec![Span::styled(rail, border_style)];
            let mut col_hits = Vec::new();
            let mut anchors = Vec::new();
            let mut cur_col = rail_w;

            for (t_idx, (att_id, has_thumb, tile_lines)) in tiles.iter().enumerate() {
                if t_idx > 0 {
                    spans.push(Span::raw(" "));
                    cur_col += 1;
                }
                if let Some(row_spans) = tile_lines.get(r) {
                    spans.extend(row_spans.iter().cloned());
                } else {
                    spans.push(Span::raw(" ".repeat(tile_cols)));
                }
                col_hits.push((cur_col, tile_cols as u16, SocialRowHit::PostImage(*att_id)));
                if r == 0 && *has_thumb {
                    anchors.push((cur_col, tile_cols as u16, tile_rows as u16, *att_id));
                }
                cur_col += tile_cols as u16;
            }

            out.push(RenderedSocialLine {
                line: Line::from(spans),
                card_post_id: Some(post_id),
                row_comment_id: None,
                col_hits,
                graphic_anchors: anchors,
            });
        }
    }

    let hint = format!(
        "📷 {} ảnh • Click ảnh (hoặc nhấn v) để xem HD & tải gốc",
        images.len()
    );
    out.push(RenderedSocialLine {
        line: Line::from(vec![
            Span::styled(rail, border_style),
            Span::styled(hint, theme.muted),
        ]),
        card_post_id: Some(post_id),
        row_comment_id: None,
        col_hits: Vec::new(),
        graphic_anchors: Vec::new(),
    });
}

fn push_comment_node(
    out: &mut Vec<RenderedSocialLine>,
    item: &crate::social::FlattenedComment,
    is_selected: bool,
    can_delete: bool,
    pane_w: usize,
    theme: &Theme,
) {
    let c = &item.comment;
    let depth = c.depth.clamp(1, MAX_COMMENT_DEPTH);

    // Build crisp 3-level tree prefixes
    let (head_prefix, body_prefix) = match depth {
        1 => {
            let bar = if is_selected { "▌ " } else { "▎ " };
            (bar.to_string(), bar.to_string())
        }
        2 => {
            let branch = if item.is_last_sibling {
                "  └─ "
            } else {
                "  ├─ "
            };
            let cont = if item.is_last_sibling {
                "     "
            } else {
                "  │  "
            };
            (branch.to_string(), cont.to_string())
        }
        _ => {
            let lv2_cont = if item.ancestor_has_next.get(1).copied().unwrap_or(false) {
                "  │  "
            } else {
                "     "
            };
            let branch = if item.is_last_sibling {
                "└─ "
            } else {
                "├─ "
            };
            let cont = if item.is_last_sibling {
                "   "
            } else {
                "│  "
            };
            (
                format!("{lv2_cont}{branch}"),
                format!("{lv2_cont}{cont}"),
            )
        }
    };

    let tree_style = if is_selected {
        theme.accent
    } else {
        theme.border_inactive
    };
    let level_style = match depth {
        1 => Style::default().fg(Color::LightBlue),
        2 => Style::default().fg(Color::Yellow),
        _ => Style::default().fg(Color::Magenta),
    };
    let text_style = if is_selected {
        theme.selected_row
    } else {
        theme.text
    };

    let time_str = format_short_time(c.created_at);
    let level_tag = format!(" [Cấp {depth}]");
    let author_style = color_for_username(&c.author_username);

    // Header row
    out.push(RenderedSocialLine {
        line: Line::from(vec![
            Span::styled(head_prefix.clone(), tree_style),
            Span::styled(format!("@{}", c.author_username), author_style),
            Span::styled(format!(" · {time_str}"), theme.muted),
            Span::styled(level_tag, level_style),
        ]),
        card_post_id: None,
        row_comment_id: Some(c.id),
        col_hits: Vec::new(),
        graphic_anchors: Vec::new(),
    });

    // Wrapped comment text
    let body_w = pane_w.saturating_sub(str_width(&body_prefix) + 2).max(12);
    for para in c.content.split('\n') {
        let trimmed = para.trim_end_matches('\r');
        if trimmed.is_empty() {
            continue;
        }
        for wrapped in wrap_text(trimmed, body_w) {
            out.push(RenderedSocialLine {
                line: Line::from(vec![
                    Span::styled(body_prefix.clone(), tree_style),
                    Span::styled(wrapped, text_style),
                ]),
                card_post_id: None,
                row_comment_id: Some(c.id),
                col_hits: Vec::new(),
                graphic_anchors: Vec::new(),
            });
        }
    }

    // Comment actions: [▲ up] [▼ down] [↩ Trả lời] [🗑 Xóa]
    let up_lbl = format!("[▲ {}]", c.upvotes);
    let down_lbl = format!("[▼ {}]", c.downvotes);
    let up_style = if c.my_vote == 1 {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Green)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::Green)
    };
    let down_style = if c.my_vote == -1 {
        Style::default()
            .fg(Color::Black)
            .bg(Color::Red)
            .add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(Color::LightRed)
    };

    let mut act_spans = vec![Span::styled(body_prefix.clone(), tree_style)];
    let mut col_hits = Vec::new();
    let mut cur_col = str_width(&body_prefix) as u16;

    let up_w = str_width(&up_lbl) as u16;
    act_spans.push(Span::styled(up_lbl, up_style));
    col_hits.push((cur_col, up_w, SocialRowHit::CommentUpvote(c.id)));
    cur_col += up_w;

    act_spans.push(Span::raw(" "));
    cur_col += 1;

    let down_w = str_width(&down_lbl) as u16;
    act_spans.push(Span::styled(down_lbl, down_style));
    col_hits.push((cur_col, down_w, SocialRowHit::CommentDownvote(c.id)));
    cur_col += down_w;

    act_spans.push(Span::raw("  "));
    cur_col += 2;

    if depth < MAX_COMMENT_DEPTH {
        let rep_lbl = "[↩ Trả lời]";
        let rep_w = str_width(rep_lbl) as u16;
        let single_line = c.content.replace("\r\n", " ").replace(['\n', '\r'], " ");
        let mut preview: String = single_line.chars().take(60).collect();
        if single_line.chars().count() > 60 {
            preview.push('…');
        }
        act_spans.push(Span::styled(rep_lbl, theme.accent));
        col_hits.push((
            cur_col,
            rep_w,
            SocialRowHit::CommentReply(SocialReplyTarget {
                comment_id: c.id,
                author_username: c.author_username.clone(),
                depth,
                preview,
            }),
        ));
        cur_col += rep_w;
    } else {
        let max_lbl = "(Cấp tối đa 3/3)";
        act_spans.push(Span::styled(max_lbl, theme.muted));
        cur_col += str_width(max_lbl) as u16;
    }

    if can_delete {
        act_spans.push(Span::raw("  "));
        cur_col += 2;
        let del_lbl = "[🗑 Xóa]";
        let del_w = str_width(del_lbl) as u16;
        act_spans.push(Span::styled(del_lbl, theme.error));
        col_hits.push((cur_col, del_w, SocialRowHit::CommentDelete(c.id)));
    }

    out.push(RenderedSocialLine {
        line: Line::from(act_spans),
        card_post_id: None,
        row_comment_id: Some(c.id),
        col_hits,
        graphic_anchors: Vec::new(),
    });
}

#[allow(clippy::too_many_arguments)]
fn render_social_viewport(
    frame: &mut Frame,
    area: Rect,
    rendered_lines: &[RenderedSocialLine],
    scroll_top: usize,
    hitboxes: &mut crate::social::SocialHitboxes,
    thumb_cache: &HashMap<Uuid, Vec<u8>>,
    image_picker: &ratatui_image::picker::Picker,
    inline_image_protocols: &mut HashMap<(Uuid, u16, u16), ratatui_image::protocol::Protocol>,
    suppress_graphics: bool,
) {
    let viewport_h = area.height as usize;
    let end_idx = (scroll_top + viewport_h).min(rendered_lines.len());
    let visible = &rendered_lines[scroll_top..end_idx];

    let mut visible_lines: Vec<Line<'static>> = Vec::with_capacity(visible.len());
    let mut visible_tiles: Vec<(Rect, Uuid)> = Vec::new();

    for (row_offset, item) in visible.iter().enumerate() {
        let row_y = area.y + row_offset as u16;
        let row_rect = Rect::new(area.x, row_y, area.width, 1);

        if let Some(pid) = item.card_post_id {
            hitboxes.post_card_hitboxes.push((row_rect, pid));
        }
        if let Some(cid) = item.row_comment_id {
            hitboxes.comment_row_hitboxes.push((row_rect, cid));
        }

        for (col_off, w, hit_kind) in &item.col_hits {
            if *col_off < area.width {
                let r = Rect::new(
                    area.x + *col_off,
                    row_y,
                    (*w).min(area.width.saturating_sub(*col_off)),
                    1,
                );
                match hit_kind {
                    SocialRowHit::PostUpvote(id) => hitboxes.post_upvote_hitboxes.push((r, *id)),
                    SocialRowHit::PostDownvote(id) => hitboxes.post_downvote_hitboxes.push((r, *id)),
                    SocialRowHit::PostComment(id) => hitboxes.post_comment_hitboxes.push((r, *id)),
                    SocialRowHit::PostDelete(id) => hitboxes.post_delete_hitboxes.push((r, *id)),
                    SocialRowHit::PostImage(id) => hitboxes.post_image_hitboxes.push((r, *id)),
                    SocialRowHit::CommentUpvote(id) => {
                        hitboxes.comment_upvote_hitboxes.push((r, *id))
                    }
                    SocialRowHit::CommentDownvote(id) => {
                        hitboxes.comment_downvote_hitboxes.push((r, *id))
                    }
                    SocialRowHit::CommentReply(rt) => {
                        hitboxes.comment_reply_hitboxes.push((r, rt.clone()))
                    }
                    SocialRowHit::CommentDelete(id) => {
                        hitboxes.comment_delete_hitboxes.push((r, *id))
                    }
                }
            }
        }

        if !suppress_graphics {
            for &(col_off, cols, rows, att_id) in &item.graphic_anchors {
                if row_offset + (rows as usize) <= viewport_h
                    && col_off + cols <= area.width
                    && thumb_cache.contains_key(&att_id)
                {
                    visible_tiles.push((Rect::new(area.x + col_off, row_y, cols, rows), att_id));
                }
            }
        }

        visible_lines.push(item.line.clone());
    }

    frame.render_widget(Paragraph::new(visible_lines), area);

    // Render crisp HD inline image protocols over placeholders
    if !visible_tiles.is_empty() && !suppress_graphics {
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
        local.format("%d/%m %H:%M").to_string()
    }
}

fn str_width(s: &str) -> usize {
    UnicodeWidthStr::width(s)
}

fn truncate_str(s: &str, max_cols: usize) -> String {
    if str_width(s) <= max_cols {
        return s.to_string();
    }
    if max_cols <= 1 {
        return "…".to_string();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for ch in s.chars() {
        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + cw + 1 > max_cols {
            break;
        }
        out.push(ch);
        used += cw;
    }
    out.push('…');
    out
}

fn wrap_text(text: &str, max_cols: usize) -> Vec<String> {
    if max_cols == 0 {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut current_w = 0usize;

    for word in text.split_whitespace() {
        let ww = str_width(word);
        if current_w == 0 {
            if ww <= max_cols {
                current.push_str(word);
                current_w = ww;
            } else {
                // Hard-break long unbroken token
                for ch in word.chars() {
                    let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                    if current_w + cw > max_cols && current_w > 0 {
                        lines.push(std::mem::take(&mut current));
                        current_w = 0;
                    }
                    current.push(ch);
                    current_w += cw;
                }
            }
        } else if current_w + 1 + ww <= max_cols {
            current.push(' ');
            current.push_str(word);
            current_w += 1 + ww;
        } else {
            lines.push(std::mem::take(&mut current));
            current_w = 0;
            if ww <= max_cols {
                current.push_str(word);
                current_w = ww;
            } else {
                for ch in word.chars() {
                    let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                    if current_w + cw > max_cols && current_w > 0 {
                        lines.push(std::mem::take(&mut current));
                        current_w = 0;
                    }
                    current.push(ch);
                    current_w += cw;
                }
            }
        }
    }
    if !current.is_empty() || lines.is_empty() {
        lines.push(current);
    }
    lines
}
