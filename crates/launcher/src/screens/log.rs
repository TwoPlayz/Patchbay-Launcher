//! The log of the last start, also while the game is running.

use crate::app::{Action, App};
use crate::icons::Icon;
use crate::widgets::{Button, chip, choice, choices, empty, field, icon_button, muted};
use crate::{focus, theme};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, FontId, Frame, Id, Margin, ScrollArea, Ui};
use patchbay_core::launch::{Level, LogEntry};
use std::collections::BTreeSet;
use std::fmt::Write;

#[derive(Debug)]
pub struct State {
    pub level: Level,
    /// `None` for all.
    pub source: Option<String>,
    pub search: String,
    pub focus_search: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            level: Level::Info,
            source: None,
            search: String::new(),
            focus_search: false,
        }
    }
}

const LEVELS: [(Level, &str); 4] = [
    (Level::Debug, "Everything"),
    (Level::Info, "Normal"),
    (Level::Warn, "Warnings"),
    (Level::Error, "Errors"),
];

impl App {
    pub(crate) fn log_screen(&mut self, ui: &mut Ui) {
        self.instance_head(ui);
        let entries: Vec<&LogEntry> = visible(&self.log, &self.log_view);
        let sources: BTreeSet<&str> = self.log.iter().map(|entry| entry.source.as_str()).collect();
        let view = &mut self.log_view;
        ui.horizontal_wrapped(|ui| {
            for (level, name) in LEVELS {
                let filter = chip(ui, name, view.level == level);
                if view.level == level {
                    focus::start(&filter);
                }
                if filter.clicked() {
                    view.level = level;
                }
            }
            ui.add_space(6.0);
            let source = view.source.clone();
            let chosen = source.as_deref().unwrap_or("All sources");
            choices(ui, "source", 190.0, chosen, |ui| {
                if choice(ui, source.is_none(), "All sources") {
                    view.source = None;
                }
                for name in sources {
                    if choice(ui, source.as_deref() == Some(name), name) {
                        view.source = Some(name.to_owned());
                    }
                }
            });
            let search = field(ui, &mut view.search, |edit| {
                edit.id(Id::new("log search"))
                    .hint_text("Search")
                    .desired_width(150.0)
            });
            if std::mem::take(&mut view.focus_search) {
                search.request_focus();
            }
            ui.add_space(6.0);
            let copy = Button::new("Copy").icon(Icon::Copy);
            if ui
                .add_enabled(!self.log.is_empty(), copy)
                .on_hover_text("Copies the whole log, for a bug report")
                .clicked()
            {
                self.actions.push(Action::CopyText(as_text(&self.log)));
            }
            if icon_button(ui, Icon::Folder, "Open the folder with all logs").clicked()
                && let Some(folder) = self.backend.home.bootstrap_log().parent()
            {
                self.actions.push(Action::OpenFolder(folder.to_owned()));
            }
        });
        ui.add_space(4.0);
        if self.log.is_empty() {
            let text = "Start the game with mods, and what they report appears here.";
            return empty(ui, Icon::Log, "No log yet", text, |_| {});
        }
        if entries.is_empty() {
            return empty(
                ui,
                Icon::Log,
                "Nothing to see",
                "No line fits this filter.",
                |_| {},
            );
        }

        // Every line is a row of the same height, so only the visible ones are laid out.
        let rows: Vec<(&LogEntry, usize, &str)> = entries
            .iter()
            .flat_map(|entry| {
                entry
                    .text
                    .lines()
                    .enumerate()
                    .map(move |(number, line)| (*entry, number, line))
            })
            .collect();
        let font = FontId::monospace(13.5);
        let height = ui.fonts_mut(|fonts| fonts.row_height(&font)) + 3.0;
        Frame::new()
            .fill(ui.visuals().extreme_bg_color)
            .corner_radius(theme::CORNER)
            .inner_margin(Margin::same(10))
            .outer_margin(Margin {
                right: 16,
                bottom: 40,
                ..Margin::ZERO
            })
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 3.0;
                let list = ScrollArea::both()
                    .auto_shrink(false)
                    .stick_to_bottom(true)
                    .show_rows(ui, height - 3.0, rows.len(), |ui, range| {
                        for (entry, number, line) in &rows[range] {
                            let job = row(entry, *number, line, &font);
                            ui.add(egui::Label::new(job).extend());
                        }
                        focus::scrolls(ui);
                    });
                focus::region(ui, list.inner_rect);
            });
        let name = self.instance_name().unwrap_or_default();
        let place = ui.max_rect();
        let foot = egui::Rect::from_min_max(
            egui::pos2(place.left(), place.bottom() - 32.0),
            place.right_bottom(),
        );
        ui.scope_builder(egui::UiBuilder::new().max_rect(foot), |ui| {
            muted(
                ui,
                format!("{} lines, last start of \u{201c}{name}\u{201d}", rows.len()),
            );
        });
    }
}

