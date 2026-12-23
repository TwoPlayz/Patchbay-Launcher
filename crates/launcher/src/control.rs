//! What the buttons of a controller do, and the line at the bottom that says so.

use crate::app::{Action, App};
use crate::focus::{self, Level, Place};
use crate::icons::Icon;
use crate::keyboard::{self, Keyboard, Outcome};
use crate::pads::{Button, Kind};
use crate::screens::Screen;
use crate::theme;
use eframe::egui::{
    Align, Align2, Area, Color32, Context, CornerRadius, Frame, Id, Key, Label, Layout, Modifiers,
    Order, Popup, Rect, RichText, Sense, TopBottomPanel, Ui, Vec2, pos2, vec2,
};

/// How far the stick scrolls in a second.
const SPEED: f32 = 1800.0;
const BAR: f32 = 34.0;

impl App {
    /// To be called before anything is drawn.
    pub(crate) fn follow_pads(&mut self, context: &Context) {
        focus::begin(context);
        let (is_in_front, is_clicked) =
            context.input(|input| (input.focused, input.pointer.any_pressed()));
        self.pads.set_in_front(is_in_front);
        if is_clicked {
            self.focus.is_wanted = false;
            self.typing = None;
        }
        if self.typing.is_none() && !self.was_typing {
            self.follow_arrows(context);
        }
        while let Some(button) = self.pads.next() {
            self.focus.is_wanted = true;
            self.updates.touch();
            self.press(context, button);
        }
        let stick = self.pads.stick();
        if stick != 0.0 && self.typing.is_none() {
            self.updates.touch();
            let time = context.input(|input| input.stable_dt).min(0.05);
            focus::glide(context, stick * stick.abs() * SPEED * time);
        }
        match &self.typing {
            Some(keyboard) => context.memory_mut(|memory| {
                if memory.focused() != Some(keyboard.field) {
                    memory.request_focus(keyboard.field);
                }
            }),
            None => {
                let place = self.place(context);
                self.focus.keep(context, place);
            }
        }
    }

    /// The keyboard goes the same ways as a controller.
    fn follow_arrows(&mut self, context: &Context) {
        for (key, button) in [
            (Key::ArrowUp, Button::Up),
            (Key::ArrowDown, Button::Down),
            (Key::ArrowLeft, Button::Left),
            (Key::ArrowRight, Button::Right),
        ] {
            if context.input_mut(|input| input.consume_key(Modifiers::NONE, key)) {
                context.memory_mut(|memory| {
                    memory.move_focus(eframe::egui::FocusDirection::None);
                });
                self.focus.go(context, button, false);
            }
        }
    }

    fn place(&self, context: &Context) -> Place {
        let level = if Popup::is_any_open(context) {
            Level::Popup
        } else if self.jobs.shown().is_some() {
            Level::Dialog(Id::new("progress"))
        } else if let Some(dialog) = &self.dialog {
            Level::Dialog(dialog.id())
        } else if let Some(step) = self.welcome {
            Level::Dialog(Id::new(("welcome", step)))
        } else {
            Level::Screen
        };
        Place {
            screen: self.screen,
            page: self.page.as_ref().map(|page| page.id.clone()),
            level,
        }
    }

    fn is_guitar(&self) -> bool {
        self.pads.kind() == Some(Kind::Guitar)
    }

    /// Whether something waits for an answer in front of the screen.
    fn is_covered(&self, context: &Context) -> bool {
        self.place(context).level != Level::Screen
    }

