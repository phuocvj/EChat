use ratatui::{
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use crate::app::{App, CreateRoomField};
use crate::ui::exabind::{self, palette};
use crate::ui::{centered_rect, render_input_line};

pub fn render_create_private_room(frame: &mut Frame, area: Rect, app: &App) {
    let theme = &app.theme;
    let popup = centered_rect(60, 14, area);
    let inner = exabind::render_panel(
        frame,
        popup,
        "Tạo Phòng Private Mới",
        palette::LAVENDER,
        true,
        true,
        0.1,
    );

    let x = inner.x + 2;
    let w = inner.width.saturating_sub(4);

    frame.render_widget(
        Paragraph::new("Hệ thống sẽ tự tạo mã phòng 6 ký tự duy nhất (chữ & số) để chia sẻ.")
            .style(theme.muted)
            .alignment(Alignment::Center),
        Rect {
            x,
            y: inner.y + 1,
            width: w,
            height: 1,
        },
    );

    // Room name field
    let name_rect = Rect {
        x,
        y: inner.y + 3,
        width: w,
        height: 3,
    };
    let name_focused = app.create_room_field == CreateRoomField::Name;
    let name_inner = exabind::render_sub_box(
        frame,
        name_rect,
        "Tên phòng (2-40 ký tự)",
        palette::SKY,
        name_focused,
        0.3,
    );
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.create_room_name,
            name_inner.width as usize,
            name_focused,
            false,
            "Ví dụ: Team Dev, Nhóm bạn thân...",
            theme,
        )),
        name_inner,
    );

    // Optional description field
    let desc_rect = Rect {
        x,
        y: inner.y + 7,
        width: w,
        height: 3,
    };
    let desc_focused = app.create_room_field == CreateRoomField::Description;
    let desc_inner = exabind::render_sub_box(
        frame,
        desc_rect,
        "Mô tả (tuỳ chọn)",
        palette::MINT,
        desc_focused,
        0.6,
    );
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.create_room_desc,
            desc_inner.width as usize,
            desc_focused,
            false,
            "Chủ đề phòng chat...",
            theme,
        )),
        desc_inner,
    );

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Tab", theme.key),
            Span::styled(": chuyển ô   ", theme.muted),
            Span::styled("Enter", theme.key),
            Span::styled(": tạo phòng   ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": huỷ", theme.muted),
        ]))
        .alignment(Alignment::Center),
        Rect {
            x,
            y: inner.y + 11,
            width: w,
            height: 1,
        },
    );
}

pub fn render_join_private_room(frame: &mut Frame, area: Rect, app: &App) {
    let theme = &app.theme;
    let popup = centered_rect(54, 10, area);
    let inner = exabind::render_panel(
        frame,
        popup,
        "Tham Gia Phòng Private Bằng Mã",
        palette::LAVENDER,
        true,
        true,
        0.2,
    );

    let x = inner.x + 2;
    let w = inner.width.saturating_sub(4);

    frame.render_widget(
        Paragraph::new("Nhập mã phòng 6 ký tự (chữ & số) do chủ phòng chia sẻ:")
            .style(theme.muted)
            .alignment(Alignment::Center),
        Rect {
            x,
            y: inner.y + 1,
            width: w,
            height: 1,
        },
    );

    let code_rect = Rect {
        x: x + w.saturating_sub(26) / 2,
        y: inner.y + 3,
        width: 26.min(w),
        height: 3,
    };
    let len = app.join_code_input.as_str().len();
    let code_inner = exabind::render_sub_box(
        frame,
        code_rect,
        &format!("Mã phòng ({len}/6)"),
        palette::MINT,
        true,
        0.5,
    );
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.join_code_input,
            code_inner.width as usize,
            true,
            false,
            "VD: K7M9P2",
            theme,
        ))
        .alignment(Alignment::Center),
        code_inner,
    );

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Enter", theme.key),
            Span::styled(": tham gia   ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": huỷ", theme.muted),
        ]))
        .alignment(Alignment::Center),
        Rect {
            x,
            y: inner.y + 7,
            width: w,
            height: 1,
        },
    );
}

pub fn render_set_announcement(frame: &mut Frame, area: Rect, app: &App) {
    let theme = &app.theme;
    let popup = centered_rect(66, 11, area);

    let room_name = app
        .active_room()
        .map(|r| r.name.as_str())
        .unwrap_or("Phòng");

    let inner = exabind::render_panel(
        frame,
        popup,
        &format!("Ghim Thông Báo • {room_name}"),
        palette::PEACH,
        true,
        true,
        0.2,
    );

    let x = inner.x + 2;
    let w = inner.width.saturating_sub(4);

    frame.render_widget(
        Paragraph::new("Thông báo sẽ được ghim cố định ở đầu phòng (để trống rồi Enter để gỡ ghim):")
            .style(theme.muted)
            .alignment(Alignment::Center),
        Rect {
            x,
            y: inner.y + 1,
            width: w,
            height: 1,
        },
    );

    let input_rect = Rect {
        x,
        y: inner.y + 3,
        width: w,
        height: 3,
    };
    let count = app.announcement_input.as_str().chars().count();
    let input_inner = exabind::render_sub_box(
        frame,
        input_rect,
        &format!("Nội dung thông báo ({count}/300)"),
        palette::SKY,
        true,
        0.5,
    );
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.announcement_input,
            input_inner.width as usize,
            true,
            false,
            "Nhập thông báo quan trọng cho thành viên...",
            theme,
        )),
        input_inner,
    );

    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("Enter", theme.key),
            Span::styled(": lưu & ghim trên top   ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": huỷ", theme.muted),
        ]))
        .alignment(Alignment::Center),
        Rect {
            x,
            y: inner.y + 7,
            width: w,
            height: 1,
        },
    );
}
