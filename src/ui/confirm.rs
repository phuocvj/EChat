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
        ConfirmAction::Logout => (" Logout ", "Log out of your current account?".to_string()),
    };

    let popup = centered_rect(52, 6, area);
    frame.render_widget(Clear, popup);

    let block = Block::default()
        .title(title)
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

    let hint_area = Rect {
        x: inner.x + 1,
        y: inner.y + inner.height.saturating_sub(1),
        width: inner.width.saturating_sub(2),
        height: 1,
    };
    frame.render_widget(
        Paragraph::new(Line::from(vec![
            Span::styled("y/Enter", theme.key),
            Span::styled(": confirm   ", theme.muted),
            Span::styled("n/Esc", theme.key),
            Span::styled(": cancel", theme.muted),
        ]))
        .alignment(Alignment::Center),
        hint_area,
    );
}
