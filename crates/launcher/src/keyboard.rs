//! Letters on the screen, to type with a controller.
//!
//! The field keeps the focus of egui all the time. The keyboard has its own place, and gives the
//! field what a real one would.

use crate::focus;
use crate::pads::Button;
use crate::theme;
use eframe::egui::{
    Align2, Area, Color32, Context, CornerRadius, Event, Frame, Id, Key, Margin, Modifiers, Order,
    Sense, StrokeKind, ViewportCommand, vec2,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cap {
    Letter(char),
    Space,
    Paste,
    Delete,
    Done,
}

const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm._/"];
/// The last row, and how many letters wide each key is.
const REST: [(Cap, usize); 5] = [
    (Cap::Letter(':'), 1),
    (Cap::Space, 3),
    (Cap::Paste, 2),
    (Cap::Delete, 2),
    (Cap::Done, 2),
];
const COLUMNS: usize = 10;

/// What a press led to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Typing,
    /// The player has written everything.
    Done,
    Closed,
}

#[derive(Debug)]
pub struct Keyboard {
    pub field: Id,
    row: usize,
    column: usize,
}

impl Keyboard {
    pub fn new(field: Id) -> Self {
        Self {
            field,
            row: 1,
            column: 0,
        }
    }

    pub fn press(&mut self, context: &Context, button: Button, is_guitar: bool) -> Outcome {
        match button {
            // A guitar only goes up and down, so it goes through all keys.
            Button::Up | Button::Down if is_guitar => self.step(button == Button::Down),
            Button::Up => self.row = (self.row + LETTERS.len()) % (LETTERS.len() + 1),
            Button::Down => self.row = (self.row + 1) % (LETTERS.len() + 1),
            Button::Left => self.go_sideways(false),
            Button::Right => self.go_sideways(true),
            Button::South => match self.cap() {
                Cap::Done => return Outcome::Done,
                cap => type_cap(context, cap),
            },
            Button::West => type_cap(context, Cap::Delete),
            Button::North => type_cap(context, Cap::Space),
            Button::Start => return Outcome::Done,
            Button::East => return Outcome::Closed,
            _ => {}
        }
        Outcome::Typing
    }

    fn cap(&self) -> Cap {
        match LETTERS.get(self.row) {
            Some(letters) => Cap::Letter(char::from(letters.as_bytes()[self.column])),
            None => rest(self.column).0,
        }
    }

    fn go_sideways(&mut self, is_right: bool) {
        // In the last row, a key can be several columns wide.
        let (first, width) = if self.row < LETTERS.len() {
            (self.column, 1)
        } else {
            let (_, first, width) = rest(self.column);
            (first, width)
        };
        self.column = if is_right {
            (first + width) % COLUMNS
        } else {
            (first + COLUMNS - 1) % COLUMNS
        };
    }

    fn step(&mut self, is_next: bool) {
        let before = self.column;
        self.go_sideways(is_next);
        let rows = LETTERS.len() + 1;
        if is_next && self.column <= before {
            self.row = (self.row + 1) % rows;
        } else if !is_next && self.column >= before {
            self.row = (self.row + rows - 1) % rows;
        }
    }

