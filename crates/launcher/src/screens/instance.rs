//! What all pages of one instance have at the top, and its picture.

use super::Screen;
use crate::app::{Action, App};
use crate::backend::Overview;
use crate::icons::Icon;
use crate::theme;
use crate::widgets::{Button, count, line_at, tab};
use eframe::egui::epaint::CubicBezierShape;
use eframe::egui::{
    Align, Color32, CornerRadius, Layout, Painter, Rect, Sense, StrokeKind, Ui, Vec2, pos2, vec2,
};

pub fn mods_on(instance: &Overview) -> String {
    match instance.mods {
        0 => "No mods yet".to_owned(),
        all => format!("{}, {} on", count(all, "mod", "mods"), instance.enabled),
    }
}

impl App {
    /// The name, the pages, and Play.
    pub(crate) fn instance_head(&mut self, ui: &mut Ui) {
        let instance = self.shown_instance().cloned();
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            self.back_button(ui);
            if let Some(instance) = &instance {
                let (rect, _) = ui.allocate_exact_size(Vec2::splat(36.0), Sense::hover());
                picture(ui.painter(), rect, &instance.name, instance.enabled);
                let font = theme::title(21.0);
                let width = ui
                    .painter()
                    .layout_no_wrap(instance.name.clone(), font.clone(), Color32::WHITE)
                    .size()
                    .x;
                // The tabs and Play need the rest.
                let room = (ui.available_width() - 330.0).max(80.0);
                let size = vec2(width.min(room) + 2.0, 30.0);
                let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
                line_at(ui, rect, &instance.name, font, theme::TEXT, Align::Min);
                response.on_hover_text(&instance.name);
            }
            ui.add_space(8.0);
            for page in [Screen::Mods, Screen::Log] {
                let is_chosen = page == self.screen;
                if tab(ui, page.icon(), page.name(), is_chosen).clicked() {
                    self.actions.push(Action::Open(page));
                }
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(16.0);
                self.play_button(ui, |button| button);
            });
        });
        self.state_line(ui);
        ui.add_space(4.0);
    }

    pub(crate) fn back_button(&mut self, ui: &mut Ui) {
        let back = Button::new("Back").icon(Icon::Back).quiet();
        if ui.add(back).clicked() {
            self.actions.push(match self.screen.back() {
                _ if self.page.is_some() => Action::ClosePage,
                before => Action::Open(before.unwrap_or(Screen::Instances)),
            });
        }
    }
}

/// A panel with six jacks and a cable in as many of them as mods are on. The colours come from the
/// name, so that instances can be told apart.
pub fn picture(painter: &Painter, rect: Rect, name: &str, enabled: usize) {
    let painter = &painter.with_clip_rect(rect.intersect(painter.clip_rect()));
    let size = rect.width();
    let corner = CornerRadius::same((size * 0.16) as u8);
    let edge = theme::stroke(1.0, theme::EDGE);
    painter.rect_filled(rect, corner, theme::BACKGROUND);
    let mark = name.bytes().fold(7_usize, |mark, byte| {
        mark.wrapping_mul(31).wrapping_add(usize::from(byte))
    });
    let (first_color, first_jack) = (mark % 6, mark / 6 % 6);
    // Both steps visit all six.
    let color = |index: usize| theme::CABLES[(first_color + index) % theme::CABLES.len()];
    let step = if mark / 36 % 2 == 0 { 1 } else { 5 };
    let jack = |index: usize| {
        let place = (first_jack + step * index) % 6;
        let (row, column) = (place / 3, place % 3);
        rect.min + vec2(0.2 + 0.3 * column as f32, 0.21 + 0.29 * row as f32) * size
    };
    // One mod is seen as well as six.
    let used = enabled.min(6);
    for index in 0..used {
        let from = jack(index);
        let end = pos2(
            rect.center().x + (index as f32 - (used - 1) as f32 / 2.0) * size * 0.075,
            rect.bottom() + 2.0,
        );
        let points = [
            from,
            from + vec2(0.0, size * 0.26),
            pos2(end.x, end.y - size * 0.3),
            end,
        ];
        painter.add(CubicBezierShape::from_points_stroke(
            points,
            false,
            Color32::TRANSPARENT,
            theme::stroke(size * 0.05, color(index).gamma_multiply(0.8)),
        ));
    }
    for index in 0..6 {
        let at = jack(index);
        let radius = size * 0.085;
        painter.circle(at, radius, theme::PANEL, theme::stroke(1.2, theme::EDGE));
        if index < used {
            painter.circle_filled(at, radius * 0.62, color(index));
        }
    }
    painter.rect_stroke(rect, corner, edge, StrokeKind::Inside);
}
