//! The building blocks of all screens. Everything that can be clicked can also be reached with the
//! keyboard or a controller and says what it is to screen readers.

use crate::focus;
use crate::icons::Icon;
use crate::theme;
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, FontId, Frame, Layout, Margin, Rect, Response,
    RichText, ScrollArea, Sense, Stroke, StrokeKind, TextEdit, TextWrapMode, TextureHandle, Ui,
    Vec2, Widget, WidgetInfo, WidgetText, WidgetType, vec2,
};
use patchbay_core::diagnostic::{Diagnostic, Severity};
use patchbay_core::manifest::Side;
use patchbay_core::registry::{Compatibility, Trust};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Look {
    Primary,
    Plain,
    Quiet,
    Danger,
}

#[must_use]
pub struct Button<'a> {
    text: &'a str,
    /// What screen readers say, if the text alone is not enough.
    name: Option<&'a str>,
    icon: Option<Icon>,
    look: Look,
    height: f32,
    is_wide: bool,
    is_entry: bool,
}

impl<'a> Button<'a> {
    pub fn new(text: &'a str) -> Self {
        Self {
            text,
            name: None,
            icon: None,
            look: Look::Plain,
            height: 34.0,
            is_wide: false,
            is_entry: false,
        }
    }

    pub fn name(self, name: &'a str) -> Self {
        Self {
            name: Some(name),
            ..self
        }
    }

    pub fn icon(self, icon: Icon) -> Self {
        Self {
            icon: Some(icon),
            ..self
        }
    }

    /// The one thing most people come to this place for.
    pub fn primary(self) -> Self {
        Self {
            look: Look::Primary,
            ..self
        }
    }

    pub fn danger(self) -> Self {
        Self {
            look: Look::Danger,
            ..self
        }
    }

    /// Without a frame, for things on the side.
    pub fn quiet(self) -> Self {
        Self {
            look: Look::Quiet,
            ..self
        }
    }

    pub fn big(self) -> Self {
        Self {
            height: 54.0,
            ..self
        }
    }

    pub fn small(self) -> Self {
        Self {
            height: 28.0,
            ..self
        }
    }

    /// As wide as the place it is in.
    pub fn wide(self) -> Self {
        Self {
            is_wide: true,
            ..self
        }
    }

    /// One of a list, all starting at the same line.
    pub fn entry(self) -> Self {
        Self {
            height: 32.0,
            is_entry: true,
            ..self.quiet().wide()
        }
    }
}