    fn press(&mut self, context: &Context, button: Button) {
        let is_guitar = self.is_guitar();
        if let Some(keyboard) = &mut self.typing {
            let outcome = keyboard.press(context, button, is_guitar);
            if outcome != Outcome::Typing {
                self.typing = None;
            }
            if outcome == Outcome::Done {
                if self.is_covered(context) {
                    focus::begin_again(context);
                } else {
                    self.focus.go(context, Button::Down, is_guitar);
                }
            }
            return;
        }
        match button {
            Button::Up | Button::Down | Button::Left | Button::Right => {
                self.focus.go(context, button, is_guitar);
            }
            Button::South => self.press_focused(context),
            Button::East => self.go_back(context),
            Button::LeftTrigger | Button::RightTrigger => {
                focus::turn_page(context, button == Button::RightTrigger);
            }
            _ if self.is_covered(context) => {}
            Button::LeftBumper | Button::RightBumper => {
                // A guitar only has one of them, which goes round and round.
                self.next_tab(button == Button::RightBumper || is_guitar);
            }
            Button::Start if self.screen.is_in_instance() => self.play_or_explain(),
            Button::North if self.page.is_none() => match self.screen {
                Screen::Instances => self.actions.push(Action::Open(Screen::Mods)),
                Screen::Mods => self.actions.push(Action::Open(Screen::Browse)),
                Screen::Browse => {
                    let field = Id::new("search");
                    if focus::text_of(context, field).is_some() {
                        self.typing = Some(Keyboard::new(field));
                    }
                }
                _ => {}
            },
            Button::West if self.page.is_none() => match self.screen {
                Screen::Instances => self.actions.push(Action::Open(Screen::Log)),
                Screen::Mods => {
                    if let Some((id, is_on)) = self.focused_mod.clone() {
                        self.actions.push(Action::Enable(id, !is_on));
                    }
                }
                _ => {}
            },
            _ => {}
        }
    }

    fn press_focused(&mut self, context: &Context) {
        let focused = context.memory(|memory| memory.focused());
        let Some(id) = focused else { return };
        if focus::text_of(context, id).is_some() {
            self.typing = Some(Keyboard::new(id));
        } else {
            // This is what a click is for everything that has the focus.
            context.input_mut(|input| input.events.push(keyboard::key(Key::Enter)));
        }
    }

    pub(crate) fn go_back(&mut self, context: &Context) {
        let is_open = Popup::is_any_open(context);
        if is_open || self.dialog.is_some() || self.jobs.shown().is_some() {
            // They close themselves with it.
            context.input_mut(|input| input.events.push(keyboard::key(Key::Escape)));
        } else if let Some(step) = self.welcome {
            self.welcome = Some(step.saturating_sub(1));
        } else if self.page.is_some() {
            self.actions.push(Action::ClosePage);
        } else if let Some(before) = self.screen.back() {
            self.actions.push(Action::Open(before));
        }
    }

    fn next_tab(&mut self, is_forward: bool) {
        let tabs = self.screen.siblings();
        let place = tabs.iter().position(|tab| *tab == self.screen.sibling());
        let step = if is_forward { 1 } else { tabs.len() - 1 };
        let next = tabs[(place.unwrap_or_default() + step) % tabs.len()];
        self.actions.push(Action::Open(next));
    }

    /// The letters for one press on a controller, and what it does here.
    fn hints(&self, context: &Context) -> Vec<(Button, &'static str)> {
        if self.typing.is_some() {
            return vec![
                (Button::South, "Type"),
                (Button::West, "Delete"),
                (Button::North, "Space"),
                (Button::Start, "Done"),
                (Button::East, "Close"),
            ];
        }
        let focused = context.memory(|memory| memory.focused());
        let is_field = focused.is_some_and(|id| focus::text_of(context, id).is_some());
        let mut hints = vec![(Button::South, if is_field { "Type" } else { "Select" })];
        if self.is_covered(context) {
            if self.welcome != Some(0) {
                hints.push((Button::East, "Back"));
            }
            return hints;
        }
        if self.page.is_some() {
            hints.push((Button::RightTrigger, "Scroll"));
            hints.push((Button::East, "Back"));
            return hints;
        }
        let is_busy = self.is_busy();
        match self.screen {
            Screen::Instances => {
                match self.focused_tile {
                    // It runs already.
                    Some(true) if is_busy => hints.clear(),
                    Some(true) => hints[0].1 = "Play",
                    Some(false) => hints[0].1 = "Choose",
                    None => {}
                }
                if self.focused_tile != Some(true) && !is_busy {
                    hints.push((Button::Start, "Play"));
                }
                hints.push((Button::North, "Mods"));
                hints.push((Button::West, "Log"));
            }
            Screen::Mods => {
                if self.focused_mod.is_some() {
                    hints.push((Button::West, "On or off"));
                }
                hints.push((Button::North, "Add mods"));
                if !is_busy {
                    hints.push((Button::Start, "Play"));
                }
            }
            Screen::Browse => {
                if focus::text_of(context, Id::new("search")).is_some() {
                    hints.push((Button::North, "Search"));
                }
            }
            Screen::Log => hints.push((Button::RightTrigger, "Scroll")),
            Screen::Settings | Screen::About => {}
        }
        if self.screen != Screen::Browse {
            hints.push((Button::LeftBumper, "Next tab"));
        }
        if self.screen.back().is_some() {
            hints.push((Button::East, "Back"));
        }
        hints
    }

