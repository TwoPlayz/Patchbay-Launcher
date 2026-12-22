//! Shows the readme of a mod. It is text by strangers: HTML is left out, images are not loaded, and
//! links show where they lead and open only on a click.

use crate::theme;
use crate::widgets::{link, muted};
use eframe::egui::text::{LayoutJob, TextFormat};
use eframe::egui::{self, Color32, CornerRadius, FontId, Frame, Margin, Ui, vec2};
use pulldown_cmark::{Event, HeadingLevel, Options, Parser, Tag, TagEnd};

#[derive(Debug, Clone, PartialEq)]
enum Block {
    Heading(u8, Vec<Span>),
    Paragraph(Vec<Span>),
    /// How deep it is indented, `•` or a number, and its text.
    Item(usize, String, Vec<Span>),
    Quote(Vec<Span>),
    Code(String),
    Rule,
    Table(Vec<Vec<Vec<Span>>>),
}

/// Text that looks the same all the way.
#[derive(Debug, Clone, Default, PartialEq)]
struct Span {
    text: String,
    is_strong: bool,
    is_italic: bool,
    is_struck: bool,
    is_code: bool,
    /// An http or https address.
    link: Option<String>,
}

/// Parsed once, shown in every frame.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Document {
    blocks: Vec<Block>,
}

impl Document {
    pub fn parse(text: &str) -> Self {
        let options = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH;
        let mut reader = Reader::default();
        for event in Parser::new_ext(text, options) {
            reader.take(event);
        }
        reader.end_block();
        Self {
            blocks: reader.blocks,
        }
    }

    pub fn show(&self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 10.0;
        theme::compact(ui);
        for (index, block) in self.blocks.iter().enumerate() {
            match block {
                Block::Heading(level, spans) => {
                    if index > 0 {
                        ui.add_space(8.0);
                    }
                    let size = [24.0, 20.0, 17.0][usize::from(level - 1).min(2)];
                    show_text(ui, spans, theme::title(size), theme::TEXT);
                }
                Block::Paragraph(spans) => {
                    show_text(ui, spans, theme::body(15.0), theme::TEXT);
                }
                Block::Item(depth, mark, spans) => {
                    ui.horizontal_top(|ui| {
                        ui.add_space(8.0 + 20.0 * *depth as f32);
                        ui.colored_label(theme::ACCENT, mark);
                        ui.vertical(|ui| show_text(ui, spans, theme::body(15.0), theme::TEXT));
                    });
                }
                Block::Quote(spans) => {
                    let inner = Frame::new()
                        .inner_margin(Margin {
                            left: 14,
                            ..Margin::ZERO
                        })
                        .show(ui, |ui| {
                            show_text(ui, spans, theme::body(15.0), theme::MUTED)
                        });
                    let line = inner.response.rect;
                    let line = line.with_max_x(line.left() + 3.0);
                    ui.painter()
                        .rect_filled(line, CornerRadius::same(1), theme::EDGE);
                }
                Block::Code(text) => {
                    Frame::new()
                        .fill(theme::PANEL)
                        .corner_radius(theme::CORNER)
                        .inner_margin(Margin::same(12))
                        .show(ui, |ui| {
                            egui::ScrollArea::horizontal()
                                .id_salt(index)
                                .show(ui, |ui| {
                                    let text = egui::RichText::new(text).monospace();
                                    ui.add(egui::Label::new(text).extend());
                                });
                        });
                }
                Block::Rule => {
                    ui.separator();
                }
                Block::Table(rows) => show_table(ui, index, rows),
            }
        }
        if self.blocks.is_empty() {
            muted(ui, "The author has not written a description.");
        }
    }
}

fn show_table(ui: &mut Ui, index: usize, rows: &[Vec<Vec<Span>>]) {
    egui::ScrollArea::horizontal()
        .id_salt(index)
        .show(ui, |ui| {
            egui::Grid::new(index)
                .striped(true)
                .spacing(vec2(20.0, 8.0))
                .show(ui, |ui| {
                    for (number, row) in rows.iter().enumerate() {
                        for cell in row {
                            let font = if number == 0 {
                                theme::title(14.0)
                            } else {
                                theme::body(14.0)
                            };
                            let (job, _) = layout(cell, &font, theme::TEXT);
                            ui.add(egui::Label::new(job).extend());
                        }
                        ui.end_row();
                    }
                });
        });
}