impl Widget for Button<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        let is_big = self.height > 40.0;
        let font = theme::title(if is_big { 21.0 } else { 15.0 });
        let icon_size = if is_big { 22.0 } else { 17.0 };
        let text = ui
            .painter()
            .layout_no_wrap(self.text.to_owned(), font, Color32::PLACEHOLDER);
        let mut width = text.size().x;
        if self.icon.is_some() {
            width += icon_size + if self.text.is_empty() { 0.0 } else { 8.0 };
        }
        let padding = match (is_big, self.text.is_empty()) {
            (true, _) => 26.0,
            (false, true) => (self.height - icon_size) / 2.0,
            (false, false) => 13.0,
        };
        let mut size = vec2(width + 2.0 * padding, self.height);
        if self.is_wide {
            size.x = size.x.max(ui.available_width());
        }
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        let name = self.name.unwrap_or(self.text);
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
        if !ui.is_rect_visible(rect) {
            focus::follow(&response);
            return response;
        }
        let is_hot = response.hovered() || response.has_focus();
        let (fill, edge, color) = match self.look {
            Look::Quiet if self.is_entry && !is_hot => {
                (Color32::TRANSPARENT, Color32::TRANSPARENT, theme::TEXT)
            }
            Look::Primary if is_hot => {
                let bright = theme::ACCENT.lerp_to_gamma(Color32::WHITE, 0.25);
                (bright, bright, theme::ON_ACCENT)
            }
            Look::Primary => (theme::ACCENT, theme::ACCENT, theme::ON_ACCENT),
            Look::Plain if is_hot => (theme::HOVER, theme::TEXT, theme::TEXT),
            Look::Plain => (theme::RAISED, theme::EDGE, theme::TEXT),
            Look::Quiet if is_hot => (theme::HOVER, theme::HOVER, theme::TEXT),
            Look::Quiet => (Color32::TRANSPARENT, Color32::TRANSPARENT, theme::MUTED),
            Look::Danger if is_hot => (theme::BAD, theme::BAD, theme::ON_ACCENT),
            Look::Danger => (theme::RAISED, theme::BAD, theme::BAD),
        };
        let painter = ui.painter();
        painter.rect(
            rect,
            theme::CORNER,
            fill,
            theme::stroke(1.0, edge),
            StrokeKind::Inside,
        );
        focus_ring(ui, rect, theme::CORNER, &response);
        let mut left = rect.center().x - width / 2.0;
        if self.is_entry {
            left = rect.left() + 10.0;
        }
        if let Some(icon) = self.icon {
            let middle = egui::pos2(left + icon_size / 2.0, rect.center().y);
            icon.paint(
                painter,
                Rect::from_center_size(middle, Vec2::splat(icon_size)),
                color,
            );
            left += icon_size + 8.0;
        }
        let top = rect.center().y - text.size().y / 2.0;
        painter.galley(egui::pos2(left, top), text, color);
        response
    }
}

/// A button that only has an icon. The name is for the tooltip and for screen readers.
pub fn icon_button(ui: &mut Ui, icon: Icon, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(34.0, 34.0), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, ui.is_enabled(), name));
    let is_hot = response.hovered() || response.has_focus();
    if is_hot {
        ui.painter().rect_filled(rect, theme::CORNER, theme::HOVER);
    }
    focus_ring(ui, rect, theme::CORNER, &response);
    let color = if is_hot { theme::TEXT } else { theme::MUTED };
    icon.paint(
        ui.painter(),
        Rect::from_center_size(rect.center(), Vec2::splat(19.0)),
        color,
    );
    response.on_hover_text(name).on_disabled_hover_text(name)
}

pub fn focus_ring(ui: &Ui, rect: Rect, corner: CornerRadius, response: &Response) {
    if response.gained_focus() {
        ui.scroll_to_rect(rect.expand(6.0), None);
    }
    if response.has_focus() {
        let stroke = theme::stroke(2.0, theme::INFO);
        ui.painter()
            .rect_stroke(rect.expand(2.0), corner, stroke, StrokeKind::Outside);
    }
}

pub fn toggle(ui: &mut Ui, is_on: bool, name: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(42.0, 24.0), Sense::click());
    response
        .widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, ui.is_enabled(), is_on, name));
    let corner = CornerRadius::same(12);
    let (fill, edge, knob) = if is_on {
        (theme::GOOD, theme::GOOD, theme::ON_ACCENT)
    } else {
        (theme::BACKGROUND, theme::EDGE, theme::MUTED)
    };
    let edge = if response.hovered() {
        theme::TEXT
    } else {
        edge
    };
    ui.painter().rect(
        rect,
        corner,
        fill,
        theme::stroke(1.5, edge),
        StrokeKind::Inside,
    );
    focus_ring(ui, rect, corner, &response);
    let x = if is_on {
        rect.right() - 12.0
    } else {
        rect.left() + 12.0
    };
    ui.painter()
        .circle_filled(egui::pos2(x, rect.center().y), 7.0, knob);
    response
}

/// Something to type in, on one line unless `make` says otherwise.
pub fn field(
    ui: &mut Ui,
    text: &mut String,
    make: impl for<'t> FnOnce(TextEdit<'t>) -> TextEdit<'t>,
) -> Response {
    let edit = TextEdit::singleline(text).margin(Margin::symmetric(10, 8));
    let response = ui.add(make(edit));
    focus::is_field(&response, text);
    response
}

