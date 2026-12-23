use ratatui::{
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};

use crate::app::ConfirmAction;
use crate::theme::Theme;
use crate::ui::centered_rect;

pub fn render(frame: &mut Frame, area: Rect, action: &ConfirmAction, theme: &Theme) {
    let (title, prompt) = match action {
        ConfirmAction::RemoveFriend { username, .. } => (
            " Remove Friend ",
            format!("Remove @{username} from your friends list?"),
        ),
        ConfirmAction::LeaveRoom { name, .. } => (
            " Leave Server ",
            format!("Rời khỏi {name}? (Slot thành viên sẽ được giải phóng)"),
        ),
        ConfirmAction::DeleteSocialPost { post_id } => (
            " Xóa bài viết ",
            format!("Xóa vĩnh viễn bài viết #{post_id} và toàn bộ bình luận?"),
        ),
        ConfirmAction::DeleteSocialComment { .. } => (
            " Xóa bình luận ",
            "Xóa bình luận này và các phản hồi con bên dưới?".to_string(),
        ),
        ConfirmAction::Logout => (" Logout ", "Log out of your current account?".to_string()),
    };

    let popup = centered_rect(54, 6, area);
    frame.render_widget(Clear, popup);

    let instructions = Line::from(vec![
        Span::styled(" Confirm ", theme.text),
        Span::styled("<y/Enter>", theme.key),
        Span::styled(" Cancel ", theme.text),
        Span::styled("<n/Esc> ", theme.key),
    ])
    .centered();

    let block = Block::default()
        .title(Line::from(Span::styled(title, theme.title)).centered())
        .title_bottom(instructions)
        .borders(Borders::ALL)
        .border_style(theme.warning);
    let inner = block.inner(popup);
    frame.render_widget(block, popup);

    let msg_area = Rect {
        x: inner.x + 1,
        y: inner.y + 1,
        width: inner.width.saturating_sub(2),
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(prompt)
            .style(theme.text)
            .alignment(Alignment::Center),
        msg_area,
    );
}