/// Links are separate widgets, so that the keyboard reaches them; everything between flows around.
fn show_text(ui: &mut Ui, spans: &[Span], font: FontId, color: Color32) {
    if spans.iter().all(|span| span.link.is_none()) {
        let (job, _) = layout(spans, &font, color);
        ui.add(egui::Label::new(job).wrap());
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for group in spans.chunk_by(|a, b| a.link == b.link) {
            let address = group[0].link.as_ref();
            let (job, text) = layout(
                group,
                &font,
                if address.is_some() {
                    theme::INFO
                } else {
                    color
                },
            );
            match address {
                None => drop(ui.add(egui::Label::new(job).wrap())),
                Some(address) => {
                    if link(ui, text).on_hover_text(address).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(address));
                    }
                }
            }
        }
    });
}

fn layout(spans: &[Span], font: &FontId, color: Color32) -> (LayoutJob, String) {
    let mut job = LayoutJob::default();
    for span in spans {
        let mut format = TextFormat::simple(font.clone(), color);
        if span.is_strong {
            format.font_id.family = theme::strong();
        }
        if span.is_code {
            format.font_id = FontId::monospace(font.size - 1.0);
            format.background = theme::RAISED;
        }
        format.italics = span.is_italic;
        if span.is_struck {
            format.strikethrough = theme::stroke(1.0, color);
        }
        job.append(&span.text, 0.0, format);
    }
    let text = job.text.clone();
    (job, text)
}

#[derive(Default)]
struct Reader {
    blocks: Vec<Block>,
    spans: Vec<Span>,
    style: Span,
    /// The next number of each open list, or nothing for one with dots.
    lists: Vec<Option<u64>>,
    /// Set from the start of an item until its text has been written.
    mark: Option<String>,
    heading: Option<u8>,
    quotes: usize,
    code: Option<String>,
    table: Option<Vec<Vec<Vec<Span>>>>,
}

impl Reader {
    fn take(&mut self, event: Event) {
        match event {
            Event::Start(tag) => self.start(tag),
            Event::End(tag) => self.end(tag),
            Event::Text(text) => match &mut self.code {
                Some(code) => code.push_str(&visible(&text)),
                None => self.text(&text),
            },
            Event::Code(text) => {
                self.style.is_code = true;
                self.text(&text);
                self.style.is_code = false;
            }
            Event::SoftBreak => self.text(" "),
            Event::HardBreak => self.text("\n"),
            Event::Rule => {
                self.end_block();
                self.blocks.push(Block::Rule);
            }
            // HTML could look like a part of Patchbay. The rest is not switched on.
            _ => {}
        }
    }

    fn start(&mut self, tag: Tag) {
        match tag {
            Tag::Paragraph => {}
            Tag::Heading { level, .. } => {
                self.end_block();
                self.heading = Some(level_number(level));
            }
            Tag::BlockQuote(_) => {
                self.end_block();
                self.quotes += 1;
            }
            Tag::CodeBlock(_) => {
                self.end_block();
                self.code = Some(String::new());
            }
            Tag::List(first) => {
                self.end_block();
                self.lists.push(first);
            }
            Tag::Item => {
                self.end_block();
                self.mark = Some(match self.lists.last_mut() {
                    Some(Some(number)) => {
                        *number += 1;
                        format!("{}.", *number - 1)
                    }
                    _ => "\u{2022}".to_owned(),
                });
            }
            Tag::Table(_) => {
                self.end_block();
                self.table = Some(Vec::new());
            }
            Tag::TableHead | Tag::TableRow => {
                self.table.get_or_insert_default().push(Vec::new());
            }
            Tag::Strong => self.style.is_strong = true,
            Tag::Emphasis => self.style.is_italic = true,
            Tag::Strikethrough => self.style.is_struck = true,
            Tag::Link { dest_url, .. } => {
                let is_web = ["https://", "http://"]
                    .iter()
                    .any(|start| dest_url.starts_with(start));
                self.style.link = is_web.then(|| visible(&dest_url));
            }
            Tag::Image { .. } => self.text("[image: "),
            _ => {}
        }
    }

