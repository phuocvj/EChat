use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Wrap},
    Frame,
};

use crate::app::{App, UpdateState};
use crate::ui::centered_rect;
use crate::updater::CURRENT_VERSION;

pub fn render(frame: &mut Frame, area: Rect, app: &App) {
    let theme = &app.theme;
    let popup = centered_rect(64, 17, area);
    frame.render_widget(Clear, popup);

    let border_style = match &app.update_state {
        UpdateState::Error(_) => theme.error,
        UpdateState::Installed { .. } => theme.success,
        _ => theme.border,
    };
    let block = Block::default()
        .title(
            Line::from(Span::styled(
                format!(" EChat Auto-Update (v{CURRENT_VERSION}) "),
                theme.title,
            ))
            .centered(),
        )
        .borders(Borders::ALL)
        .border_style(border_style);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let [body_area, footer_area] =
        Layout::vertical([Constraint::Min(4), Constraint::Length(1)]).areas(inner);

    match &app.update_state {
        UpdateState::Idle => {
            let repo_msg = match app.config.normalized_github_repo() {
                Some(r) => format!("Repository: github.com/{r}"),
                None => "Chưa cấu hình github_repo trong Cargo.toml / echat.toml".to_string(),
            };
            let lines = vec![
                Line::default(),
                Line::from(Span::styled(
                    format!("Phiên bản hiện tại: v{CURRENT_VERSION}"),
                    theme.text,
                )),
                Line::from(Span::styled(repo_msg, theme.muted)),
                Line::default(),
                Line::from(Span::styled(
                    "Nhấn Enter để kiểm tra bản cập nhật mới nhất từ GitHub Releases.",
                    theme.accent,
                )),
            ];
            frame.render_widget(
                Paragraph::new(lines)
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true }),
                body_area,
            );
            render_footer(
                frame,
                footer_area,
                vec![
                    Span::styled("Enter", theme.key),
                    Span::styled(": kiểm tra   ", theme.muted),
                    Span::styled("Esc", theme.key),
                    Span::styled(": đóng", theme.muted),
                ],
            );
        }
        UpdateState::Checking => {
            let lines = vec![
                Line::default(),
                Line::default(),
                Line::from(Span::styled(
                    "Đang kiểm tra bản phát hành mới nhất trên GitHub...",
                    theme.warning,
                )),
            ];
            frame.render_widget(
                Paragraph::new(lines).alignment(Alignment::Center),
                body_area,
            );
            render_footer(
                frame,
                footer_area,
                vec![
                    Span::styled("Esc", theme.key),
                    Span::styled(": đóng", theme.muted),
                ],
            );
        }
        UpdateState::Available(rel) => {
            let size_mb = rel.asset_size as f64 / (1024.0 * 1024.0);
            let mut lines = vec![
                Line::from(vec![
                    Span::styled(" Phiên bản mới: ", theme.muted),
                    Span::styled(format!("v{CURRENT_VERSION}"), theme.text),
                    Span::styled("  →  ", theme.muted),
                    Span::styled(format!("v{}", rel.version), theme.success),
                    Span::styled(
                        format!("  ({} • {:.2} MB)", rel.asset_name, size_mb),
                        theme.muted,
                    ),
                ]),
                Line::from(Span::styled(format!(" {}", rel.title), theme.accent)),
                Line::from(Span::styled(
                    "─".repeat(body_area.width as usize),
                    theme.muted,
                )),
            ];
            for note_line in rel.notes.lines().take(7) {
                lines.push(Line::from(Span::styled(format!(" {note_line}"), theme.text)));
            }
            if !rel.html_url.is_empty() {
                lines.push(Line::default());
                lines.push(Line::from(Span::styled(
                    format!(" {}", rel.html_url),
                    theme.muted,
                )));
            }
            frame.render_widget(
                Paragraph::new(lines).wrap(Wrap { trim: false }),
                body_area,
            );
            render_footer(
                frame,
                footer_area,
                vec![
                    Span::styled("Enter", theme.key),
                    Span::styled(": tải & cập nhật ngay   ", theme.muted),
                    Span::styled("Esc", theme.key),
                    Span::styled(": để sau", theme.muted),
                ],
            );
        }
        UpdateState::Downloading {
            release,
            downloaded,
            total,
        } => {
            let bar_w = 34usize;
            let (pct, filled) = if *total > 0 {
                let p = ((*downloaded as f64 / *total as f64) * 100.0).min(100.0);
                let f = ((*downloaded as usize * bar_w) / (*total as usize).max(1)).min(bar_w);
                (p, f)
            } else {
                (0.0, 0)
            };
            let bar = format!(
                "[{}{}]",
                "█".repeat(filled),
                "░".repeat(bar_w.saturating_sub(filled))
            );
            let dl_mb = *downloaded as f64 / (1024.0 * 1024.0);
            let tot_mb = *total as f64 / (1024.0 * 1024.0);

            let lines = vec![
                Line::default(),
                Line::from(Span::styled(
                    format!("Đang tải EChat v{} từ GitHub Releases...", release.version),
                    theme.accent,
                )),
                Line::default(),
                Line::from(Span::styled(bar, theme.success)),
                Line::default(),
                Line::from(Span::styled(
                    if *total > 0 {
                        format!("{pct:.1}%  ({dl_mb:.2} MB / {tot_mb:.2} MB)")
                    } else {
                        format!("{dl_mb:.2} MB đã tải...")
                    },
                    theme.text,
                )),
            ];
            frame.render_widget(
                Paragraph::new(lines).alignment(Alignment::Center),
                body_area,
            );
            render_footer(
                frame,
                footer_area,
                vec![Span::styled("Vui lòng chờ tải hoàn tất...", theme.muted)],
            );
        }
        UpdateState::Installed { version, .. } => {
            let lines = vec![
                Line::default(),
                Line::from(Span::styled(
                    format!("✓ Đã cập nhật thành công lên v{version}!"),
                    theme.success,
                )),
                Line::default(),
                Line::from(Span::styled(
                    if cfg!(windows) {
                        "File echat.exe mới đã sẵn sàng thay thế bản cũ."
                    } else {
                        "File echat mới đã sẵn sàng thay thế bản cũ."
                    },
                    theme.text,
                )),
                Line::default(),
                Line::from(Span::styled(
                    " [ Nhấn Enter để khởi động lại EChat ngay ] ",
                    theme.status_input,
                )),
            ];
            frame.render_widget(
                Paragraph::new(lines).alignment(Alignment::Center),
                body_area,
            );
            render_footer(
                frame,
                footer_area,
                vec![
                    Span::styled("Enter", theme.key),
                    Span::styled(": khởi động lại ngay   ", theme.muted),
                    Span::styled("Esc", theme.key),
                    Span::styled(": tiếp tục dùng bản cũ", theme.muted),
                ],
            );
        }
        UpdateState::Error(err) => {
            let lines = vec![
                Line::default(),
                Line::from(Span::styled("Cập nhật thất bại:", theme.error)),
                Line::default(),
                Line::from(Span::styled(err.clone(), theme.text)),
            ];
            frame.render_widget(
                Paragraph::new(lines)
                    .alignment(Alignment::Center)
                    .wrap(Wrap { trim: true }),
                body_area,
            );
            render_footer(
                frame,
                footer_area,
                vec![
                    Span::styled("Enter/r", theme.key),
                    Span::styled(": thử lại   ", theme.muted),
                    Span::styled("Esc", theme.key),
                    Span::styled(": đóng", theme.muted),
                ],
            );
        }
    }
}

fn render_footer(frame: &mut Frame, area: Rect, spans: Vec<Span<'static>>) {
    frame.render_widget(
        Paragraph::new(Line::from(spans)).alignment(Alignment::Center),
        area,
    );
}