fn visible<'a>(log: &'a [LogEntry], view: &State) -> Vec<&'a LogEntry> {
    // The runtime writes everything about an error first, as a detail for developers, and then the
    // error in words for players. Who looks for the error needs both.
    let explains = |index: usize| {
        let (entry, next) = (&log[index], log.get(index + 1));
        entry.level == Level::Debug
            && next.is_some_and(|next| next.level == Level::Error && next.source == entry.source)
    };
    let level = |index: usize| {
        if explains(index) {
            Level::Error
        } else {
            log[index].level
        }
    };
    let is_visible = |index: &usize| level(*index) >= view.level && is_wanted(&log[*index], view);
    (0..log.len())
        .filter(is_visible)
        .map(|index| &log[index])
        .collect()
}

fn is_wanted(entry: &LogEntry, view: &State) -> bool {
    let search = view.search.trim().to_lowercase();
    view.source
        .as_ref()
        .is_none_or(|source| *source == entry.source)
        && (search.is_empty()
            || entry.text.to_lowercase().contains(&search)
            || entry.source.contains(&search))
}

fn row(entry: &LogEntry, number: usize, line: &str, font: &FontId) -> LayoutJob {
    let mut job = LayoutJob::default();
    let color = match entry.level {
        Level::Debug => theme::MUTED,
        Level::Info => theme::TEXT,
        Level::Warn => theme::ACCENT,
        Level::Error => theme::BAD,
    };
    if number == 0 {
        let mut head = |text: String, color| {
            job.append(&text, 0.0, TextFormat::simple(font.clone(), color));
        };
        head(format!("{:<12} ", entry.time), theme::MUTED);
        // The level is a word too, because not everybody sees the colour.
        head(format!("{:<5} ", word(entry.level)), color);
        head(
            format!("{:<18} ", entry.source),
            theme::cable(&entry.source),
        );
    } else {
        job.append(
            &" ".repeat(38),
            0.0,
            TextFormat::simple(font.clone(), color),
        );
    }
    // One extreme line must not make the window slow.
    let line: String = line.chars().take(2000).collect();
    job.append(&line, 0.0, TextFormat::simple(font.clone(), color));
    job
}

fn word(level: Level) -> &'static str {
    match level {
        Level::Debug => "debug",
        Level::Info => "info",
        Level::Warn => "warn",
        Level::Error => "error",
    }
}

/// In the form of the log file.
fn as_text(entries: &[LogEntry]) -> String {
    let mut text = String::new();
    for LogEntry {
        time,
        level,
        source,
        text: message,
    } in entries
    {
        let message = message.replace('\n', "\n    ");
        let _ = writeln!(text, "{time:<12} {:<5} [{source}] {message}", word(*level));
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(level: Level, source: &str, text: &str) -> LogEntry {
        let time = "12:00:00.000".to_owned();
        LogEntry {
            time,
            level,
            source: source.to_owned(),
            text: text.to_owned(),
        }
    }

    #[test]
    fn filters_work_together() {
        let bad = [entry(Level::Error, "ann.skins", "Cannot load\n  at X")];
        let is_shown = |view: &State| !visible(&bad, view).is_empty();
        let mut view = State::default();
        assert!(is_shown(&view));
        assert!(visible(&[entry(Level::Debug, "ann.skins", "detail")], &view).is_empty());
        view.source = Some("zoe.base".to_owned());
        assert!(!is_shown(&view));
        view.source = Some("ann.skins".to_owned());
        view.search = " LOAD ".to_owned();
        assert!(is_shown(&view));
        view.search = "other".to_owned();
        assert!(!is_shown(&view));
    }

    #[test]
    fn the_details_of_an_error_are_shown_with_it() {
        let log = [
            entry(Level::Debug, "ann.skins", "loading"),
            entry(
                Level::Debug,
                "ann.skins",
                "System.Exception: x\n  at Skins.OnLoad()",
            ),
            entry(Level::Error, "ann.skins", "Skins was not loaded."),
            entry(Level::Debug, "zoe.base", "loading"),
            entry(Level::Error, "ann.skins", "again"),
        ];
        for level in [Level::Info, Level::Error] {
            let shown = visible(
                &log,
                &State {
                    level,
                    ..State::default()
                },
            );
            let shown: Vec<_> = shown.iter().map(|entry| entry.text.as_str()).collect();
            let details = "System.Exception: x\n  at Skins.OnLoad()";
            assert_eq!(shown, [details, "Skins was not loaded.", "again"]);
        }
    }

    #[test]
    fn copied_lines_look_like_the_file() {
        let entry = entry(Level::Warn, "ann.skins", "two\nlines");
        assert_eq!(
            as_text(&[entry]),
            "12:00:00.000 warn  [ann.skins] two\n    lines\n"
        );
    }
}
