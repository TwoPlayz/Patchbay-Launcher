//! The window: three tabs at the top, and the screen below them.

pub mod about;
pub mod browse;
pub mod instance;
pub mod instances;
pub mod log;
pub mod mods;
pub mod page;
pub mod settings;
pub mod status;
pub mod welcome;

use crate::app::{Action, App};
use crate::icons::Icon;
use crate::widgets::focus_ring;
use crate::{focus, theme};
use eframe::egui::epaint::{CubicBezierShape, PathShape, PathStroke};
use eframe::egui::{
    CentralPanel, Color32, Context, CornerRadius, Frame, Margin, Pos2, Rect, ScrollArea, Sense,
    TopBottomPanel, Ui, Vec2, WidgetInfo, WidgetType, pos2, vec2,
};

const TOP: f32 = 60.0;
/// Lines of text get hard to follow beyond this.
const WIDEST: f32 = 1180.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Screen {
    Instances,
    /// What is in the chosen instance.
    Mods,
    /// What can be added to it.
    Browse,
    Log,
    Settings,
    About,
}

impl Screen {
    pub const TABS: [Self; 3] = [Self::Instances, Self::Settings, Self::About];

    /// The tab at the top it belongs to.
    pub fn tab(self) -> Self {
        match self {
            Self::Settings | Self::About => self,
            _ => Self::Instances,
        }
    }

    pub fn is_in_instance(self) -> bool {
        self.tab() == Self::Instances
    }

    pub fn back(self) -> Option<Self> {
        match self {
            Self::Instances => None,
            Self::Browse => Some(Self::Mods),
            _ => Some(Self::Instances),
        }
    }

    /// The tabs a controller goes through from here: those of the instance, or those at the top.
    pub fn siblings(self) -> &'static [Self] {
        match self {
            Self::Mods | Self::Browse | Self::Log => &[Self::Mods, Self::Log],
            _ => &Self::TABS,
        }
    }

    /// Which one of them it belongs to.
    pub fn sibling(self) -> Self {
        if self == Self::Browse {
            Self::Mods
        } else {
            self
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Instances => "Instances",
            Self::Mods => "Mods",
            Self::Browse => "Add mods",
            Self::Log => "Log",
            Self::Settings => "Settings",
            Self::About => "About",
        }
    }

    pub fn icon(self) -> Icon {
        match self {
            Self::Instances => Icon::Instances,
            Self::Mods => Icon::Mods,
            Self::Browse => Icon::Plus,
            Self::Log => Icon::Log,
            Self::Settings => Icon::Faders,
            Self::About => Icon::Info,
        }
    }
}

impl App {
    /// Every tab is a jack, and the tail of the name's last letter is plugged into the chosen one.
    pub(crate) fn show_tabs(&mut self, context: &Context) {
        let frame = Frame::new()
            .fill(theme::PANEL)
            .inner_margin(Margin::symmetric(18, 0));
        TopBottomPanel::top("tabs")
            .exact_height(TOP)
            .show_separator_line(false)
            .frame(frame)
            .show(context, |ui| {
                ui.horizontal_centered(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    let last = wordmark(ui);
                    let mut plugged = None;
                    for tab in Screen::TABS {
                        let jack = self.top_tab(ui, tab);
                        if tab == self.screen.tab() {
                            plugged = Some(jack);
                        }
                    }
                    if let Some(jack) = plugged {
                        cable(ui, last, jack);
                    }
                });
            });
    }

    /// Returns the lower end of its jack.
    fn top_tab(&mut self, ui: &mut Ui, tab: Screen) -> Pos2 {
        const JACK: f32 = 14.0;
        let is_chosen = tab == self.screen.tab();
        let font = theme::title(16.0);
        let name = ui
            .painter()
            .layout_no_wrap(tab.name().to_owned(), font, Color32::PLACEHOLDER);
        let size = vec2(name.size().x + 2.0 * JACK + 30.0, 38.0);
        let (rect, response) = ui.allocate_exact_size(size, Sense::click());
        response.widget_info(|| {
            WidgetInfo::selected(WidgetType::SelectableLabel, true, is_chosen, tab.name())
        });
        if is_chosen {
            // The screen itself has a better place to start, if it has any.
            focus::start(&response);
        }
        let is_hot = response.hovered() || response.has_focus();
        let corner = CornerRadius::same(19);
        if is_chosen || is_hot {
            let fill = if is_chosen {
                theme::RAISED
            } else {
                theme::HOVER.gamma_multiply(0.5)
            };
            ui.painter().rect_filled(rect, corner, fill);
        }
        focus_ring(ui, rect, corner, &response);
        let jack = pos2(rect.left() + 5.0 + JACK, rect.center().y);
        let (ring, icon) = if is_chosen {
            ui.painter().circle_filled(jack, JACK, theme::ACCENT);
            (theme::ACCENT, theme::ON_ACCENT)
        } else {
            (theme::EDGE, if is_hot { theme::TEXT } else { theme::MUTED })
        };
        ui.painter()
            .circle_stroke(jack, JACK, theme::stroke(1.5, ring));
        let inner = Rect::from_center_size(jack, Vec2::splat(16.0));
        tab.icon().paint(ui.painter(), inner, icon);
        let color = if is_chosen || is_hot {
            theme::TEXT
        } else {
            theme::MUTED
        };
        let corner = pos2(jack.x + JACK + 9.0, rect.center().y - name.size().y / 2.0);
        ui.painter().galley(corner, name, color);
        if response.clicked() {
            self.actions.push(Action::Open(tab));
        }
        jack + vec2(0.0, JACK)
    }

    pub(crate) fn show_screen(&mut self, context: &Context) {
        if self.screen == Screen::Instances && self.page.is_none() {
            self.side_panel(context);
        }
        let frame = Frame::new().fill(theme::BACKGROUND).inner_margin(Margin {
            left: 28,
            right: 12,
            top: 18,
            bottom: 0,
        });
        CentralPanel::default().frame(frame).show(context, |ui| {
            let is_wide = ui.available_width() > WIDEST;
            ui.set_max_width(ui.available_width().min(WIDEST));
            if is_wide {
                ui.set_min_width(WIDEST);
            }
            if self.page.is_some() {
                return self.mod_page(ui);
            }
            match self.screen {
                Screen::Instances => self.instances_screen(ui),
                Screen::Mods => self.mods_screen(ui),
                Screen::Browse => self.browse_screen(ui),
                Screen::Log => self.log_screen(ui),
                Screen::Settings => scrolled(ui, |ui| self.settings_screen(ui)),
                Screen::About => scrolled(ui, |ui| self.about_screen(ui)),
            }
        });
    }
}