/// A list to choose one thing from.
pub fn choices(ui: &mut Ui, name: &str, width: f32, chosen: &str, add: impl FnOnce(&mut Ui)) {
    let list = egui::ComboBox::from_id_salt(name)
        .width(width)
        .selected_text(chosen)
        .show_ui(ui, add);
    focus::follow(&list.response);
}

/// An entry of a list or a menu. It closes the menu, also if there is no mouse.
pub fn choice(ui: &mut Ui, is_chosen: bool, text: &str) -> bool {
    let response = ui.selectable_label(is_chosen, text);
    focus::follow(&response);
    if response.clicked() {
        ui.close();
    }
    response.clicked()
}

/// One of several pages of the same thing.
pub fn tab(ui: &mut Ui, icon: Icon, text: &str, is_chosen: bool) -> Response {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), theme::title(16.0), Color32::PLACEHOLDER);
    let size = vec2(galley.size().x + 48.0, 36.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(
            WidgetType::SelectableLabel,
            ui.is_enabled(),
            is_chosen,
            text,
        )
    });
    let is_hot = response.hovered() || response.has_focus();
    let color = if is_chosen || is_hot {
        theme::TEXT
    } else {
        theme::MUTED
    };
    if is_chosen || is_hot {
        let fill = if is_chosen {
            theme::RAISED
        } else {
            theme::HOVER.gamma_multiply(0.5)
        };
        ui.painter().rect_filled(rect, theme::CORNER, fill);
    }
    focus_ring(ui, rect, theme::CORNER, &response);
    let middle = egui::pos2(rect.left() + 21.0, rect.center().y);
    let place = Rect::from_center_size(middle, Vec2::splat(17.0));
    let mark = if is_chosen { theme::ACCENT } else { color };
    icon.paint(ui.painter(), place, mark);
    let corner = egui::pos2(rect.left() + 36.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(corner, galley, color);
    if is_chosen {
        let line = rect.with_min_y(rect.bottom() - 3.0).shrink2(vec2(8.0, 0.0));
        ui.painter()
            .rect_filled(line, CornerRadius::same(2), theme::ACCENT);
    }
    response
}

/// A filter that is on or off.
pub fn chip(ui: &mut Ui, text: &str, is_on: bool) -> Response {
    let font = theme::body(14.0);
    let text_color = if is_on { theme::ON_ACCENT } else { theme::TEXT };
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), font, text_color);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 22.0, 28.0), Sense::click());
    response.widget_info(|| {
        WidgetInfo::selected(WidgetType::SelectableLabel, ui.is_enabled(), is_on, text)
    });
    let corner = CornerRadius::same(14);
    let edge = if response.hovered() {
        theme::TEXT
    } else {
        theme::EDGE
    };
    let (fill, edge) = if is_on {
        (theme::ACCENT, theme::ACCENT)
    } else {
        (theme::PANEL, edge)
    };
    ui.painter().rect(
        rect,
        corner,
        fill,
        theme::stroke(1.0, edge),
        StrokeKind::Inside,
    );
    focus_ring(ui, rect, corner, &response);
    ui.painter()
        .galley(rect.center() - galley.size() / 2.0, galley, text_color);
    response
}

/// A small label with a meaning, explained when the mouse rests on it.
pub fn badge(ui: &mut Ui, icon: Icon, text: &str, color: Color32, explanation: &str) -> Response {
    let galley = ui
        .painter()
        .layout_no_wrap(text.to_owned(), theme::body(13.0), color);
    let (rect, response) =
        ui.allocate_exact_size(vec2(galley.size().x + 31.0, 24.0), Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, text));
    let fill = theme::BACKGROUND.lerp_to_gamma(color, 0.13);
    ui.painter().rect_filled(rect, CornerRadius::same(6), fill);
    let middle = egui::pos2(rect.left() + 14.0, rect.center().y);
    icon.paint(
        ui.painter(),
        Rect::from_center_size(middle, Vec2::splat(14.0)),
        color,
    );
    let corner = egui::pos2(rect.left() + 24.0, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(corner, galley, color);
    response.on_hover_text(explanation)
}

