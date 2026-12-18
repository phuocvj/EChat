use ratatui::{
    layout::Rect,
    style::{Color, Modifier, Style},
    Frame,
};
use std::sync::OnceLock;
use std::time::Instant;
use unicode_width::UnicodeWidthChar;

/// Exabind / Catppuccin-inspired dark obsidian + vibrant neon-pastel palette.
pub mod palette {
    use ratatui::style::Color;

    pub const CANVAS_BG: Color = Color::Rgb(13, 16, 24);
    pub const CARD_BG: Color = Color::Rgb(26, 31, 46);
    pub const CARD_BG_ALT: Color = Color::Rgb(20, 24, 37);
    pub const SHADOW_BG: Color = Color::Rgb(7, 9, 14);
    pub const HEADER_FG: Color = Color::Rgb(14, 17, 26);

    pub const TEXT: Color = Color::Rgb(226, 232, 244);

    // Signature exabind category accents
    pub const MINT: Color = Color::Rgb(134, 239, 172); // KWin
    pub const SKY: Color = Color::Rgb(103, 212, 245); // Plasma
    pub const ROSE: Color = Color::Rgb(244, 143, 177); // Wacom Tablet
    pub const CORAL: Color = Color::Rgb(248, 113, 113); // Session Management
    pub const ORCHID: Color = Color::Rgb(232, 121, 249); // Media Controller
    pub const AQUA: Color = Color::Rgb(94, 234, 212); // Audio Volume
    pub const LAVENDER: Color = Color::Rgb(167, 139, 250); // Spectacle
    pub const PEACH: Color = Color::Rgb(251, 186, 116); // Keyboard Layout Switcher
}

/// Monotonic animation clock in seconds for smooth border/header shimmer.
pub fn anim_time() -> f32 {
    static START: OnceLock<Instant> = OnceLock::new();
    START.get_or_init(Instant::now).elapsed().as_secs_f32()
}

fn rgb_of(color: Color) -> (u8, u8, u8) {
    match color {
        Color::Rgb(r, g, b) => (r, g, b),
        _ => (134, 239, 172),
    }
}

pub fn lerp_rgb(a: Color, b: Color, t: f32) -> Color {
    let t = t.clamp(0.0, 1.0);
    let (ar, ag, ab) = rgb_of(a);
    let (br, bg, bb) = rgb_of(b);
    let mix = |x: u8, y: u8| -> u8 {
        ((x as f32) + ((y as f32) - (x as f32)) * t)
            .round()
            .clamp(0.0, 255.0) as u8
    };
    Color::Rgb(mix(ar, br), mix(ag, bg), mix(ab, bb))
}

/// Fill an area with the deep obsidian canvas background.
pub fn paint_canvas(frame: &mut Frame, area: Rect) {
    let buf = frame.buffer_mut();
    let style = Style::default().bg(palette::CANVAS_BG).fg(palette::TEXT);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol(" ").set_style(style);
            }
        }
    }
}

/// Fill an area with a solid surface background (clearing any underlying characters).
pub fn fill_surface(frame: &mut Frame, area: Rect, bg: Color) {
    let buf = frame.buffer_mut();
    let style = Style::default().bg(bg).fg(palette::TEXT);
    for y in area.y..area.bottom() {
        for x in area.x..area.right() {
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_symbol(" ").set_style(style);
            }
        }
    }
}

fn paint_drop_shadow(frame: &mut Frame, area: Rect) {
    let bounds = frame.area();
    let buf = frame.buffer_mut();
    let shadow_style = Style::default().bg(palette::SHADOW_BG);

    // Bottom shadow strip (1 row below, offset +1 right)
    if area.bottom() < bounds.bottom() {
        let sy = area.bottom();
        let x0 = (area.x + 1).min(bounds.right());
        let x1 = (area.right() + 1).min(bounds.right());
        for x in x0..x1 {
            if let Some(cell) = buf.cell_mut((x, sy)) {
                cell.set_style(shadow_style);
                cell.set_fg(Color::Rgb(42, 48, 64));
            }
        }
    }
    // Right shadow strip (1 col right, offset +1 down)
    if area.right() < bounds.right() {
        let sx = area.right();
        let y0 = (area.y + 1).min(bounds.bottom());
        let y1 = (area.bottom() + 1).min(bounds.bottom());
        for y in y0..y1 {
            if let Some(cell) = buf.cell_mut((sx, y)) {
                cell.set_style(shadow_style);
                cell.set_fg(Color::Rgb(42, 48, 64));
            }
        }
    }
}