    fn end(&mut self, tag: TagEnd) {
        match tag {
            TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item => self.end_block(),
            TagEnd::BlockQuote(_) => {
                self.end_block();
                self.quotes = self.quotes.saturating_sub(1);
            }
            TagEnd::CodeBlock => {
                let code = self.code.take().unwrap_or_default();
                self.blocks.push(Block::Code(code.trim_end().to_owned()));
            }
            TagEnd::List(_) => {
                self.end_block();
                self.lists.pop();
            }
            TagEnd::TableCell => {
                let cell = std::mem::take(&mut self.spans);
                if let Some(row) = self.table.as_mut().and_then(|table| table.last_mut()) {
                    row.push(cell);
                }
            }
            TagEnd::Table => {
                let table = self.table.take().unwrap_or_default();
                self.blocks.push(Block::Table(table));
            }
            TagEnd::Strong => self.style.is_strong = false,
            TagEnd::Emphasis => self.style.is_italic = false,
            TagEnd::Strikethrough => self.style.is_struck = false,
            TagEnd::Link => self.style.link = None,
            TagEnd::Image => self.text("]"),
            _ => {}
        }
    }

    fn text(&mut self, text: &str) {
        let text = visible(text);
        if !text.is_empty() {
            self.spans.push(Span {
                text,
                ..self.style.clone()
            });
        }
    }

    fn end_block(&mut self) {
        let heading = self.heading.take();
        if self.spans.is_empty() {
            return;
        }
        let spans = std::mem::take(&mut self.spans);
        self.blocks.push(if let Some(level) = heading {
            Block::Heading(level, spans)
        } else if !self.lists.is_empty() {
            // Further paragraphs of an item are indented like it, without another dot.
            let mark = self.mark.take().unwrap_or_else(|| "  ".to_owned());
            Block::Item(self.lists.len() - 1, mark, spans)
        } else if self.quotes > 0 {
            Block::Quote(spans)
        } else {
            Block::Paragraph(spans)
        });
    }
}

fn level_number(level: HeadingLevel) -> u8 {
    level as u8
}

/// Without characters that hide something or change the direction of the text, which could make a
/// link or a warning read differently from what it is.
fn visible(text: &str) -> String {
    let hides = |c: char| {
        (c.is_control() && c != '\n' && c != '\t')
            || matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2069}' | '\u{feff}')
    };
    text.chars().filter(|c| !hides(*c)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(spans: &[Span]) -> String {
        spans.iter().map(|span| span.text.as_str()).collect()
    }

    fn outline(text: &str) -> Vec<String> {
        let describe = |block: &Block| match block {
            Block::Heading(level, spans) => format!("h{level} {}", plain(spans)),
            Block::Paragraph(spans) => format!("p {}", plain(spans)),
            Block::Item(depth, mark, spans) => format!("{depth}{mark} {}", plain(spans)),
            Block::Quote(spans) => format!("q {}", plain(spans)),
            Block::Code(text) => format!("code {text}"),
            Block::Rule => "rule".to_owned(),
            Block::Table(rows) => format!("table {}x{}", rows.len(), rows[0].len()),
        };
        Document::parse(text).blocks.iter().map(describe).collect()
    }

    #[test]
    fn the_usual_parts_of_a_readme_are_understood() {
        let text = "# Title\n\nSome *soft*\nand **loud** text.\n\n- one\n- two\n  1. deep\n\n    more\n\n\
                    > quoted\n\n```toml\na = 1\n```\n\n---\n\n| a | b |\n|---|---|\n| 1 | 2 |\n";
        assert_eq!(
            outline(text),
            [
                "h1 Title",
                "p Some soft and loud text.",
                "0\u{2022} one",
                "0\u{2022} two",
                "11. deep",
                "0   more",
                "q quoted",
                "code a = 1",
                "rule",
                "table 2x2",
            ]
        );
    }

    #[test]
    fn html_and_images_are_not_shown() {
        let text = "<script>alert(1)</script>\n\nHello <b onclick=\"x\">you</b>\n\n\
                    ![a cat](https://tracker.example/x.png)";
        assert_eq!(outline(text), ["p Hello you", "p [image: a cat]"]);
    }

    #[test]
    fn only_web_addresses_become_links() {
        let links = |text: &str| -> Vec<Option<String>> {
            let Block::Paragraph(spans) = &Document::parse(text).blocks[0] else {
                panic!()
            };
            spans.iter().map(|span| span.link.clone()).collect()
        };
        assert_eq!(
            links("[x](https://a.example/b)"),
            [Some("https://a.example/b".to_owned())]
        );
        for bad in [
            "file:///C:/x.exe",
            "javascript:alert(1)",
            "patchbay://install?id=a.b",
            "x.md",
        ] {
            assert_eq!(links(&format!("[x]({bad})")), [None], "{bad}");
        }
    }

    #[test]
    fn text_cannot_turn_around() {
        assert_eq!(outline("safe\u{202e}exe.gpj\u{200b}"), ["p safeexe.gpj"]);
    }
}
