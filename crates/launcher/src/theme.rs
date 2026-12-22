//! Colours, fonts and spacing. Dark like a rack in a rehearsal room, with the colours of patch
//! cables on top.

use eframe::egui::{
    self, Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, FontTweak,
    Margin, Stroke, TextStyle, Theme, vec2,
};
use std::sync::Arc;

const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

pub const BACKGROUND: Color32 = rgb(0x12151a);
pub const PANEL: Color32 = rgb(0x1b2027);
pub const RAISED: Color32 = rgb(0x262c37);
pub const HOVER: Color32 = rgb(0x303846);
pub const LINE: Color32 = rgb(0x363e4c);
/// Of things that can be clicked or filled in; three times as bright as what is behind them.
pub const EDGE: Color32 = rgb(0x6b7588);
pub const TEXT: Color32 = rgb(0xf1eee7);
pub const MUTED: Color32 = rgb(0xaab1be);

pub const ACCENT: Color32 = rgb(0xffb14a);
/// Text on the accent and on the other cable colours.
pub const ON_ACCENT: Color32 = rgb(0x1c1405);
pub const GOOD: Color32 = rgb(0x63d6b0);
pub const BAD: Color32 = rgb(0xff8272);
pub const INFO: Color32 = rgb(0x7cbcff);

/// Every mod gets one of these, always the same.
pub const CABLES: [Color32; 6] = [ACCENT, GOOD, BAD, INFO, rgb(0xc3a6ff), rgb(0xd2e36a)];

pub const CORNER: CornerRadius = CornerRadius::same(8);
pub const CARD_CORNER: CornerRadius = CornerRadius::same(12);

/// `Stroke::new` accepts anything that becomes a number, which leaves literals without a type.
pub const fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke { width, color }
}

/// For rows of text and badges, which need not be as high as something to click on.
pub fn compact(ui: &mut egui::Ui) {
    ui.spacing_mut().interact_size.y = 18.0;
}

pub fn cable(id: &str) -> Color32 {
    let sum = id.bytes().fold(7usize, |sum, byte| {
        sum.wrapping_mul(31).wrapping_add(byte.into())
    });
    CABLES[sum % CABLES.len()]
}

/// Titles and buttons.
pub fn strong() -> FontFamily {
    FontFamily::Name("strong".into())
}

pub fn title(size: f32) -> FontId {
    FontId::new(size, strong())
}

pub fn body(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn apply(context: &Context) {
    context.set_fonts(fonts());
    context.set_theme(Theme::Dark);
    context.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Small, body(13.0)),
            (TextStyle::Body, body(15.0)),
            (TextStyle::Button, body(15.0)),
            (TextStyle::Heading, title(20.0)),
            (TextStyle::Monospace, FontId::monospace(13.5)),
        ]
        .into();
        style.spacing.item_spacing = vec2(8.0, 8.0);
        style.spacing.button_padding = vec2(12.0, 7.0);
        style.spacing.interact_size.y = 34.0;
        style.spacing.menu_margin = Margin::same(8);
        style.spacing.window_margin = Margin::same(20);
        style.spacing.scroll = egui::style::ScrollStyle::solid();
        style.spacing.scroll.bar_width = 8.0;
        style.spacing.combo_height = 320.0;
        style.interaction.selectable_labels = true;
        style.url_in_tooltip = true;
        // Tests compare pictures, and nothing here is explained by a movement.
        style.animation_time = 0.08;

        let visuals = &mut style.visuals;
        visuals.panel_fill = BACKGROUND;
        visuals.window_fill = PANEL;
        visuals.window_stroke = stroke(1.0, LINE);
        visuals.window_corner_radius = CARD_CORNER;
        visuals.menu_corner_radius = CORNER;
        visuals.extreme_bg_color = rgb(0x0e1115);
        visuals.text_edit_bg_color = Some(rgb(0x0e1115));
        visuals.code_bg_color = RAISED;
        visuals.faint_bg_color = PANEL;
        visuals.hyperlink_color = INFO;
        visuals.warn_fg_color = ACCENT;
        visuals.error_fg_color = BAD;
        visuals.weak_text_color = Some(MUTED);
        // Also the colour of the frame around what has the keyboard.
        visuals.selection.bg_fill = rgb(0x31537a);
        visuals.selection.stroke = stroke(1.5, INFO);

        let widgets = &mut visuals.widgets;
        widgets.noninteractive.bg_stroke = stroke(1.0, LINE);
        widgets.noninteractive.fg_stroke = stroke(1.0, TEXT);
        for (state, fill, edge) in [
            (&mut widgets.inactive, RAISED, EDGE),
            (&mut widgets.hovered, HOVER, TEXT),
            (&mut widgets.active, HOVER, INFO),
            (&mut widgets.open, HOVER, EDGE),
        ] {
            state.bg_fill = fill;
            state.weak_bg_fill = fill;
            state.bg_stroke = stroke(1.0, edge);
            state.fg_stroke = stroke(1.2, TEXT);
            state.corner_radius = CORNER;
            state.expansion = 0.0;
        }
    });
}

/// Uses fonts that come with Windows and brings none: Bahnschrift for titles, Segoe UI for text.
/// Where they are missing, egui's own fonts are used.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let fallback = fonts.families[&FontFamily::Proportional].clone();
    fonts.families.insert(strong(), fallback);
    let folder = std::env::var_os("WINDIR")
        .map(std::path::PathBuf::from)
        .unwrap_or_default();
    let folder = folder.join("Fonts");
    // The last number moves a font down, so that all stand on the same line.
    for (file, family, position, y_offset_factor) in [
        ("segoeui.ttf", FontFamily::Proportional, 0, 0.0),
        ("bahnschrift.ttf", strong(), 0, 0.12),
        // For what Bahnschrift does not have, such as Greek accents.
        ("segoeui.ttf", strong(), 1, 0.0),
        ("consola.ttf", FontFamily::Monospace, 0, 0.16),
    ] {
        let Ok(content) = std::fs::read(folder.join(file)) else {
            continue;
        };
        let tweak = FontTweak {
            y_offset_factor,
            ..FontTweak::default()
        };
        let data = FontData::from_owned(content).tweak(tweak);
        fonts.font_data.insert(file.to_owned(), Arc::new(data));
        let list = fonts.families.entry(family).or_default();
        list.insert(position.min(list.len()), file.to_owned());
    }
    fonts
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Contrast as WCAG defines it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |color: Color32| {
            let [r, g, b, _] = egui::Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (a, b) = (light(a), light(b));
        a.max(b) / a.min(b)
    }

    #[test]
    fn everything_can_be_read() {
        for behind in [BACKGROUND, PANEL, RAISED] {
            for text in [TEXT, MUTED, ACCENT, GOOD, BAD, INFO] {
                assert!(contrast(text, behind) >= 4.5, "{text:?} on {behind:?}");
            }
        }
        for cable in CABLES {
            assert!(contrast(ON_ACCENT, cable) >= 4.5, "{cable:?}");
        }
        assert!(contrast(EDGE, PANEL) >= 3.0);
    }
}
