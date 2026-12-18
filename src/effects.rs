use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier},
};
use std::sync::OnceLock;
use std::time::Instant;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Effect {
    #[default]
    Plain,
    Rainbow,
    Wave,
    Snow,
    Sparkle,
    Fire,
}

impl Effect {
    pub const ALL: [Self; 6] = [
        Self::Plain,
        Self::Rainbow,
        Self::Wave,
        Self::Snow,
        Self::Sparkle,
        Self::Fire,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Plain => "Không hiệu ứng",
            Self::Rainbow => "Cầu vồng",
            Self::Wave => "Gợn sóng",
            Self::Snow => "Tuyết rơi",
            Self::Sparkle => "Lấp lánh",
            Self::Fire => "Lửa hồng",
        }
    }

    // This versioned header travels inside the existing encrypted text.
    const PREFIX: &'static str = "\u{1e}echat-fx/1/";
    pub fn encode(self, text: &str) -> String {
        if self == Self::Plain && !text.starts_with(Self::PREFIX) {
            return text.to_owned();
        }
        format!("{}{}\n{text}", Self::PREFIX, self as u8)
    }

    pub fn unpack(text: &mut String) -> Self {
        let Some((tag, body)) = text
            .strip_prefix(Self::PREFIX)
            .and_then(|s| s.split_once('\n'))
        else {
            return Self::Plain;
        };
        let Some(effect) = tag.parse::<usize>().ok().and_then(|i| Self::ALL.get(i)) else {
            return Self::Plain;
        };
        text.drain(..text.len() - body.len());
        *effect
    }
}

pub fn phase() -> usize {
    static START: OnceLock<Instant> = OnceLock::new();
    (START.get_or_init(Instant::now).elapsed().as_millis() / 140) as usize
}

// Each body line has one spare cell to its left. Move the rendered cells
// together so combining marks and wide glyphs keep their terminal widths.
pub fn paint(buf: &mut Buffer, area: Rect, effect: Effect, tick: usize, row: usize) {
    let x = area.x;
    let y = area.y;
    if area.width == 0 || x == 0 {
        return;
    }
    if effect == Effect::Wave && (tick + row) % 6 < 3 {
        for col in x..area.right() {
            let cell = buf[(col, y)].clone();
            buf[(col - 1, y)] = cell;
        }
        buf[(area.right() - 1, y)].set_symbol(" ");
    }
    if effect == Effect::Snow {
        let flake = ["˙", "°", "*", "·", " "][(tick + 5 - row % 5) % 5];
        buf[(x - 1, y)].set_symbol(flake).set_fg(Color::White);
    }
    for i in 0..area.width {
        let p = i as usize + tick + row;
        let cell = &mut buf[(x + i, y)];
        let color = match effect {
            Effect::Plain => continue,
            Effect::Rainbow => [
                Color::LightRed,
                Color::LightYellow,
                Color::LightGreen,
                Color::LightCyan,
                Color::LightBlue,
                Color::LightMagenta,
            ][p % 6],
            Effect::Wave => [Color::LightCyan, Color::Cyan, Color::LightBlue][p / 2 % 3],
            Effect::Snow => [Color::White, Color::LightCyan, Color::LightBlue][p / 3 % 3],
            Effect::Sparkle if (i as usize * 7 + tick + row) % 9 < 2 => {
                cell.modifier.insert(Modifier::BOLD);
                Color::LightYellow
            }
            Effect::Sparkle => Color::Rgb(212, 186, 241),
            Effect::Fire => [
                Color::Rgb(255, 110, 60),
                Color::Rgb(255, 160, 60),
                Color::LightYellow,
                Color::Rgb(255, 130, 65),
            ][(p + i as usize / 3) % 4],
        };
        cell.set_fg(color);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_history_preserves_effect_and_exact_message() {
        let key = [27; 32];
        for effect in Effect::ALL {
            for text in ["Chào bạn 👋🏽\nDòng hai", "\u{1e}echat-fx/1/2\nLiteral"] {
                let encrypted = crate::crypto::encrypt_text(&key, &effect.encode(text)).unwrap();
                let mut decoded = crate::crypto::decrypt_text(&key, &encrypted);
                assert_eq!(Effect::unpack(&mut decoded), effect);
                assert_eq!(decoded, text);
            }
        }
    }

    #[test]
    fn each_effect_animates_without_painting_outside_the_body_and_margin() {
        let bounds = Rect::new(0, 0, 13, 3);
        let mut original = Buffer::empty(bounds);
        original.set_string(3, 1, "Chào 好", ratatui::style::Style::default());
        let body = Rect::new(3, 1, 7, 1);
        for effect in Effect::ALL.into_iter().skip(1) {
            let mut first = original.clone();
            paint(&mut first, body, effect, 0, 0);
            let mut changed = false;
            for tick in 1..10 {
                let mut next = original.clone();
                paint(&mut next, body, effect, tick, 0);
                changed |= first != next;
                for y in 0..3 {
                    for x in 0..13 {
                        if y != 1 || !(2..10).contains(&x) {
                            assert_eq!(original[(x, y)], next[(x, y)]);
                        }
                    }
                }
            }
            assert!(changed, "{effect:?}");
        }
    }
}