    /// How much of the bottom belongs to the hints.
    pub(crate) fn bar_height(&self) -> f32 {
        if self.pads.kind().is_some() { BAR } else { 0.0 }
    }

    /// Keeps the place for them free. They are drawn last, above dialogs.
    pub(crate) fn leave_room_for_hints(&self, context: &Context) {
        if self.bar_height() > 0.0 {
            TopBottomPanel::bottom("room for hints")
                .exact_height(BAR)
                .show_separator_line(false)
                .frame(Frame::new().fill(theme::PANEL))
                .show(context, |_| {});
        }
    }

    pub(crate) fn show_hints(&mut self, context: &Context) {
        if let Some(keyboard) = &self.typing
            && !keyboard.show(context, self.bar_height())
        {
            self.typing = None;
        }
        let Some(kind) = self.pads.kind() else { return };
        let hints = self.hints(context);
        let window = context.content_rect();
        Area::new(Id::new("hints"))
            .order(Order::Tooltip)
            .fixed_pos(pos2(window.left(), window.bottom() - BAR))
            .interactable(false)
            .show(context, |ui| {
                let size = vec2(window.width(), BAR);
                Frame::new().fill(theme::PANEL).show(ui, |ui| {
                    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
                        ui.set_min_size(size);
                        ui.add_space(12.0);
                        for (button, text) in hints {
                            let is_trigger = button == Button::RightTrigger;
                            if is_trigger && kind == Kind::Guitar {
                                continue;
                            }
                            glyph(ui, kind, button);
                            let text = RichText::new(text).color(theme::TEXT).small();
                            ui.add(Label::new(text).selectable(false));
                            ui.add_space(8.0);
                        }
                    });
                });
            });
    }
}

/// The button as it looks on the controller: letters, or the colours of the frets.
fn glyph(ui: &mut Ui, kind: Kind, button: Button) {
    const YELLOW: Color32 = Color32::from_rgb(0xff, 0xe0, 0x66);
    const ORANGE: Color32 = Color32::from_rgb(0xff, 0x9a, 0x3d);
    let (color, text) = match button {
        Button::South => (theme::GOOD, "A"),
        Button::East => (theme::BAD, "B"),
        Button::West => (theme::INFO, "X"),
        Button::North => (YELLOW, "Y"),
        Button::LeftBumper if kind == Kind::Guitar => (ORANGE, ""),
        Button::LeftBumper => (theme::TEXT, "LB RB"),
        Button::RightTrigger => (theme::TEXT, "LT RT"),
        _ => (theme::TEXT, ""),
    };
    let width = if text.len() > 1 { 46.0 } else { 20.0 };
    let (rect, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
    let painter = ui.painter();
    if button == Button::Start {
        painter.circle_filled(rect.center(), 10.0, theme::RAISED);
        let inner = Rect::from_center_size(rect.center(), Vec2::splat(15.0));
        return Icon::Menu.paint(painter, inner, theme::TEXT);
    }
    if kind == Kind::Guitar {
        painter.circle_filled(rect.center(), 8.0, color);
        return;
    }
    painter.rect_filled(rect, CornerRadius::same(10), theme::RAISED);
    let font = theme::title(13.0);
    painter.text(rect.center(), Align2::CENTER_CENTER, text, font, color);
}