    /// `false` when the field is gone.
    pub fn show(&self, context: &Context, bottom: f32) -> bool {
        let Some(text) = focus::text_of(context, self.field) else {
            return false;
        };
        const KEY: f32 = 40.0;
        const GAP: f32 = 5.0;
        let width = COLUMNS as f32 * (KEY + GAP) - GAP;
        // Above dialogs, too.
        Area::new(Id::new("keyboard"))
            .order(Order::Tooltip)
            .anchor(Align2::CENTER_BOTTOM, vec2(0.0, -bottom - 10.0))
            .interactable(false)
            .show(context, |ui| {
                Frame::new()
                    .fill(theme::RAISED)
                    .stroke(theme::stroke(1.0, theme::EDGE))
                    .corner_radius(theme::CARD_CORNER)
                    .inner_margin(Margin::same(12))
                    .show(ui, |ui| {
                        ui.spacing_mut().item_spacing = vec2(GAP, GAP);
                        // The field itself may be behind the keyboard.
                        let (line, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
                        ui.painter()
                            .rect_filled(line, theme::CORNER, theme::BACKGROUND);
                        let end: Vec<char> = text.lines().last().unwrap_or("").chars().collect();
                        let end: String = end[end.len().saturating_sub(48)..].iter().collect();
                        ui.painter().text(
                            line.left_center() + vec2(10.0, 0.0),
                            Align2::LEFT_CENTER,
                            format!("{end}|"),
                            theme::body(15.0),
                            theme::TEXT,
                        );
                        for row in 0..=LETTERS.len() {
                            ui.horizontal(|ui| {
                                let mut column = 0;
                                while column < COLUMNS {
                                    let (cap, first, span) = match LETTERS.get(row) {
                                        Some(letters) => {
                                            let letter = char::from(letters.as_bytes()[column]);
                                            (Cap::Letter(letter), column, 1)
                                        }
                                        None => rest(column),
                                    };
                                    let columns = first..first + span;
                                    let is_chosen =
                                        row == self.row && columns.contains(&self.column);
                                    let size = vec2(span as f32 * (KEY + GAP) - GAP, KEY - 4.0);
                                    paint(ui, cap, size, is_chosen);
                                    column = first + span;
                                }
                            });
                        }
                    });
            });
        true
    }
}

/// The key at a column of the last row, with its first column and its width.
fn rest(column: usize) -> (Cap, usize, usize) {
    let mut first = 0;
    for (cap, width) in REST {
        if column < first + width {
            return (cap, first, width);
        }
        first += width;
    }
    unreachable!("the keys fill the row")
}

fn paint(ui: &mut eframe::egui::Ui, cap: Cap, size: eframe::egui::Vec2, is_chosen: bool) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let (fill, color) = if is_chosen {
        (theme::ACCENT, theme::ON_ACCENT)
    } else {
        (theme::PANEL, theme::TEXT)
    };
    let edge = if is_chosen {
        theme::ACCENT
    } else {
        theme::LINE
    };
    let edge = theme::stroke(1.0, edge);
    let corner = CornerRadius::same(6);
    ui.painter()
        .rect(rect, corner, fill, edge, StrokeKind::Inside);
    let text = match cap {
        Cap::Letter(letter) => letter.to_string(),
        Cap::Space => "space".to_owned(),
        Cap::Paste => "paste".to_owned(),
        Cap::Delete => "delete".to_owned(),
        Cap::Done => "done".to_owned(),
    };
    let size = if matches!(cap, Cap::Letter(_)) {
        18.0
    } else {
        15.0
    };
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        text,
        theme::title(size),
        color as Color32,
    );
}

fn type_cap(context: &Context, cap: Cap) {
    let event = match cap {
        Cap::Letter(letter) => Event::Text(letter.to_string()),
        Cap::Space => Event::Text(" ".to_owned()),
        // The clipboard answers with an event of its own in the next frame.
        Cap::Paste => return context.send_viewport_cmd(ViewportCommand::RequestPaste),
        Cap::Delete => key(Key::Backspace),
        Cap::Done => return,
    };
    context.input_mut(|input| input.events.push(event));
}

/// As if somebody pressed it on the real keyboard.
pub fn key(key: Key) -> Event {
    Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: Modifiers::NONE,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_has_all_columns() {
        assert!(LETTERS.iter().all(|row| row.len() == COLUMNS));
        assert_eq!(REST.iter().map(|(_, width)| width).sum::<usize>(), COLUMNS);
    }

    #[test]
    fn a_guitar_reaches_every_key() {
        let context = Context::default();
        let mut keyboard = Keyboard::new(Id::NULL);
        let first = (keyboard.row, keyboard.column);
        let mut seen = Vec::new();
        for button in [Button::Down, Button::Up] {
            seen.clear();
            loop {
                seen.push(keyboard.cap());
                keyboard.press(&context, button, true);
                if (keyboard.row, keyboard.column) == first || seen.len() > 99 {
                    break;
                }
            }
            assert_eq!(seen.len(), 4 * COLUMNS + REST.len(), "{button:?}: {seen:?}");
        }
    }
}
