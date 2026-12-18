use ratatui::style::{Color, Modifier, Style};

/// Visual palette closely modeled after `preiter93/tuigram`.
#[derive(Debug, Clone)]
pub struct Colors {
    pub text: Color,
    pub muted: Color,
    pub accent: Color,
    pub highlight: Color,
    pub success: Color,
    pub error: Color,
    pub warning: Color,
    pub help: Color,
    pub black: Color,
    pub surface_selected: Color,
}

impl Default for Colors {
    fn default() -> Self {
        Self {
            text: Color::White,
            muted: Color::DarkGray,
            accent: Color::Rgb(138, 180, 248),
            highlight: Color::Yellow,
            success: Color::Green,
            error: Color::Red,
            warning: Color::Yellow,
            help: Color::Magenta,
            black: Color::Black,
            surface_selected: Color::Rgb(35, 45, 65),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Theme {
    pub text: Style,
    pub muted: Style,
    pub accent: Style,
    pub success: Style,
    pub error: Style,
    pub warning: Style,
    pub status_normal: Style,
    pub status_input: Style,
    pub status_select: Style,
    pub status_help: Style,
    pub border: Style,
    pub border_inactive: Style,
    pub selected_row: Style,
    pub key: Style,
    pub badge_unread: Style,
    pub self_sender: Style,
    pub peer_sender: Style,
}

impl Default for Theme {
    fn default() -> Self {
        let c = Colors::default();
        Self {
            text: Style::default().fg(c.text),
            muted: Style::default().fg(c.muted),
            accent: Style::default().fg(c.accent).add_modifier(Modifier::BOLD),
            success: Style::default().fg(c.success).add_modifier(Modifier::BOLD),
            error: Style::default().fg(c.error).add_modifier(Modifier::BOLD),
            warning: Style::default().fg(c.warning).add_modifier(Modifier::BOLD),
            status_normal: Style::default()
                .fg(c.black)
                .bg(c.accent)
                .add_modifier(Modifier::BOLD),
            status_input: Style::default()
                .fg(c.black)
                .bg(c.success)
                .add_modifier(Modifier::BOLD),
            status_select: Style::default()
                .fg(c.black)
                .bg(c.warning)
                .add_modifier(Modifier::BOLD),
            status_help: Style::default()
                .fg(c.black)
                .bg(c.help)
                .add_modifier(Modifier::BOLD),
            border: Style::default().fg(c.accent),
            border_inactive: Style::default().fg(c.muted),
            selected_row: Style::default()
                .fg(c.text)
                .bg(c.surface_selected)
                .add_modifier(Modifier::BOLD),
            key: Style::default().fg(c.highlight),
            badge_unread: Style::default()
                .fg(c.black)
                .bg(c.highlight)
                .add_modifier(Modifier::BOLD),
            self_sender: Style::default().fg(c.accent).add_modifier(Modifier::BOLD),
            peer_sender: Style::default().fg(c.success).add_modifier(Modifier::BOLD),
        }
    }
}
