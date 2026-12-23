pub mod auth;
pub mod chat;
pub mod confirm;
pub mod delete_modal;
pub mod file_modals;
pub mod help;
pub mod media_modals;
pub mod private_modals;
pub mod requests;
pub mod room_members;
pub mod search;
pub mod settings;
pub mod setup;
pub mod social;
pub mod status_bar;
pub mod update;

use ratatui::{
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::{App, Overlay, Screen};
use crate::input::TextInput;
use crate::theme::Theme;

pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let [main_area, status_area] =
        Layout::vertical([Constraint::Min(1), Constraint::Length(1)]).areas(area);

    match app.screen {
        Screen::Setup => setup::render(frame, main_area, app),
        Screen::Auth => auth::render(frame, main_area, app),
        Screen::Chat => {
            chat::render(frame, main_area, app);
            match &app.overlay {
                Overlay::None => {}
                Overlay::Search => search::render(frame, main_area, app),
                Overlay::Requests => requests::render(frame, main_area, app),
                Overlay::RoomMembers => room_members::render(frame, main_area, app),
                Overlay::CreatePrivateRoom => {
                    private_modals::render_create_private_room(frame, main_area, app)
                }
                Overlay::JoinPrivateRoom => {
                    private_modals::render_join_private_room(frame, main_area, app)
                }
                Overlay::SetAnnouncement => {
                    private_modals::render_set_announcement(frame, main_area, app)
                }
                Overlay::SendImages => media_modals::render_send_images(frame, main_area, app),
                Overlay::ImageViewer => media_modals::render_image_viewer(frame, main_area, app),
                Overlay::SendFiles => file_modals::render_send_files(frame, main_area, app),
                Overlay::MyFiles => file_modals::render_my_files(frame, main_area, app),
                Overlay::Settings => settings::render(frame, main_area, app),
                Overlay::Confirm(action) => confirm::render(frame, main_area, action, &app.theme),
                Overlay::DeleteMessage => delete_modal::render(frame, main_area, app),
                Overlay::Effects(index) => chat::render_effects(frame, main_area, app, *index),
                Overlay::SocialMenu(index) => social::render_social_menu(frame, main_area, app, *index),
                Overlay::Help => help::render(frame, main_area, &app.theme),
            }
        }
    }

    if app.show_update_modal {
        update::render(frame, main_area, app);
    }

    status_bar::render(frame, status_area, app);
}

pub fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let w = width.min(area.width);
    let h = height.min(area.height);
    let [v] = Layout::vertical([Constraint::Length(h)])
        .flex(Flex::Center)
        .areas(area);
    let [h_rect] = Layout::horizontal([Constraint::Length(w)])
        .flex(Flex::Center)
        .areas(v);
    h_rect
}

pub fn render_input_line(
    input: &TextInput,
    max_width: usize,
    focused: bool,
    masked: bool,
    placeholder: &str,
    theme: &Theme,
) -> Line<'static> {
    if input.is_empty() && !focused {
        return Line::from(Span::styled(placeholder.to_string(), theme.muted));
    }

    let seg = input.visible_segments(max_width, masked);
    if focused {
        let mut spans = Vec::new();
        if seg.has_selection {
            let sel_style = Style::default()
                .bg(Color::Rgb(38, 117, 198))
                .fg(Color::White);
            if !seg.before_sel.is_empty() {
                spans.push(Span::styled(seg.before_sel, theme.text));
            }
            if !seg.selected.is_empty() {
                spans.push(Span::styled(seg.selected, sel_style));
            }
            if !seg.after_sel.is_empty() {
                spans.push(Span::styled(seg.after_sel, theme.text));
            }
        } else {
            if !seg.before_cursor.is_empty() {
                spans.push(Span::styled(seg.before_cursor, theme.text));
            }
            spans.push(Span::styled("█", theme.accent));
            if !seg.after_cursor.is_empty() {
                spans.push(Span::styled(seg.after_cursor, theme.text));
            }
        }
        Line::from(spans)
    } else {
        Line::from(Span::styled(
            format!("{}{}", seg.before_cursor, seg.after_cursor),
            theme.text,
        ))
    }
}