pub fn trust_badge(ui: &mut Ui, trust: Trust) {
    match trust {
        Trust::Reviewed => badge(
            ui,
            Icon::Person,
            "Reviewed",
            theme::GOOD,
            "A person has read the code of this version. That finds a lot, but it is no guarantee.",
        ),
        Trust::Checked => badge(
            ui,
            Icon::Check,
            "Checked",
            theme::INFO,
            "Only automatic checks looked at this version, no person. They keep it inside the game, \
             but cannot say whether it is any good.",
        ),
        Trust::Local => badge(
            ui,
            Icon::Folder,
            "Local",
            theme::MUTED,
            "This mod comes from your computer. Patchbay checks it automatically, but nobody has \
             read it.",
        ),
    };
}

/// Where a mod connects to. It is no warning, but nobody should have to look for it.
pub fn internet_line(ui: &mut Ui, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 7.0;
        let (rect, _) = ui.allocate_exact_size(vec2(16.0, 18.0), Sense::hover());
        Icon::Globe.paint(ui.painter(), rect.shrink(1.0), theme::INFO);
        ui.add(egui::Label::new(RichText::new(text).font(theme::body(14.0))).wrap());
    });
}

/// The same as [`side_badge`] where there is no room for the words.
pub fn side_mark(ui: &mut Ui, side: Side) {
    let (icon, color) = match side {
        Side::Lobby => (Icon::People, theme::ACCENT),
        Side::Client => (Icon::Person, theme::MUTED),
    };
    let (rect, response) = ui.allocate_exact_size(vec2(16.0, 24.0), Sense::hover());
    let place = Rect::from_center_size(rect.center(), Vec2::splat(16.0));
    icon.paint(ui.painter(), place, color);
    response.widget_info(|| WidgetInfo::labeled(WidgetType::Label, true, side.description()));
    response.on_hover_text(side.description());
}

pub fn side_badge(ui: &mut Ui, side: Side) {
    let (icon, color, explanation) = match side {
        Side::Client => (
            Icon::Person,
            theme::MUTED,
            "It changes only what you see and hear. It works in every party, whoever else is there.",
        ),
        Side::Lobby => (
            Icon::People,
            theme::ACCENT,
            "It changes what is played. In a party it is switched off unless everybody has the \
             same version.",
        ),
    };
    badge(ui, icon, side.description(), color, explanation);
}

/// `None` if nobody has tried this version with the installed game.
pub fn compatibility_badge(ui: &mut Ui, compatibility: Option<&Compatibility>) {
    match compatibility {
        Some(Compatibility::Works) => badge(
            ui,
            Icon::Check,
            "Fits your game",
            theme::GOOD,
            "Everything the mod uses exists in your version of the game.",
        ),
        Some(Compatibility::Broken { reason }) => badge(
            ui,
            Icon::Warning,
            "Broken by a game update",
            theme::BAD,
            &format!("It does not work with your version of the game: {reason}"),
        ),
        None => badge(
            ui,
            Icon::Info,
            "Not checked with your game",
            theme::MUTED,
            "Nobody has checked this version with your version of the game yet.",
        ),
    };
}

pub fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    framed(ui, theme::PANEL, theme::stroke(1.0, theme::LINE), add)
}

