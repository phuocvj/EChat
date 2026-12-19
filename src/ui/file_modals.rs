use chrono::Local;
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::App;
use crate::media::{file_type_badge, format_bytes, MAX_FILES_PER_SEND};
use crate::ui::{centered_rect, render_input_line};

pub fn render_send_files(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup = centered_rect(76.min(area.width.saturating_sub(2).max(52)), 23, area);

    app.hitboxes.btn_pick_files = Rect::default();

    let count = app.pending_files.len();
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(
            Line::from(Span::styled(
                format!(" Gửi File Tài Liệu ({count}/{MAX_FILES_PER_SEND}) • Word, Excel, PPT, PDF, ZIP... "),
                theme.title,
            ))
            .centered(),
        )
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [top_bar, quota_bar_area, list_area, caption_area, progress_area, footer_area] =
        Layout::vertical([
            Constraint::Length(1),
            Constraint::Length(1),
            Constraint::Min(5),
            Constraint::Length(3),
            Constraint::Length(1),
            Constraint::Length(1),
        ])
        .areas(inner);

    let queued_bytes: usize = app.pending_files.iter().map(|f| f.size_bytes).sum();

    let btn_w = 29u16.min(top_bar.width);
    let pick_rect = Rect {
        x: top_bar.x + 1,
        y: top_bar.y,
        width: btn_w,
        height: 1,
    };
    app.hitboxes.btn_pick_files = pick_rect;

    frame.render_widget(
        Paragraph::new(Span::styled(
            " [ Ctrl+O / Click: Chọn file ] ",
            theme.status_input,
        )),
        pick_rect,
    );

    let summary_rect = Rect {
        x: top_bar.x + btn_w + 2,
        y: top_bar.y,
        width: top_bar.width.saturating_sub(btn_w + 3),
        height: 1,
    };
    let summary = if count > 0 {
        format!("Tổng dung lượng gửi: {}", format_bytes(queued_bytes))
    } else if cfg!(target_os = "macos") {
        "Hoặc dán (Ctrl+V / ⌘V) đường dẫn file từ Finder".to_string()
    } else {
        "Hoặc dán (Ctrl+V) đường dẫn file từ Explorer".to_string()
    };
    frame.render_widget(
        Paragraph::new(summary)
            .style(theme.muted)
            .alignment(Alignment::Right),
        summary_rect,
    );

    // Live user 100 MB storage quota indicator
    let quota = app.my_files.quota_bytes.max(1) as usize;
    let used = app.my_files.used_bytes.max(0) as usize;
    let projected = used.saturating_add(queued_bytes);
    let remaining = quota.saturating_sub(used);
    let quota_style = if projected > quota {
        theme.error
    } else if projected * 100 / quota >= 85 {
        theme.warning
    } else {
        theme.success
    };
    let quota_text = if projected > quota {
        format!(
            " ⚠ Vượt giới hạn bộ nhớ! Đã dùng {} / {} (còn trống {}, cần {}) • Nhấn M để dọn file cũ",
            format_bytes(used),
            format_bytes(quota),
            format_bytes(remaining),
            format_bytes(queued_bytes)
        )
    } else {
        format!(
            " Bộ nhớ cá nhân: đã dùng {} / {} • Còn trống: {} (tối đa 50 MB/file)",
            format_bytes(used),
            format_bytes(quota),
            format_bytes(remaining)
        )
    };
    frame.render_widget(
        Paragraph::new(Span::styled(quota_text, quota_style)),
        quota_bar_area,
    );

    // Queued files list (up to 5)
    let list_block = Block::default()
        .title(Span::styled(" Danh sách file chờ gửi ", theme.muted))
        .borders(Borders::ALL)
        .border_style(theme.border_inactive);
    let list_inner = list_block.inner(list_area);
    frame.render_widget(list_block, list_area);

    if app.pending_files.is_empty() {
        let empty = vec![
            Line::default(),
            Line::from(Span::styled(
                "Chưa chọn file tài liệu nào (tối đa 5 file / lần gửi)",
                theme.muted,
            )),
            Line::from(vec![
                Span::styled("Hỗ trợ: ", theme.muted),
                Span::styled("Word (.doc/.docx), Excel (.xls/.xlsx/.csv), PPT (.ppt/.pptx), PDF, ZIP, TXT...", theme.accent),
            ]),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("Ctrl+O", theme.key),
                Span::styled(" (hoặc click nút xanh phía trên) để chọn file từ máy tính.", theme.muted),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(empty).alignment(Alignment::Center),
            list_inner,
        );
    } else {
        let w = list_inner.width as usize;
        let mut lines = Vec::new();
        for (idx, f) in app.pending_files.iter().enumerate() {
            let selected = idx == app.pending_file_selected;
            let row_style = if selected {
                theme.selected_row
            } else {
                theme.text
            };
            let badge = file_type_badge(&f.filename, "file");
            let right = format_bytes(f.size_bytes);
            let left_prefix = format!(" {}. {badge} ", idx + 1);
            let name_budget = w.saturating_sub(1 + str_width(&left_prefix) + right.len() + 2);
            let name = truncate_str(&f.filename, name_budget);
            let pad = w.saturating_sub(
                1 + str_width(&left_prefix) + str_width(&name) + right.len() + 1,
            );

            lines.push(Line::from(vec![
                Span::styled(if selected { "▌" } else { " " }, theme.accent),
                Span::styled(left_prefix, theme.key),
                Span::styled(name, row_style),
                Span::styled(" ".repeat(pad), row_style),
                Span::styled(right, theme.muted),
                Span::styled(" ", row_style),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), list_inner);
    }

    // Optional caption box
    let cap_block = Block::default()
        .title(Span::styled(" Lời nhắn kèm file (tuỳ chọn) ", theme.title))
        .borders(Borders::ALL)
        .border_style(theme.border);
    let cap_inner = cap_block.inner(caption_area);
    frame.render_widget(cap_block, caption_area);
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.file_caption_input,
            cap_inner.width as usize,
            !app.file_upload_busy,
            false,
            "Nhập ghi chú kèm tài liệu (hoặc để trống rồi nhấn Enter để gửi)...",
            theme,
        )),
        cap_inner,
    );

    // Upload progress status
    if let Some(progress) = &app.file_transfer_status {
        frame.render_widget(
            Paragraph::new(progress.as_str())
                .style(theme.warning)
                .alignment(Alignment::Center),
            progress_area,
        );
    }

    // Footer hints
    let footer = if app.file_upload_busy {
        Line::from(Span::styled("Đang tải file...", theme.warning))
    } else {
        Line::from(vec![
            Span::styled("Ctrl+O", theme.key),
            Span::styled(": chọn file  ", theme.muted),
            Span::styled("↑/↓", theme.key),
            Span::styled(": chọn  ", theme.muted),
            Span::styled(if cfg!(target_os = "macos") { "⌫/^D" } else { "Del" }, theme.key),
            Span::styled(": bỏ file  ", theme.muted),
            Span::styled("Enter", theme.key),
            Span::styled(": gửi ngay  ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": huỷ", theme.muted),
        ])
    };
    frame.render_widget(Paragraph::new(footer).alignment(Alignment::Center), footer_area);
}

