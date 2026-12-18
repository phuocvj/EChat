use ratatui::{
    layout::{Alignment, Constraint, Layout, Rect},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use crate::theme::Theme;
use crate::ui::centered_rect;
use crate::ui::exabind::{self, palette};

struct HelpEntry {
    keys: &'static str,
    description: &'static str,
}

struct HelpSection {
    title: &'static str,
    entries: &'static [HelpEntry],
}

#[cfg(not(target_os = "macos"))]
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
                description: "Hiện Sửa · Thu hồi · Xóa dưới tin bạn",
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

#[cfg(target_os = "macos")]
const LEFT_SECTIONS: &[HelpSection] = &[
    HelpSection {
        title: "[Điều hướng & Cuộn (macOS)]",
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
                keys: "^U/^D, [/], e",
                description: "Cuộn lịch sử / Phím e về mới nhất",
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
                keys: "^J / ⌥Enter",
                description: "Xuống dòng (Shift+↵ ở iTerm2/Ghostty)",
            },
            HelpEntry {
                keys: "⌘A / ^A",
                description: "Chọn tất cả (⌘/Ctrl+C, X, ⌥⌫ xóa từ)",
            },
            HelpEntry {
                keys: "⌥←/→, ⌘←/→",
                description: "Nhảy từng từ / Đầu-cuối dòng (+Shift)",
            },
            HelpEntry {
                keys: "R / 2-Click",
                description: "Reply / Quote tin (^R/^N hoặc ⌥↑/↓)",
            },
            HelpEntry {
                keys: "Ctrl+T / F4",
                description: "Chọn hiệu ứng tin nhắn (Tuyết, Lửa...)",
            },
            HelpEntry {
                keys: "Ctrl+V / ⌘V",
                description: "Dán file Finder, ảnh & chụp màn hình",
            },
            HelpEntry {
                keys: "p / F",
                description: "Gửi ảnh (9) / Gửi tài liệu (5)",
            },
            HelpEntry {
                keys: "v / Click",
                description: "Xem ảnh HD (Preview) / Tải gốc",
            },
            HelpEntry {
                keys: "M",
                description: "Quản lý file & bộ nhớ 100 MB",
            },
        ],
    },
];

#[cfg(not(target_os = "macos"))]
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

#[cfg(target_os = "macos")]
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
                description: "Cài đặt Thông báo macOS & UI",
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
                keys: "? hoặc ^/",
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
    let popup_w = 94u16.min(area.width.saturating_sub(2).max(60));
    let popup_h = 25u16.min(area.height.saturating_sub(1).max(16));
    let popup = centered_rect(popup_w, popup_h, area);
    let inner = exabind::render_panel(
        frame,
        popup,
        "📋 Bảng Chức Năng & Phím Tắt EChat",
        palette::MINT,
        true,
        true,
        0.0,
    );

    let [grid_area, footer_area] =
        Layout::vertical([Constraint::Min(8), Constraint::Length(1)]).areas(inner);
    let [left_col, _gap, right_col] = Layout::horizontal([
        Constraint::Percentage(50),
        Constraint::Length(1),
        Constraint::Percentage(50),
    ])
    .areas(grid_area);

    // 2×2 exabind bento category cards inside the Help overlay
    let [l_top, l_bot] =
        Layout::vertical([Constraint::Length(7), Constraint::Min(6)]).areas(left_col);
    let [r_top, r_bot] =
        Layout::vertical([Constraint::Length(8), Constraint::Min(6)]).areas(right_col);

    if let Some(sec) = LEFT_SECTIONS.first() {
        let card_in = exabind::render_sub_box(frame, l_top, sec.title, palette::MINT, true, 0.1);
        frame.render_widget(Paragraph::new(build_entries(sec.entries, theme)), card_in);
    }
    if let Some(sec) = LEFT_SECTIONS.get(1) {
        let card_in = exabind::render_sub_box(frame, l_bot, sec.title, palette::ROSE, true, 0.35);
        frame.render_widget(Paragraph::new(build_entries(sec.entries, theme)), card_in);
    }
    if let Some(sec) = RIGHT_SECTIONS.first() {
        let card_in = exabind::render_sub_box(frame, r_top, sec.title, palette::SKY, true, 0.6);
        frame.render_widget(Paragraph::new(build_entries(sec.entries, theme)), card_in);
    }
    if let Some(sec) = RIGHT_SECTIONS.get(1) {
        let card_in =
            exabind::render_sub_box(frame, r_bot, sec.title, palette::LAVENDER, true, 0.85);
        frame.render_widget(Paragraph::new(build_entries(sec.entries, theme)), card_in);
    }

    frame.render_widget(
        Paragraph::new("Nhấn phím bất kỳ hoặc click chuột để đóng")
            .style(theme.muted)
            .alignment(Alignment::Center),
        footer_area,
    );
}

fn build_entries(entries: &[HelpEntry], theme: &Theme) -> Vec<Line<'static>> {
    entries
        .iter()
        .map(|entry| {
            Line::from(vec![
                Span::styled(format!(" {:<13}", entry.keys), theme.key),
                Span::styled(entry.description, theme.text),
            ])
        })
        .collect()
}