pub fn framed<R>(ui: &mut Ui, fill: Color32, edge: Stroke, add: impl FnOnce(&mut Ui) -> R) -> R {
    Frame::new()
        .fill(fill)
        .stroke(edge)
        .corner_radius(theme::CARD_CORNER)
        .inner_margin(Margin::same(16))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

/// The picture of a mod, or its first letter in its cable colour.
pub fn mod_icon(ui: &mut Ui, texture: Option<&TextureHandle>, id: &str, size: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let corner = CornerRadius::same((size * 0.18) as u8);
    if let Some(texture) = texture {
        egui::Image::new(texture)
            .corner_radius(corner)
            .paint_at(ui, rect);
    } else {
        ui.painter().rect_filled(rect, corner, theme::RAISED);
        let name = id.split_once('.').map_or(id, |(_, name)| name);
        let letter: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
        let font = theme::title(size * 0.5);
        ui.painter().text(
            rect.center(),
            Align2::CENTER_CENTER,
            letter,
            font,
            theme::cable(id),
        );
    }
    response
}

/// Text with `code` in backticks, as the messages of `patchbay-core` have it.
pub fn prose(ui: &mut Ui, text: &str, font: FontId, color: Color32) -> Response {
    let mut job = LayoutJob::default();
    let code = FontId::monospace(font.size - 1.0);
    for (index, part) in text.split('`').enumerate() {
        let font = if index % 2 == 0 {
            font.clone()
        } else {
            code.clone()
        };
        job.append(part, 0.0, TextFormat::simple(font, color));
    }
    ui.add(egui::Label::new(job).wrap())
}

/// Messages start in lower case and have no full stop, because the command line puts them after
/// `error[PB....]:`.
pub fn sentence(text: &str) -> String {
    let first = text.split([' ', ',']).next().unwrap_or_default();
    let is_word = !first.is_empty() && first.bytes().all(|byte| byte.is_ascii_lowercase());
    let mut sentence = text.to_owned();
    if is_word {
        sentence[..1].make_ascii_uppercase();
    }
    if !sentence.ends_with(['.', '!', '?', ':']) {
        sentence.push('.');
    }
    sentence
}

/// One problem: what is wrong, what to do, and the code to search for. `fix` may add a button.
pub fn problem_card(ui: &mut Ui, problem: &Diagnostic, fix: impl FnOnce(&mut Ui)) {
    let (color, icon) = match problem.severity {
        Severity::Error => (theme::BAD, Icon::Warning),
        Severity::Warning => (theme::ACCENT, Icon::Warning),
        Severity::Note => (theme::INFO, Icon::Info),
    };
    let fill = theme::BACKGROUND.lerp_to_gamma(color, 0.07);
    let edge = theme::stroke(1.0, theme::BACKGROUND.lerp_to_gamma(color, 0.45));
    framed(ui, fill, edge, |ui| {
        ui.horizontal_top(|ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(22.0), Sense::hover());
            icon.paint(ui.painter(), rect, color);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 5.0;
                prose(
                    ui,
                    &sentence(&problem.message),
                    theme::body(15.5),
                    theme::TEXT,
                );
                if let Some(place) = problem.labels.iter().find(|label| label.primary) {
                    let start = place.span.start;
                    let text = format!("{}:{}:{}", place.file.name, start.line, start.column);
                    ui.label(RichText::new(text).monospace().color(theme::MUTED));
                }
                for help in &problem.help {
                    prose(ui, &sentence(help), theme::body(15.0), theme::MUTED);
                }
                for note in &problem.notes {
                    prose(ui, &sentence(note), theme::body(14.0), theme::MUTED);
                }
                ui.horizontal_wrapped(|ui| {
                    fix(ui);
                    explain_code(ui, problem);
                });
            });
        });
    });
}

/// The code, which opens its explanation.
fn explain_code(ui: &mut Ui, problem: &Diagnostic) {
    let code = problem.code;
    let button = ui.add(Button::new(code.id).icon(Icon::Info).quiet().small());
    egui::Popup::menu(&button)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            ui.set_width(440.0);
            ui.label(
                RichText::new(format!("{}: {}", code.id, code.title)).font(theme::title(16.0)),
            );
            let list = ScrollArea::vertical().max_height(260.0);
            focus::scroll(ui, list, |ui| {
                prose(ui, code.explanation, theme::body(14.0), theme::MUTED)
            });
        });
}