pub fn wrap_text_lines(text: &str, max_width: usize) -> Vec<String> {
    if max_width == 0 {
        return vec![text.to_string()];
    }
    let mut lines = Vec::new();
    for para in text.split('\n') {
        let trimmed = para.trim_end_matches('\r');
        if trimmed.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_w = 0usize;

        for word in trimmed.split_whitespace() {
            let ww = UnicodeWidthStr::width(word);
            if current_w == 0 {
                if ww <= max_width {
                    current.push_str(word);
                    current_w = ww;
                } else {
                    for ch in word.chars() {
                        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                        if current_w + cw > max_width && current_w > 0 {
                            lines.push(std::mem::take(&mut current));
                            current_w = 0;
                        }
                        current.push(ch);
                        current_w += cw;
                    }
                }
            } else if current_w + 1 + ww <= max_width {
                current.push(' ');
                current.push_str(word);
                current_w += 1 + ww;
            } else {
                lines.push(std::mem::take(&mut current));
                current_w = 0;
                if ww <= max_width {
                    current.push_str(word);
                    current_w = ww;
                } else {
                    for ch in word.chars() {
                        let cw = UnicodeWidthChar::width(ch).unwrap_or(0);
                        if current_w + cw > max_width && current_w > 0 {
                            lines.push(std::mem::take(&mut current));
                            current_w = 0;
                        }
                        current.push(ch);
                        current_w += cw;
                    }
                }
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

pub fn render_multiline_input(
    input: &TextInput,
    max_width: usize,
    max_lines: usize,
    focused: bool,
    placeholder: &str,
    theme: &Theme,
) -> Vec<Line<'static>> {
    if input.is_empty() && !focused {
        return wrap_text_lines(placeholder, max_width)
            .into_iter()
            .take(max_lines.max(1))
            .map(|l| Line::from(Span::styled(l, theme.muted)))
            .collect();
    }

    let sel_style = Style::default()
        .bg(Color::Rgb(38, 117, 198))
        .fg(Color::White);
    let any_selection = input.has_selection();

    input
        .visible_multiline_segments(max_width, max_lines)
        .into_iter()
        .map(|seg| {
            if focused {
                let mut spans = Vec::new();
                if seg.has_selection {
                    if seg.empty_line_selected {
                        spans.push(Span::styled(" ", sel_style));
                    } else {
                        if !seg.before_sel.is_empty() {
                            spans.push(Span::styled(seg.before_sel, theme.text));
                        }
                        if !seg.selected.is_empty() {
                            spans.push(Span::styled(seg.selected, sel_style));
                        }
                        if !seg.after_sel.is_empty() {
                            spans.push(Span::styled(seg.after_sel, theme.text));
                        }
                    }
                } else if seg.is_cursor_line && !any_selection {
                    if !seg.before_cursor.is_empty() {
                        spans.push(Span::styled(seg.before_cursor, theme.text));
                    }
                    spans.push(Span::styled("█", theme.accent));
                    if !seg.after_cursor.is_empty() {
                        spans.push(Span::styled(seg.after_cursor, theme.text));
                    }
                } else {
                    spans.push(Span::styled(
                        format!("{}{}", seg.before_cursor, seg.after_cursor),
                        theme.text,
                    ));
                }
                Line::from(spans)
            } else {
                Line::from(Span::styled(
                    format!("{}{}", seg.before_cursor, seg.after_cursor),
                    theme.text,
                ))
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_text_lines_preserves_full_vietnamese_placeholder_at_any_width() {
        let placeholder = "Bạn đang nghĩ gì? Click vào đây hoặc nhấn i để viết bài (Ctrl+Enter xuống dòng, Ctrl+P/Ctrl+V đính kèm ảnh)...";
        for width in [24usize, 40, 68, 120] {
            let wrapped = wrap_text_lines(placeholder, width);
            assert!(!wrapped.is_empty());
            for line in &wrapped {
                assert!(
                    UnicodeWidthStr::width(line.as_str()) <= width,
                    "line {line:?} exceeded width {width}"
                );
            }
            assert_eq!(wrapped.join(" "), placeholder);
        }
    }
}
