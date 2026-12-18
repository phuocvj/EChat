pub mod auth;
pub mod chat;
pub mod confirm;
pub mod delete_modal;
pub mod exabind;
pub mod file_modals;
pub mod help;
pub mod media_modals;
pub mod private_modals;
pub mod requests;
pub mod room_members;
pub mod search;
pub mod settings;
pub mod setup;
pub mod status_bar;
pub mod update;

use ratatui::{
    layout::{Constraint, Flex, Layout, Rect},
    style::{Color, Style},
    text::{Line, Span},
    Frame,
};

use crate::app::{App, Overlay, Screen};
use crate::input::TextInput;
use crate::theme::Theme;

pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    exabind::paint_canvas(frame, area);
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

pub fn render_multiline_input(
    input: &TextInput,
    max_width: usize,
    max_lines: usize,
    focused: bool,
    placeholder: &str,
    theme: &Theme,
) -> Vec<Line<'static>> {
    if input.is_empty() && !focused {
        return vec![Line::from(Span::styled(placeholder.to_string(), theme.muted))];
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