pub fn render_my_files(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup_w = area.width.saturating_sub(4).clamp(62, 100);
    let popup_h = area.height.saturating_sub(3).clamp(18, 28);
    let popup = centered_rect(popup_w, popup_h, area);

    app.hitboxes.my_files_list_area = Rect::default();
    app.hitboxes.my_files_btn_download = Rect::default();
    app.hitboxes.my_files_btn_open = Rect::default();
    app.hitboxes.my_files_btn_delete = Rect::default();
    app.hitboxes.my_files_btn_refresh = Rect::default();

    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(
            Line::from(Span::styled(
                " Quản Lý File Đã Tải Lên & Bộ Nhớ Cá Nhân (100 MB) ",
                theme.title,
            ))
            .centered(),
        )
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [quota_area, toolbar_area, list_area, footer_area] = Layout::vertical([
        Constraint::Length(2),
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length(1),
    ])
    .areas(inner);

    // 1. Storage quota progress bar
    let quota = app.my_files.quota_bytes.max(1) as usize;
    let used = app.my_files.used_bytes.max(0) as usize;
    let free = quota.saturating_sub(used);
    let pct = ((used as f64 / quota as f64) * 100.0).clamp(0.0, 100.0);
    let bar_w = 24usize;
    let filled = ((used * bar_w) / quota).min(bar_w);
    let bar = format!(
        "[{}{}]",
        "█".repeat(filled),
        "░".repeat(bar_w.saturating_sub(filled))
    );
    let bar_style = if pct >= 90.0 {
        theme.error
    } else if pct >= 75.0 {
        theme.warning
    } else {
        theme.success
    };

    let quota_lines = vec![
        Line::from(vec![
            Span::styled(" Dung lượng: ", theme.muted),
            Span::styled(bar, bar_style),
            Span::styled(
                format!(
                    "  {} / {} ({:.1}%)",
                    format_bytes(used),
                    format_bytes(quota),
                    pct
                ),
                bar_style,
            ),
            Span::styled(
                format!(
                    "  • Còn trống: {} ({} file)",
                    format_bytes(free),
                    app.my_files.files.len()
                ),
                theme.text,
            ),
        ]),
        Line::from(Span::styled(
            " Xóa file cũ sẽ giải phóng ngay dung lượng bộ nhớ (xóa khỏi Storage & phòng chat).",
            theme.muted,
        )),
    ];
    frame.render_widget(Paragraph::new(quota_lines), quota_area);

    // 2. Clickable action toolbar
    let [btn_dl, btn_open, btn_del, btn_ref] = Layout::horizontal([
        Constraint::Length(19),
        Constraint::Length(15),
        Constraint::Min(22),
        Constraint::Length(15),
    ])
    .areas(toolbar_area);

    app.hitboxes.my_files_btn_download = btn_dl;
    app.hitboxes.my_files_btn_open = btn_open;
    app.hitboxes.my_files_btn_delete = btn_del;
    app.hitboxes.my_files_btn_refresh = btn_ref;

    frame.render_widget(
        Paragraph::new(Span::styled(" [ d: Tải về máy ] ", theme.status_input))
            .alignment(Alignment::Left),
        btn_dl,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(" [ o: Mở file ] ", theme.status_select))
            .alignment(Alignment::Center),
        btn_open,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(
            if cfg!(target_os = "macos") {
                " [ x/⌫: Xóa dọn bộ nhớ ] "
            } else {
                " [ x/Del: Xóa dọn bộ nhớ ] "
            },
            theme.error,
        ))
        .alignment(Alignment::Center),
        btn_del,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(" [ r: Làm mới ] ", theme.key))
            .alignment(Alignment::Right),
        btn_ref,
    );

    // 3. Scrollable list of uploaded files
    let list_block = Block::default()
        .title(Span::styled(" Danh sách file đã upload (mới nhất ở trên) ", theme.muted))
        .borders(Borders::ALL)
        .border_style(theme.border_inactive);
    let list_inner = list_block.inner(list_area);
    frame.render_widget(list_block, list_area);

    app.hitboxes.my_files_list_area = list_inner;

    if app.my_files_loading && app.my_files.files.is_empty() {
        frame.render_widget(
            Paragraph::new("Đang tải danh sách file của bạn...")
                .style(theme.warning)
                .alignment(Alignment::Center),
            list_inner,
        );
    } else if app.my_files.files.is_empty() {
        let empty = vec![
            Line::default(),
            Line::from(Span::styled("Bạn chưa tải lên file hay ảnh nào.", theme.muted)),
            Line::default(),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("F", theme.key),
                Span::styled(" (hoặc ", theme.muted),
                Span::styled("Ctrl+f", theme.key),
                Span::styled(" khi đang gõ) để gửi file tài liệu.", theme.muted),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(empty).alignment(Alignment::Center),
            list_inner,
        );
    } else {
        let visible_rows = list_inner.height as usize;
        if app.my_files_selected < app.my_files_scroll {
            app.my_files_scroll = app.my_files_selected;
        } else if app.my_files_selected >= app.my_files_scroll + visible_rows.max(1) {
            app.my_files_scroll = app.my_files_selected + 1 - visible_rows.max(1);
        }

        let w = list_inner.width as usize;
        let mut lines = Vec::new();
        for (idx, f) in app
            .my_files
            .files
            .iter()
            .enumerate()
            .skip(app.my_files_scroll)
            .take(visible_rows)
        {
            let selected = idx == app.my_files_selected;
            let row_style = if selected {
                theme.selected_row
            } else {
                theme.text
            };
            let badge = file_type_badge(&f.filename, &f.kind);
            let badge_style = if f.kind == "file" {
                theme.accent
            } else {
                theme.warning
            };
            let size_str = format!("{:>9}", format_bytes(f.original_size.max(0) as usize));
            let date_str = f
                .created_at
                .with_timezone(&Local)
                .format("%d/%m %H:%M")
                .to_string();
            let ctx = truncate_str(&f.context_label, 18);
            let right = format!(" {ctx:<18} {size_str}  {date_str} ");

            let badge_col = format!(" {:<7} ", badge);
            let name_budget = w.saturating_sub(1 + str_width(&badge_col) + str_width(&right));
            let name = truncate_str(&f.filename, name_budget);
            let pad =
                w.saturating_sub(1 + str_width(&badge_col) + str_width(&name) + str_width(&right));

            lines.push(Line::from(vec![
                Span::styled(if selected { "▌" } else { " " }, theme.accent),
                Span::styled(badge_col, badge_style),
                Span::styled(name, row_style),
                Span::styled(" ".repeat(pad), row_style),
                Span::styled(right, if selected { row_style } else { theme.muted }),
            ]));
        }
        frame.render_widget(Paragraph::new(lines), list_inner);
    }

    // 4. Footer
    let footer = Line::from(vec![
        Span::styled("↑/↓", theme.key),
        Span::styled(": chọn  ", theme.muted),
        Span::styled(if cfg!(target_os = "macos") { "x/⌫" } else { "x/Del" }, theme.error),
        Span::styled(": xóa file dọn bộ nhớ  ", theme.muted),
        Span::styled("d/Enter", theme.key),
        Span::styled(": tải về  ", theme.muted),
        Span::styled("o", theme.key),
        Span::styled(": mở  ", theme.muted),
        Span::styled("r", theme.key),
        Span::styled(": làm mới  ", theme.muted),
        Span::styled("Esc", theme.key),
        Span::styled(": đóng", theme.muted),
    ]);
    frame.render_widget(Paragraph::new(footer).alignment(Alignment::Center), footer_area);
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