/// Keeps a gap between the contents and the scroll bar, whether there is one or not.
pub fn scrolled(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let area = ScrollArea::vertical().auto_shrink(false);
    focus::scroll(ui, area, |ui| {
        Frame::new()
            .inner_margin(Margin {
                left: 3,
                right: 16,
                top: 3,
                bottom: 24,
            })
            .show(ui, add);
    });
}

/// Writes the name of the program without its last letter, and returns the place for that one.
fn wordmark(ui: &mut Ui) -> Rect {
    const SIZE: f32 = 25.0;
    let write = |text: &str| {
        let painter = ui.painter();
        painter.layout_no_wrap(text.to_owned(), theme::title(SIZE), theme::TEXT)
    };
    let (whole, first) = (write("Patchbay"), write("Patchba"));
    let size = whole.size() + vec2(34.0, 0.0);
    let (place, _) = ui.allocate_exact_size(size, Sense::hover());
    let corner = place.min + vec2(4.0, -2.0);
    ui.painter().galley(corner, first, theme::TEXT);
    let row = &whole.rows[0];
    let last = row.glyphs.last().expect("the name has letters");
    let shape = last.uv_rect;
    Rect::from_min_size(
        corner + row.pos.to_vec2() + last.pos.to_vec2() + shape.offset,
        shape.size,
    )
}

/// A `y` whose long stroke goes on as a cable, below the names and into a jack.
fn cable(ui: &Ui, letter: Rect, to: Pos2) {
    const WIDTH: f32 = 2.8;
    let half = WIDTH / 2.0;
    let (left, right) = (letter.left() + half, letter.right() - half);
    // Where both strokes meet, almost at the line the other letters stand on.
    let meeting = pos2(letter.center().x, letter.top() + letter.height() * 0.70);
    let top = pos2(right, letter.top());
    let along = (meeting - top).normalized();
    let tail = meeting + along * (letter.bottom() - meeting.y) / along.y;

    // It turns the same way whatever it is plugged into, and comes to the jack from below.
    let low = TOP - 4.0;
    let turned = pos2(tail.x + 15.0, low);
    let curve = |points| {
        let nothing = PathStroke::NONE;
        CubicBezierShape::from_points_stroke(points, false, Color32::TRANSPARENT, nothing)
    };
    let turn = curve([tail, tail + along * 9.0, pos2(turned.x - 11.0, low), turned]);
    let bend = pos2((to.x - 30.0).max(turned.x), low);
    let end = curve([bend, pos2(to.x - 9.0, low), pos2(to.x, low - 2.0), to]);
    // Longer than the letter and cut off, to end as level as the others.
    let mut points = vec![top - along * WIDTH];
    points.extend((0..=16).map(|step| turn.sample(step as f32 / 16.0)));
    points.extend((0..=16).map(|step| end.sample(step as f32 / 16.0)));
    // White like the other letters at the top, and a cable from the tail on.
    let (from, until) = (letter.center().y, letter.bottom());
    let color = move |_: Rect, at: Pos2| {
        let share = (at.y - from) / (until - from);
        theme::TEXT.lerp_to_gamma(theme::ACCENT, share.clamp(0.0, 1.0))
    };
    let below = Rect::from_min_max(pos2(letter.left() - 9.0, letter.top()), pos2(1e4, TOP));
    let painter = ui.painter().with_clip_rect(below);
    let start = pos2(left, letter.top());
    let start = start - (meeting - start).normalized() * WIDTH;
    painter.line_segment([start, meeting], theme::stroke(WIDTH, theme::TEXT));
    painter.add(PathShape::line(points, PathStroke::new_uv(WIDTH, color)));
    let plug = Rect::from_center_size(to + vec2(0.0, 2.0), vec2(7.0, 8.0));
    ui.painter()
        .rect_filled(plug, CornerRadius::same(2), theme::ACCENT);
}