/// What a place without contents shows instead of nothing.
pub fn empty(ui: &mut Ui, icon: Icon, title: &str, text: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(48.0);
    ui.vertical_centered(|ui| {
        let (rect, _) = ui.allocate_exact_size(Vec2::splat(72.0), Sense::hover());
        ui.painter()
            .circle_filled(rect.center(), 36.0, theme::PANEL);
        let inner = Rect::from_center_size(rect.center(), Vec2::splat(32.0));
        icon.paint(ui.painter(), inner, theme::MUTED);
        ui.add_space(6.0);
        ui.label(RichText::new(title).font(theme::title(20.0)));
        ui.scope(|ui| {
            ui.set_max_width(460.0);
            ui.label(RichText::new(text).color(theme::MUTED));
        });
        ui.add_space(6.0);
        add(ui);
    });
}

pub fn waiting(ui: &mut Ui, text: &str) {
    ui.add_space(64.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Spinner::new().size(28.0).color(theme::ACCENT));
        ui.label(RichText::new(text).color(theme::MUTED));
    });
}

/// Title of a screen, with its buttons on the right.
pub fn header(ui: &mut Ui, title: &str, buttons: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        ui.set_min_height(38.0);
        ui.label(RichText::new(title).font(theme::title(27.0)));
        ui.with_layout(Layout::right_to_left(Align::Center), buttons);
    });
    ui.add_space(6.0);
}

pub fn section(ui: &mut Ui, title: &str) {
    ui.label(RichText::new(title).font(theme::title(17.0)));
}

pub fn muted(ui: &mut Ui, text: impl Into<String>) -> Response {
    ui.add(egui::Label::new(RichText::new(text).color(theme::MUTED)).wrap())
}

/// Its text cannot be selected, because egui then no longer calls it a link to screen readers.
pub fn link(ui: &mut Ui, text: impl Into<egui::WidgetText>) -> Response {
    ui.style_mut().interaction.selectable_labels = false;
    let response = ui.add(egui::Link::new(text));
    ui.style_mut().interaction.selectable_labels = true;
    focus::follow(&response);
    response
}

/// One line at a fixed place, cut off with `…` where it ends.
pub fn line_at(ui: &Ui, place: Rect, text: &str, font: FontId, color: Color32, to: Align) {
    let galley = WidgetText::from(RichText::new(text).color(color)).into_galley(
        ui,
        Some(TextWrapMode::Truncate),
        place.width(),
        font,
    );
    let place = match to {
        Align::Min => Align2::LEFT_CENTER,
        Align::Center => Align2::CENTER_CENTER,
        Align::Max => Align2::RIGHT_CENTER,
    }
    .align_size_within_rect(galley.size(), place);
    ui.painter().galley(place.min, galley, color);
}

pub fn size(bytes: u64) -> String {
    match bytes {
        0..1_000_000 => format!("{} KB", bytes.div_ceil(1000)),
        1_000_000..1_000_000_000 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

pub fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_become_sentences() {
        for (message, expected) in [
            (
                "the game is running already",
                "The game is running already.",
            ),
            ("`x` is not a tag", "`x` is not a tag."),
            (
                "patchbay.ini names another folder",
                "patchbay.ini names another folder.",
            ),
            ("ann.skins is missing", "ann.skins is missing."),
            (
                "read C:\\a.log for the reason",
                "Read C:\\a.log for the reason.",
            ),
            ("did you mean `main`?", "Did you mean `main`?"),
            ("", "."),
        ] {
            assert_eq!(sentence(message), expected);
        }
    }

    #[test]
    fn sizes_are_rounded_sensibly() {
        assert_eq!(size(0), "0 KB");
        assert_eq!(size(1), "1 KB");
        assert_eq!(size(2_345_678), "2.3 MB");
    }
}
