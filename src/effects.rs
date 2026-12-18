use ratatui::{
    buffer::Buffer,
    layout::Rect,
    style::{Color, Modifier},
};
use std::sync::OnceLock;
use std::time::Instant;
use tachyonfx::{
    fx,
    pattern::{CheckerboardPattern, DiagonalPattern, RadialPattern, SweepPattern},
    ColorSpace, Duration, Effect as FxEffect, Interpolation,
};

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

/// 50ms per tick (20 FPS) aligned with the main UI loop for fluid tachyonfx animations.
const STEP_MS: u64 = 50;
/// Subtle phase stagger between consecutive message rows so lines ripple organically.
const ROW_STAGGER_MS: u64 = 160;

pub fn phase() -> usize {
    static START: OnceLock<Instant> = OnceLock::new();
    (START.get_or_init(Instant::now).elapsed().as_millis() / STEP_MS as u128) as usize
}

/// Helper that pairs a forward tachyonfx effect with its reversed twin in an `fx::sequence`,
/// giving a seamless ping-pong wave that works accurately at any arbitrary elapsed timestamp.
fn ping_pong_pair(forward: FxEffect) -> FxEffect {
    let backward = forward.clone().reversed();
    fx::sequence(&[forward, backward])
}

/// Builds a `tachyonfx` combination effect (`fx::parallel` + `fx::sequence` + spatial patterns)
/// together with its exact seamless loop duration in milliseconds.
fn build_combination_fx(effect: Effect, width: u16, row: usize) -> Option<(FxEffect, u64)> {
    let span = width.clamp(4, 18);
    let wide_span = width.clamp(6, 28);

    match effect {
        Effect::Plain => None,

        // 1. Cầu vồng — Prismatic Rainbow Spectrum:
        //    Parallel combination of:
        //    - Vivid rose-coral base canvas
        //    - Frozen spatial SweepPattern hue prism so every column shows a rainbow immediately
        //    - Continuous 360° HSL hue flow across the entire line
        //    - Breathing RadialPattern iridescent prism sheen pulsing from center outward
        Effect::Rainbow => {
            const CYCLE_MS: u64 = 2400;
            let base = fx::paint_fg(Color::Rgb(255, 114, 152), CYCLE_MS as u32);
            let spatial_prism = fx::freeze_at(
                0.5,
                true,
                fx::hsl_shift_fg([260.0, 0.0, 0.0], 1000)
                    .with_pattern(SweepPattern::left_to_right(wide_span)),
            );
            let hue_flow = fx::sequence(&[
                fx::hsl_shift_fg([180.0, 0.0, 0.0], (1200, Interpolation::Linear)),
                fx::hsl_shift_fg([180.0, 0.0, 0.0], (1200, Interpolation::Linear)),
            ]);
            let sheen = ping_pong_pair(
                fx::hsl_shift_fg([20.0, 8.0, 12.0], (1200, Interpolation::SineInOut))
                    .with_pattern(RadialPattern::center().with_transition_width(3.0)),
            );
            Some((
                fx::parallel(&[base, spatial_prism, hue_flow, sheen]),
                CYCLE_MS,
            ))
        }

        // 2. Gợn sóng — Bioluminescent Ocean Ripple:
        //    Parallel combination of:
        //    - Luminous azure base
        //    - 3-stage left-to-right HSL tide sweep (azure -> seafoam -> cobalt -> azure)
        //    - Counter-flowing right-to-left aqua foam crest creating wave interference
        Effect::Wave => {
            const CYCLE_MS: u64 = 2400;
            let azure = Color::Rgb(78, 174, 250);
            let seafoam = Color::Rgb(118, 246, 238);
            let cobalt = Color::Rgb(92, 138, 255);
            let foam = Color::Rgb(218, 252, 255);

            let base = fx::paint_fg(azure, CYCLE_MS as u32);
            let primary_tide = fx::sequence(&[
                fx::fade_to_fg(seafoam, (800, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Hsl)
                    .with_pattern(SweepPattern::left_to_right(span)),
                fx::fade_to_fg(cobalt, (800, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Hsl)
                    .with_pattern(SweepPattern::left_to_right(span)),
                fx::fade_to_fg(azure, (800, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Hsl)
                    .with_pattern(SweepPattern::left_to_right(span)),
            ]);
            let foam_crest = ping_pong_pair(fx::remap_alpha(
                0.0,
                0.55,
                fx::fade_to_fg(foam, (1200, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(SweepPattern::right_to_left(span.min(8))),
            ));
            Some((fx::parallel(&[base, primary_tide, foam_crest]), CYCLE_MS))
        }

        // 3. Tuyết rơi — Crystalline Frost & Drifting Snowflakes:
        //    Color-only shader inside body (preserves every text glyph) combining:
        //    - Glacier ice-blue base
        //    - Alternating diagonal frost gusts (DiagonalPattern)
        //    - Checkerboard crystalline ice-glint shimmer (CheckerboardPattern)
        Effect::Snow => {
            const CYCLE_MS: u64 = 2700;
            let glacier = Color::Rgb(152, 206, 248);
            let snow_white = Color::Rgb(244, 251, 255);
            let periwinkle = Color::Rgb(126, 178, 244);

            let base = fx::paint_fg(glacier, CYCLE_MS as u32);
            let frost_gust = fx::sequence(&[
                fx::fade_to_fg(snow_white, (900, Interpolation::QuadOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(DiagonalPattern::top_left_to_bottom_right()),
                fx::fade_to_fg(periwinkle, (900, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Hsl)
                    .with_pattern(DiagonalPattern::top_right_to_bottom_left()),
                fx::fade_to_fg(glacier, (900, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(DiagonalPattern::top_left_to_bottom_right()),
            ]);
            let crystal_pulse = ping_pong_pair(fx::remap_alpha(
                0.0,
                0.68,
                fx::fade_to_fg(Color::Rgb(255, 255, 255), (675, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(CheckerboardPattern::new(2, 1.4)),
            ));
            let crystal_shimmer = fx::sequence(&[crystal_pulse.clone(), crystal_pulse]);
            Some((
                fx::parallel(&[base, frost_gust, crystal_shimmer]),
                CYCLE_MS,
            ))
        }

        // 4. Lấp lánh — Starlight Orchid & Golden Glints:
        //    Parallel combination of:
        //    - Starlight orchid base
        //    - Sequential rose -> radial champagne-gold -> orchid celestial glow
        //    - Alternating CheckerboardPattern diamond shimmer
        //    - Custom effect_fn starlight glints adding crisp BOLD on peak twinkling glyphs
        Effect::Sparkle => {
            const CYCLE_MS: u64 = 2100;
            let orchid = Color::Rgb(204, 166, 247);
            let rose = Color::Rgb(242, 178, 236);
            let champagne = Color::Rgb(255, 234, 166);
            let starlight = Color::Rgb(255, 250, 214);

            let base = fx::paint_fg(orchid, CYCLE_MS as u32);
            let celestial_glow = fx::sequence(&[
                fx::fade_to_fg(rose, (700, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Hsl)
                    .with_pattern(SweepPattern::left_to_right(span.min(10))),
                fx::fade_to_fg(champagne, (700, Interpolation::CircInOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(RadialPattern::center().with_transition_width(2.5)),
                fx::fade_to_fg(orchid, (700, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Hsl)
                    .with_pattern(SweepPattern::right_to_left(span.min(10))),
            ]);
            let diamond_beat = ping_pong_pair(fx::remap_alpha(
                0.0,
                0.65,
                fx::fade_to_fg(starlight, (525, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(CheckerboardPattern::new(1, 0.9)),
            ));
            let diamond_shimmer = fx::sequence(&[diamond_beat.clone(), diamond_beat]);
            let star_glints = fx::effect_fn(
                row,
                (CYCLE_MS as u32, Interpolation::Linear),
                move |row_seed, ctx, cells| {
                    let step = (ctx.alpha() * 21.0) as usize;
                    for (pos, cell) in cells {
                        if cell.symbol().trim().is_empty() {
                            continue;
                        }
                        let hash = pos
                            .x
                            .wrapping_mul(13)
                            .wrapping_add((*row_seed as u16).wrapping_mul(7))
                            .wrapping_add((step as u16).wrapping_mul(5));
                        if hash % 11 == 0 {
                            cell.set_fg(starlight);
                            cell.modifier.insert(Modifier::BOLD);
                        }
                    }
                },
            );
            Some((
                fx::parallel(&[base, celestial_glow, diamond_shimmer, star_glints]),
                CYCLE_MS,
            ))
        }

        // 5. Lửa hồng — Molten Ember & Dancing Flame:
        //    Inspired by tachyonfx's signature fire combination:
        //    - Deep ember crimson base
        //    - Sequential flame tongues sweeping crimson -> tangerine -> solar gold -> ember
        //    - Fast CheckerboardPattern HSL flicker simulating crackling sparks
        //    - Custom effect_fn white-hot incandescent flame tips with BOLD glow
        Effect::Fire => {
            const CYCLE_MS: u64 = 1800;
            let ember = Color::Rgb(236, 74, 46);
            let tangerine = Color::Rgb(255, 138, 40);
            let solar_gold = Color::Rgb(255, 216, 84);
            let white_hot = Color::Rgb(255, 244, 174);

            let base = fx::paint_fg(ember, CYCLE_MS as u32);
            let flame_surge = fx::sequence(&[
                fx::fade_to_fg(tangerine, (600, Interpolation::QuadOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(SweepPattern::left_to_right(span.min(8))),
                fx::fade_to_fg(solar_gold, (600, Interpolation::SineInOut))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(SweepPattern::left_to_right(span.min(6))),
                fx::fade_to_fg(ember, (600, Interpolation::QuadIn))
                    .with_color_space(ColorSpace::Rgb)
                    .with_pattern(SweepPattern::left_to_right(span.min(8))),
            ]);
            let crackle_beat = ping_pong_pair(
                fx::hsl_shift_fg([18.0, 10.0, 14.0], (450, Interpolation::CircInOut))
                    .with_pattern(CheckerboardPattern::new(1, 1.0)),
            );
            let ember_crackle = fx::sequence(&[crackle_beat.clone(), crackle_beat]);
            let flame_tips = fx::effect_fn(
                row,
                (CYCLE_MS as u32, Interpolation::Linear),
                move |row_seed, ctx, cells| {
                    let phase_idx = (ctx.alpha() * 18.0) as usize;
                    for (pos, cell) in cells {
                        if cell.symbol().trim().is_empty() {
                            continue;
                        }
                        let flame = pos
                            .x
                            .wrapping_mul(5)
                            .wrapping_add((*row_seed as u16).wrapping_mul(3))
                            .wrapping_add((phase_idx as u16).wrapping_mul(4));
                        if flame % 9 == 0 {
                            cell.set_fg(white_hot);
                            cell.modifier.insert(Modifier::BOLD);
                        }
                    }
                },
            );
            Some((
                fx::parallel(&[base, flame_surge, ember_crackle, flame_tips]),
                CYCLE_MS,
            ))
        }
    }
}

// Each body line has one spare cell to its left. Move the rendered cells
// together so combining marks and wide glyphs keep their terminal widths.
pub fn paint(buf: &mut Buffer, area: Rect, effect: Effect, tick: usize, row: usize) {
    let x = area.x;
    let y = area.y;
    if area.width == 0 || x == 0 || effect == Effect::Plain {
        return;
    }

    let mut target = area;
    if effect == Effect::Wave && (tick + row) % 10 < 5 {
        for col in x..area.right() {
            let cell = buf[(col, y)].clone();
            buf[(col - 1, y)] = cell;
        }
        buf[(area.right() - 1, y)].set_symbol(" ");
        target = Rect::new(x - 1, y, area.width, area.height);
    }

    if effect == Effect::Snow {
        let flake = ["˙", "°", "*", "·", " "][(tick / 2 + 5 - row % 5) % 5];
        let flake_color = [
            Color::Rgb(245, 252, 255),
            Color::Rgb(196, 232, 255),
            Color::Rgb(164, 214, 252),
        ][(tick / 3 + row) % 3];
        buf[(x - 1, y)].set_symbol(flake).set_fg(flake_color);
    }

    if let Some((mut fx_shader, cycle_ms)) = build_combination_fx(effect, target.width, row) {
        let elapsed_ms = ((tick as u64)
            .wrapping_mul(STEP_MS)
            .wrapping_add((row as u64).wrapping_mul(ROW_STAGGER_MS)))
            % cycle_ms;
        fx_shader.process(Duration::from_millis(elapsed_ms as u32), buf, target);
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

    #[test]
    fn combination_effects_loop_seamlessly_and_preserve_text() {
        let bounds = Rect::new(0, 0, 24, 1);
        let mut original = Buffer::empty(bounds);
        original.set_string(2, 0, "EChat tachyonfx ✨", ratatui::style::Style::default());
        let body = Rect::new(2, 0, 18, 1);

        for effect in Effect::ALL.into_iter().skip(1) {
            let mut at_start = original.clone();
            let mut at_mid = original.clone();
            paint(&mut at_start, body, effect, 0, 1);
            paint(&mut at_mid, body, effect, 12, 1);
            assert_ne!(at_start, at_mid, "{effect:?} should visibly evolve");

            // Every non-Wave effect preserves cell symbols verbatim across the body
            if effect != Effect::Wave {
                for x in body.x..body.right() {
                    assert_eq!(at_mid[(x, 0)].symbol(), original[(x, 0)].symbol());
                }
            }
        }
    }
}
