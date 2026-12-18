use ratatui::{
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::theme::Theme;
use crate::ui::centered_rect;

struct HelpEntry {
    keys: &'static str,
    description: &'static str,
}

struct HelpSection {
    title: &'static str,
    entries: &'static [HelpEntry],
}

const LEFT_SECTIONS: &[HelpSection] = &[
    HelpSection {
        title: "[Điều hướng & Cuộn]",
        entries: &[
            HelpEntry {
                keys: "1 / 2 / 3",
                description: "Tab Bạn bè / Máy chủ / Private",
            },
            HelpEntry {
                keys: "j/k, ↑/↓",
                description: "Chọn bạn bè hoặc phòng chat",
            },
            HelpEntry {
                keys: "PgUp/Dn/End",
                description: "Cuộn vô hạn / Về tin mới nhất",
            },
            HelpEntry {
                keys: "Kéo chuột",
                description: "Bôi đen & tự động copy chat",
            },
            HelpEntry {
                keys: "Chuột phải",
                description: "Copy toàn bộ tin nhắn",
            },
        ],
    },
    HelpSection {
        title: "[Nhắn tin, Reply & Soạn thảo]",
        entries: &[
            HelpEntry {
                keys: "i / Enter",
                description: "Vào phòng / Gõ & gửi tin nhắn",
            },
            HelpEntry {
                keys: "Ctrl+Enter/J",
                description: "Xuống dòng (hoặc Shift+Enter)",
            },
            HelpEntry {
                keys: "Ctrl+A",
                description: "Chọn tất cả trong ô nhập tin",
            },
            HelpEntry {
                keys: "Shift+←/→",
                description: "Bôi đen từng ký tự (Ctrl+C/X)",
            },
            HelpEntry {
                keys: "R / 2-Click",
                description: "Reply / Quote tin (Alt+↑/↓)",
            },
            HelpEntry {
                keys: "Hover tin",
                description: "Hiện [Thu hồi] / [Xóa] dưới tin của bạn",
            },
            HelpEntry {
                keys: "Alt+V/Ctrl+V",
                description: "Dán file, ảnh & ảnh chụp màn hình",
            },
            HelpEntry {
                keys: "p / F",
                description: "Gửi ảnh (9) / Gửi tài liệu (5)",
            },
            HelpEntry {
                keys: "v / Click",
                description: "Xem ảnh HD / Tải ảnh & file gốc",
            },
            HelpEntry {
                keys: "M",
                description: "Quản lý file & bộ nhớ 100 MB",
            },
        ],
    },
];

const RIGHT_SECTIONS: &[HelpSection] = &[
    HelpSection {
        title: "[Bạn bè & Phòng chat]",
        entries: &[
            HelpEntry {
                keys: "/ hoặc s",
                description: "Tìm kiếm người dùng & kết bạn",
            },
            HelpEntry {
                keys: "f",
                description: "Xem lời mời kết bạn",
            },
            HelpEntry {
                keys: "n / J",
                description: "Tạo phòng riêng / Nhập mã 6 ký tự",
            },
            HelpEntry {
                keys: "a",
                description: "Ghim thông báo phòng (Chủ phòng)",
            },
            HelpEntry {
                keys: "m",
                description: "Thành viên (M:Mute K:Xóa B:Ban)",
            },
            HelpEntry {
                keys: "D",
                description: "Hủy kết bạn / Rời phòng chat",
            },
        ],
    },
    HelpSection {
        title: "[Giao diện, Thông báo & Hệ thống]",
        entries: &[
            HelpEntry {
                keys: "u",
                description: "Đổi UI chat (Hiện đại 2 bên / 1 bên)",
            },
            HelpEntry {
                keys: "S hoặc ,",
                description: "Cài đặt thông báo Toast & UI",
            },
            HelpEntry {
                keys: "U",
                description: "Kiểm tra & tự động cập nhật app",
            },
            HelpEntry {
                keys: "L",
                description: "Đăng xuất tài khoản",
            },
            HelpEntry {
                keys: "F1 hoặc ?",
                description: "Mở / Đóng bảng chức năng này",
            },
            HelpEntry {
                keys: "q, Ctrl+C",
                description: "Thoát EChat",
            },
        ],
    },
];

pub fn render(frame: &mut Frame, area: Rect, theme: &Theme) {
    let popup_w = 88u16.min(area.width.saturating_sub(2).max(60));
    let popup_h = 24u16.min(area.height.saturating_sub(1).max(16));
    let popup = centered_rect(popup_w, popup_h, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(" 📋 Bảng Chức Năng & Phím Tắt EChat ")
        .borders(Borders::ALL)
        .border_style(theme.border);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let left_lines = build_column(LEFT_SECTIONS, theme);
    let right_lines = build_column(RIGHT_SECTIONS, theme);

    let half = inner.width / 2;
    let left_area = Rect {
        x: inner.x + 1,
        y: inner.y + 1,
        width: half.saturating_sub(2),
        height: inner.height.saturating_sub(2),
    };
    let right_area = Rect {
        x: inner.x + half + 1,
        y: inner.y + 1,
        width: inner.width.saturating_sub(half + 2),
        height: inner.height.saturating_sub(2),
    };

    frame.render_widget(Paragraph::new(left_lines), left_area);
    frame.render_widget(Paragraph::new(right_lines), right_area);

    let footer = Rect {
        x: inner.x + 1,
        y: inner.y + inner.height.saturating_sub(1),
        width: inner.width.saturating_sub(2),
        height: 1,
    };
    frame.render_widget(
        Paragraph::new("Nhấn phím bất kỳ hoặc click chuột để đóng")
            .style(theme.muted)
            .alignment(Alignment::Center),
        footer,
    );
}

fn build_column(sections: &[HelpSection], theme: &Theme) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    for (idx, sec) in sections.iter().enumerate() {
        if idx > 0 {
            lines.push(Line::default());
        }
        lines.push(Line::from(Span::styled(sec.title, theme.accent)));
        for entry in sec.entries {
            lines.push(Line::from(vec![
                Span::styled(format!(" {:<13}", entry.keys), theme.key),
                Span::styled(entry.description, theme.text),
            ]));
        }
    }
    lines
}