/// Compute smooth traveling highlight color along a panel's perimeter.
fn border_wave_color(accent: Color, active: bool, pos_frac: f32, t: f32, phase_offset: f32) -> Color {
    let highlight = lerp_rgb(accent, Color::Rgb(255, 255, 255), 0.52);
    let dim = lerp_rgb(accent, palette::CARD_BG, if active { 0.34 } else { 0.56 });

    if active {
        // Primary clockwise shimmer wave + gentle secondary harmonic
        let wave_pos = (t * 0.32 + phase_offset).fract();
        let mut d = (pos_frac - wave_pos).abs();
        if d > 0.5 {
            d = 1.0 - d;
        }
        let glow = (1.0 - (d / 0.16).min(1.0)).powi(2);

        let wave2_pos = (wave_pos + 0.5).fract();
        let mut d2 = (pos_frac - wave2_pos).abs();
        if d2 > 0.5 {
            d2 = 1.0 - d2;
        }
        let subtle = (1.0 - (d2 / 0.22).min(1.0)).powi(2) * 0.45;

        let base = lerp_rgb(dim, accent, 0.55 + subtle * 0.45);
        lerp_rgb(base, highlight, glow * 0.85)
    } else {
        // Calm slow breathing glow for unfocused panels
        let breath = 0.5 + 0.5 * ((t * 1.15 + phase_offset * 6.283 + pos_frac * 3.1415).sin());
        lerp_rgb(dim, accent, 0.28 + breath * 0.36)
    }
}

/// Render an `exabind`-style dark slate card with:
/// - Solid neon-pastel animated header tab (` Title `) with gliding specular sheen
/// - Signature upper half-block (`▀`) top bar & notched pixel corner (`▜`)
/// - Crisp animated perimeter border (`│`, `─`, `└`, `┘`) with traveling glow wave
/// - Optional drop shadow for floating modals
///
/// Returns the usable inner `Rect` (1-cell inset on all 4 sides).
pub fn render_panel(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    accent: Color,
    active: bool,
    is_modal: bool,
    phase_offset: f32,
) -> Rect {
    render_panel_with_bg(
        frame,
        area,
        title,
        accent,
        palette::CARD_BG,
        active,
        is_modal,
        phase_offset,
    )
}

/// Render a recessed nested sub-box (e.g., text input fields inside modals or composer)
/// using the same `exabind` mini-header aesthetic.
pub fn render_sub_box(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    accent: Color,
    focused: bool,
    phase_offset: f32,
) -> Rect {
    render_panel_with_bg(
        frame,
        area,
        title,
        accent,
        palette::CARD_BG_ALT,
        focused,
        false,
        phase_offset,
    )
}

