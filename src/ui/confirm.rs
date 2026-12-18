use ratatui::{
    layout::{Alignment, Rect},
    text::{Line, Span},
    widgets::Paragraph,
    Frame,
};

use crate::app::ConfirmAction;
use crate::theme::Theme;
use crate::ui::centered_rect;
use crate::ui::exabind::{self, palette};

pub fn render(frame: &mut Frame, area: Rect, action: &ConfirmAction, theme: &Theme) {
    let (title, prompt) = match action {
        ConfirmAction::RemoveFriend { username, .. } => (
            "Remove Friend",
            format!("Remove @{username} from your friends list?"),
        ),
        ConfirmAction::LeaveRoom { name, .. } => (
            "Leave Server",
            format!("Rời khỏi {name}? (Slot thành viên sẽ được giải phóng)"),
        ),
        ConfirmAction::Logout => ("Logout", "Log out of your current account?".to_string()),
    };

    let popup = centered_rect(52, 6, area);
    let inner = exabind::render_panel(frame, popup, title, palette::CORAL, true, true, 0.0);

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
