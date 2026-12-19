use chrono::Local;
use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::App;
use crate::media::{decode_zoomed_image, format_bytes, MAX_IMAGES_PER_SEND};
use crate::ui::{centered_rect, render_input_line};
use ratatui_image::{FilterType, Resize, StatefulImage};

pub fn render_send_images(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    let popup = centered_rect(72, 22, area);

    let count = app.pending_images.len();
    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(
            Line::from(Span::styled(
                format!(" Gửi Ảnh ({count}/{MAX_IMAGES_PER_SEND}) • Xem nhanh + Lưu gốc 100% "),
                theme.title,
            ))
            .centered(),
        )
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [top_bar, list_area, caption_area, progress_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Min(5),
        Constraint::Length(3),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);

    // Top bar with clickable [+ Chọn ảnh từ máy] button
    let total_orig: usize = app
        .pending_images
        .iter()
        .map(|i| i.original_bytes.len())
        .sum();
    let total_thumb: usize = app
        .pending_images
        .iter()
        .map(|i| i.thumb_bytes.len())
        .sum();

    let btn_w = 28u16.min(top_bar.width);
    let pick_rect = Rect {
        x: top_bar.x + 1,
        y: top_bar.y,
        width: btn_w,
        height: 1,
    };
    app.hitboxes.btn_pick_images = pick_rect;

    frame.render_widget(
        Paragraph::new(Span::styled(
            " [ Ctrl+O / Click: Chọn ảnh ] ",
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
        format!(
            "Gốc: {} | Preview tối ưu: {}",
            format_bytes(total_orig),
            format_bytes(total_thumb)
        )
    } else if cfg!(target_os = "macos") {
        "Hoặc dán (Ctrl+V / ⌘V) đường dẫn ảnh từ Finder".to_string()
    } else {
        "Hoặc dán (Ctrl+V) đường dẫn ảnh từ Explorer".to_string()
    };
    frame.render_widget(
        Paragraph::new(summary)
            .style(theme.muted)
            .alignment(Alignment::Right),
        summary_rect,
    );

    // Queued images list (up to 9)
    let list_block = Block::default()
        .title(Span::styled(" Danh sách ảnh chờ gửi ", theme.muted))
        .borders(Borders::ALL)
        .border_style(theme.border_inactive);
    let list_inner = list_block.inner(list_area);
    frame.render_widget(list_block, list_area);

    if app.pending_images.is_empty() {
        let empty = vec![
            Line::default(),
            Line::from(Span::styled(
                "Chưa chọn ảnh nào (tối đa 9 ảnh / lần gửi)",
                theme.muted,
            )),
            Line::from(vec![
                Span::styled("Nhấn ", theme.muted),
                Span::styled("Ctrl+O", theme.key),
                Span::styled(" (hoặc click nút xanh phía trên) để mở cửa sổ chọn nhiều ảnh.", theme.muted),
            ]),
        ];
        frame.render_widget(
            Paragraph::new(empty).alignment(Alignment::Center),
            list_inner,
        );
    } else {
        let w = list_inner.width as usize;
        let mut lines = Vec::new();
        for (idx, img) in app.pending_images.iter().enumerate() {
            let selected = idx == app.pending_image_selected;
            let row_style = if selected {
                theme.selected_row
            } else {
                theme.text
            };
            let right = format!(
                "{}x{} • Gốc {} → Preview {}",
                img.width,
                img.height,
                format_bytes(img.original_bytes.len()),
                format_bytes(img.thumb_bytes.len())
            );
            let left_prefix = format!(" {}. ", idx + 1);
            let name_budget = w.saturating_sub(1 + left_prefix.len() + right.len() + 2);
            let name: String = img.filename.chars().take(name_budget).collect();
            let pad = w.saturating_sub(1 + left_prefix.len() + name.chars().count() + right.len() + 1);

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
        .title(Span::styled(" Chú thích / Caption (tuỳ chọn) ", theme.title))
        .borders(Borders::ALL)
        .border_style(theme.border);
    let cap_inner = cap_block.inner(caption_area);
    frame.render_widget(cap_block, caption_area);
    frame.render_widget(
        Paragraph::new(render_input_line(
            &app.image_caption_input,
            cap_inner.width as usize,
            !app.image_upload_busy,
            false,
            "Nhập chú thích kèm theo ảnh (hoặc để trống rồi nhấn Enter để gửi)...",
            theme,
        )),
        cap_inner,
    );

    // Upload progress status
    if let Some(progress) = &app.image_transfer_status {
        frame.render_widget(
            Paragraph::new(progress.as_str())
                .style(theme.warning)
                .alignment(Alignment::Center),
            progress_area,
        );
    }

    // Footer hints
    let footer = if app.image_upload_busy {
        Line::from(Span::styled("Đang tải ảnh...", theme.warning))
    } else {
        Line::from(vec![
            Span::styled("Ctrl+O", theme.key),
            Span::styled(": chọn ảnh  ", theme.muted),
            Span::styled("↑/↓", theme.key),
            Span::styled(": chọn  ", theme.muted),
            Span::styled(if cfg!(target_os = "macos") { "⌫/^D" } else { "Del" }, theme.key),
            Span::styled(": bỏ ảnh  ", theme.muted),
            Span::styled("Enter", theme.key),
            Span::styled(": gửi ngay  ", theme.muted),
            Span::styled("Esc", theme.key),
            Span::styled(": huỷ", theme.muted),
        ])
    };
    frame.render_widget(Paragraph::new(footer).alignment(Alignment::Center), footer_area);
}

pub fn render_image_viewer(frame: &mut Frame, area: Rect, app: &mut App) {
    let theme = &app.theme;
    // Maximize the viewer canvas to fill the entire terminal window for maximum sharpness
    let popup_w = area.width.saturating_sub(2).max(50);
    let popup_h = area.height.max(16);
    let popup = centered_rect(popup_w, popup_h, area);

    app.hitboxes.viewer_preview_area = Rect::default();
    app.hitboxes.viewer_btn_prev = Rect::default();
    app.hitboxes.viewer_btn_next = Rect::default();
    app.hitboxes.viewer_btn_zoom_in = Rect::default();
    app.hitboxes.viewer_btn_zoom_out = Rect::default();
    app.hitboxes.viewer_btn_hd = Rect::default();
    app.hitboxes.viewer_btn_download = Rect::default();

    let total = app.viewer_items.len();
    let idx = app.viewer_index.min(total.saturating_sub(1));
    let mode_label = app.image_protocol_label();
    let title = if total > 0 {
        format!(
            "🖼 Trình Xem Ảnh EChat ({}/{}) • {} • Zoom {}%",
            idx + 1,
            total,
            mode_label,
            app.viewer_zoom_pct
        )
    } else {
        "🖼 Trình Xem Ảnh EChat".to_string()
    };

    frame.render_widget(Clear, popup);
    let block = Block::default()
        .title(Line::from(Span::styled(format!(" {title} "), theme.title)).centered())
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [meta_area, toolbar_area, preview_area, status_area, footer_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Min(6),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .areas(inner);

    let Some(item) = app.viewer_items.get(idx).cloned() else {
        frame.render_widget(
            Paragraph::new("Cuộc trò chuyện này chưa có ảnh nào.")
                .style(theme.muted)
                .alignment(Alignment::Center),
            preview_area,
        );
        return;
    };

    let ts = item
        .created_at
        .with_timezone(&Local)
        .format("%Y-%m-%d %H:%M")
        .to_string();
    let orig_size = format_bytes(item.meta.original_size.max(0) as usize);

    let meta_line = Line::from(vec![
        Span::styled(" ", theme.muted),
        Span::styled(item.meta.filename.clone(), theme.accent),
        Span::styled(
            format!(
                "  ({}×{} • Gốc: {orig_size} • Nhóm {}/{})",
                item.meta.width, item.meta.height, item.batch_pos, item.batch_total
            ),
            theme.text,
        ),
        Span::styled(format!("  • @{} ({ts})", item.sender_label), theme.muted),
    ]);
    frame.render_widget(Paragraph::new(meta_line), meta_area);

    // Clickable action toolbar inside viewer
    let [btn_prev, btn_zout, btn_zin, btn_dl, btn_ext, btn_next] = Layout::horizontal([
        Constraint::Length(12),
        Constraint::Length(10),
        Constraint::Length(14),
        Constraint::Min(18),
        Constraint::Length(17),
        Constraint::Length(11),
    ])
    .areas(toolbar_area);

    app.hitboxes.viewer_btn_prev = btn_prev;
    app.hitboxes.viewer_btn_zoom_out = btn_zout;
    app.hitboxes.viewer_btn_zoom_in = btn_zin;
    app.hitboxes.viewer_btn_download = btn_dl;
    app.hitboxes.viewer_btn_hd = btn_ext;
    app.hitboxes.viewer_btn_next = btn_next;

    frame.render_widget(
        Paragraph::new(Span::styled(" [ ← Trước ]", theme.key)).alignment(Alignment::Left),
        btn_prev,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(" [ - Thu ]", theme.key)).alignment(Alignment::Center),
        btn_zout,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(
            format!(" [ + {}% ]", app.viewer_zoom_pct),
            theme.status_input,
        ))
        .alignment(Alignment::Center),
        btn_zin,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(" [ d: Tải gốc 100% ] ", theme.status_select))
            .alignment(Alignment::Center),
        btn_dl,
    );
    frame.render_widget(
        Paragraph::new(Span::styled(" [ o: Mở ngoài ] ", theme.muted))
            .alignment(Alignment::Center),
        btn_ext,
    );
    frame.render_widget(
        Paragraph::new(Span::styled("[ Sau → ] ", theme.key)).alignment(Alignment::Right),
        btn_next,
    );

    // Full-area crisp in-app image viewport powered by ratatui-image
    let preview_block = Block::default()
        .borders(Borders::ALL)
        .border_style(theme.border_inactive);
    let preview_inner = preview_block.inner(preview_area);
    frame.render_widget(preview_block, preview_area);
    app.hitboxes.viewer_preview_area = preview_inner;

    let has_source = app.thumb_cache.contains_key(&item.meta.id)
        || app
            .downloaded_paths
            .get(&item.meta.id)
            .is_some_and(|p| p.exists());

    if has_source {
        let state_key = (
            item.meta.id,
            app.viewer_zoom_pct,
            app.viewer_pan_x_pct,
            app.viewer_pan_y_pct,
        );
        let needs_rebuild = app
            .viewer_image_state
            .as_ref()
            .is_none_or(|(k, _)| *k != state_key);

        if needs_rebuild {
            // Prefer already-downloaded 100% original file for maximum sharpness when available
            let downloaded_bytes = app
                .downloaded_paths
                .get(&item.meta.id)
                .filter(|p| p.exists())
                .and_then(|p| std::fs::read(p).ok());
            let raw_bytes: Option<&[u8]> = downloaded_bytes
                .as_deref()
                .or_else(|| app.thumb_cache.get(&item.meta.id).map(Vec::as_slice));

            if let Some(bytes) = raw_bytes {
                if let Ok(dyn_img) = decode_zoomed_image(
                    bytes,
                    app.viewer_zoom_pct,
                    app.viewer_pan_x_pct as f32 / 100.0,
                    app.viewer_pan_y_pct as f32 / 100.0,
                ) {
                    let proto = app.image_picker.new_resize_protocol(dyn_img);
                    app.viewer_image_state = Some((state_key, proto));
                } else {
                    app.viewer_image_state = None;
                }
            } else {
                app.viewer_image_state = None;
            }
        }

        if let Some((_, ref mut state)) = app.viewer_image_state {
            let resize = Resize::Scale(Some(FilterType::Lanczos3));
            let fit = state.size_for(resize.clone(), preview_inner);
            let x = preview_inner.x + preview_inner.width.saturating_sub(fit.width) / 2;
            let y = preview_inner.y + preview_inner.height.saturating_sub(fit.height) / 2;
            let img_rect = Rect::new(
                x,
                y,
                fit.width.min(preview_inner.width),
                fit.height.min(preview_inner.height),
            );
            frame.render_stateful_widget(StatefulImage::default().resize(resize), img_rect, state);
            let _ = state.last_encoding_result();
        } else {
            frame.render_widget(
                Paragraph::new("Không giải mã được bản preview ảnh.")
                    .style(theme.muted)
                    .alignment(Alignment::Center),
                preview_inner,
            );
        }
    } else {
        frame.render_widget(
            Paragraph::new("Đang tải ảnh rõ nét...")
                .style(theme.warning)
                .alignment(Alignment::Center),
            preview_inner,
        );
    }

    if let Some(status) = &app.image_transfer_status {
        frame.render_widget(
            Paragraph::new(status.as_str())
                .style(theme.success)
                .alignment(Alignment::Center),
            status_area,
        );
    } else if let Some(saved) = app.downloaded_paths.get(&item.meta.id) {
        frame.render_widget(
            Paragraph::new(format!("✓ Đã tải ảnh gốc: {}", saved.display()))
                .style(theme.success)
                .alignment(Alignment::Center),
            status_area,
        );
    } else if app.viewer_zoom_pct > 100 {
        frame.render_widget(
            Paragraph::new("Đang phóng to: dùng ↑↓←→ để di chuyển vùng xem • 0 để về 100% • [/] đổi ảnh")
                .style(theme.accent)
                .alignment(Alignment::Center),
            status_area,
        );
    }

    let footer = Line::from(vec![
        Span::styled("+/-/Cuộn/Click", theme.key),
        Span::styled(": phóng to  ", theme.muted),
        Span::styled("0", theme.key),
        Span::styled(": 100%  ", theme.muted),
        Span::styled("←/→", theme.key),
        Span::styled(
            if app.viewer_zoom_pct > 100 {
                ": di chuyển  "
            } else {
                ": chuyển ảnh  "
            },
            theme.muted,
        ),
        Span::styled("d/Enter", theme.key),
        Span::styled(": tải gốc  ", theme.muted),
        Span::styled("D", theme.key),
        Span::styled(format!(": tải {} ảnh  ", item.batch_total), theme.muted),
        Span::styled("p", theme.key),
        Span::styled(": đổi mode  ", theme.muted),
        Span::styled("o", theme.key),
        Span::styled(": mở ngoài  ", theme.muted),
        Span::styled("Esc", theme.key),
        Span::styled(": đóng", theme.muted),
    ]);
    frame.render_widget(Paragraph::new(footer).alignment(Alignment::Center), footer_area);
}