#[allow(clippy::too_many_arguments)]
fn render_panel_with_bg(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    accent: Color,
    surface_bg: Color,
    active: bool,
    is_modal: bool,
    phase_offset: f32,
) -> Rect {
    if area.width < 2 || area.height < 2 {
        return Rect::default();
    }

    if is_modal {
        paint_drop_shadow(frame, area);
    }
    fill_surface(frame, area, surface_bg);

    let t = anim_time();
    let w = area.width as usize;
    let h = area.height as usize;
    let perim = (2 * w + 2 * h).max(1) as f32;

    let buf = frame.buffer_mut();
    let clean_title = title.trim();
    let formatted_title = if clean_title.is_empty() {
        String::new()
    } else {
        format!(" {clean_title} ")
    };

    // Reserve at least 1 cell for the top-right `▜` corner notch
    let max_title_cols = w.saturating_sub(2);
    let mut title_cols = 0usize;
    let mut rendered_chars: Vec<(usize, char, usize)> = Vec::new();
    for ch in formatted_title.chars() {
        let cw = ch.width().unwrap_or(0);
        if cw == 0 {
            continue;
        }
        if title_cols + cw > max_title_cols {
            break;
        }
        rendered_chars.push((title_cols, ch, cw));
        title_cols += cw;
    }

    // 1. TOP ROW: Solid animated pastel header pill + `▀` bar + `▜` notched corner
    let top_y = area.y;
    let header_base = if active {
        accent
    } else {
        lerp_rgb(accent, palette::CARD_BG, 0.24)
    };
    let header_sheen = lerp_rgb(accent, Color::Rgb(255, 255, 255), 0.58);
    let shimmer_x = ((t * 0.55 + phase_offset).fract() * ((title_cols + 14) as f32)) - 7.0;

    // Fill header pill background cells first (handles wide characters cleanly)
    for col in 0..title_cols {
        let dist = ((col as f32) - shimmer_x).abs();
        let sheen = if active {
            (1.0 - (dist / 5.5).min(1.0)).powi(2) * 0.72
        } else {
            (1.0 - (dist / 7.0).min(1.0)).powi(2) * 0.22
        };
        let pill_bg = lerp_rgb(header_base, header_sheen, sheen);
        if let Some(cell) = buf.cell_mut((area.x + col as u16, top_y)) {
            cell.set_symbol(" ").set_style(
                Style::default()
                    .fg(palette::HEADER_FG)
                    .bg(pill_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }
    for (col, ch, _cw) in rendered_chars {
        let dist = ((col as f32) - shimmer_x).abs();
        let sheen = if active {
            (1.0 - (dist / 5.5).min(1.0)).powi(2) * 0.72
        } else {
            (1.0 - (dist / 7.0).min(1.0)).powi(2) * 0.22
        };
        let pill_bg = lerp_rgb(header_base, header_sheen, sheen);
        if let Some(cell) = buf.cell_mut((area.x + col as u16, top_y)) {
            let mut s = [0u8; 4];
            cell.set_symbol(ch.encode_utf8(&mut s)).set_style(
                Style::default()
                    .fg(palette::HEADER_FG)
                    .bg(pill_bg)
                    .add_modifier(Modifier::BOLD),
            );
        }
    }

    // Remaining top bar cells: thick upper half-block `▀`
    for col in title_cols..w.saturating_sub(1) {
        let frac = (col as f32) / perim;
        let fg = border_wave_color(accent, active, frac, t, phase_offset);
        if let Some(cell) = buf.cell_mut((area.x + col as u16, top_y)) {
            cell.set_symbol("▀")
                .set_style(Style::default().fg(fg).bg(surface_bg));
        }
    }

    // Signature exabind top-right pixel corner `▜`
    if w >= 2 {
        let col = w - 1;
        let frac = (col as f32) / perim;
        let fg = border_wave_color(accent, active, frac, t, phase_offset);
        if let Some(cell) = buf.cell_mut((area.x + col as u16, top_y)) {
            cell.set_symbol("▜")
                .set_style(Style::default().fg(fg).bg(surface_bg));
        }
    }

    // 2. RIGHT EDGE (`y = top + 1 .. bottom - 1`)
    let right_x = area.right() - 1;
    for dy in 1..h.saturating_sub(1) {
        let frac = ((w + dy) as f32) / perim;
        let fg = border_wave_color(accent, active, frac, t, phase_offset);
        if let Some(cell) = buf.cell_mut((right_x, area.y + dy as u16)) {
            cell.set_symbol("│")
                .set_style(Style::default().fg(fg).bg(surface_bg));
        }
    }

    // 3. BOTTOM EDGE (`x = right - 1 ..= left`, clockwise)
    let bottom_y = area.bottom() - 1;
    for dx in 0..w {
        let rev_step = w - 1 - dx;
        let frac = ((w + h + rev_step) as f32) / perim;
        let fg = border_wave_color(accent, active, frac, t, phase_offset);
        let sym = if dx == 0 {
            "└"
        } else if dx + 1 == w {
            "┘"
        } else {
            "─"
        };
        if let Some(cell) = buf.cell_mut((area.x + dx as u16, bottom_y)) {
            cell.set_symbol(sym)
                .set_style(Style::default().fg(fg).bg(surface_bg));
        }
    }

    // 4. LEFT EDGE (`y = bottom - 2 ..= top + 1`, clockwise)
    for dy in 1..h.saturating_sub(1) {
        let rev_step = h - 1 - dy;
        let frac = ((2 * w + h + rev_step) as f32) / perim;
        let fg = border_wave_color(accent, active, frac, t, phase_offset);
        if let Some(cell) = buf.cell_mut((area.x, area.y + dy as u16)) {
            cell.set_symbol("│")
                .set_style(Style::default().fg(fg).bg(surface_bg));
        }
    }

    Rect {
        x: area.x + 1,
        y: area.y + 1,
        width: area.width.saturating_sub(2),
        height: area.height.saturating_sub(2),
    }
}
