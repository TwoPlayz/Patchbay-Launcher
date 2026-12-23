//! The mods of the registry, to add them to the chosen instance: search, filter, sort.

use crate::app::{Action, App};
use crate::backend::{RegistryAddress, Shop};
use crate::icons::Icon;
use crate::widgets::{
    Button, chip, choice, choices, compatibility_badge, count, empty, field, focus_ring,
    icon_button, line_at, mod_icon, muted, problem_card, side_mark, trust_badge, waiting,
};
use crate::{focus, theme};
use eframe::egui::{
    self, Align, Frame, Id, Layout, Margin, Rect, RichText, ScrollArea, Sense, StrokeKind, Ui,
    UiBuilder, WidgetInfo, WidgetType, pos2, vec2,
};
use patchbay_core::registry::{Compatibility, ModSummary, Timestamp};
use patchbay_core::{ModId, Version};
use std::cmp::Reverse;
use std::collections::BTreeSet;
use std::time::SystemTime;

#[derive(Debug, Default)]
pub struct State {
    pub search: String,
    pub focus_search: bool,
    pub tags: BTreeSet<String>,
    pub order: Order,
    pub only_fitting: bool,
    /// Those that can be added without a download.
    pub only_stored: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Order {
    #[default]
    Updated,
    Downloads,
    Name,
}

impl Order {
    fn name(self) -> &'static str {
        match self {
            Self::Updated => "Recently updated",
            Self::Downloads => "Most downloaded",
            Self::Name => "Name",
        }
    }
}

const ROW: f32 = 88.0;
const GAP: f32 = 6.0;

impl App {
    pub(crate) fn browse_screen(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.set_min_height(40.0);
            self.back_button(ui);
            ui.label(RichText::new("Add mods").font(theme::title(24.0)));
            if let Some(instance) = self.shown_instance() {
                muted(ui, format!("to \u{201c}{}\u{201d}", instance.name));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.add_space(16.0);
                if self.is_refreshing {
                    ui.add(egui::Spinner::new().size(18.0).color(theme::ACCENT));
                } else if icon_button(ui, Icon::Refresh, "Refresh the list (F5)").clicked() {
                    self.actions.push(Action::RefreshShop);
                }
            });
        });
        let Some(shop) = self.shop.clone() else {
            return self.nothing_to_browse(ui);
        };
        self.filters(ui, &shop);
        if let Some(problem) = &self.shop_problem {
            Frame::new()
                .inner_margin(Margin {
                    right: 16,
                    ..Margin::ZERO
                })
                .show(ui, |ui| {
                    problem_card(ui, problem, |ui| {
                        muted(ui, "You see the list from last time.");
                    });
                });
        }
        let build = self.build();
        let mut found = find(&shop, &self.browse, build.as_deref());
        if self.browse.only_stored {
            found.retain(|summary| self.is_stored(&summary.id, &summary.latest));
        }
        if found.is_empty() {
            return empty(
                ui,
                Icon::Search,
                "No mod fits",
                "Try fewer words, or remove a filter.",
                |ui| {
                    let all = ui.add(Button::new("Show all mods"));
                    focus::start(&all);
                    if all.clicked() {
                        self.browse = State {
                            order: self.browse.order,
                            ..State::default()
                        };
                    }
                },
            );
        }
        let list = ScrollArea::vertical()
            .auto_shrink(false)
            .show_viewport(ui, |ui, view| {
                let size = vec2(ui.available_width() - 19.0, ROW);
                let line = ROW + GAP;
                ui.set_height(found.len() as f32 * line + 24.0);
                let corner = ui.min_rect().min + vec2(3.0, 3.0);
                // Only what can be seen is drawn, so that thousands of mods are no problem, and one
                // more on both ends, so that a controller finds a way there.
                let first = (view.min.y / line).floor().max(1.0) as usize - 1;
                let last = (view.max.y / line).ceil().max(0.0) as usize + 1;
                for (index, summary) in found.iter().enumerate().take(last).skip(first) {
                    let place = corner + vec2(0.0, index as f32 * line);
                    let place = Rect::from_min_size(place, size);
                    self.offer(ui, place, &shop, summary, build.as_deref());
                    if index == 0 {
                        focus::start_at(ui.ctx(), offer_id(&summary.id));
                    }
                }
                focus::scrolls(ui);
            });
        focus::region(ui, list.inner_rect);
    }

    fn nothing_to_browse(&mut self, ui: &mut Ui) {
        if RegistryAddress::of(&self.settings).is_none() {
            let text = "This copy of Patchbay was built without a list of mods. You can add mod \
                        files from your computer.";
            empty(ui, Icon::Search, "There is no list of mods", text, |ui| {
                let file = Button::new("Add a file").icon(Icon::Folder).primary();
                let file = ui.add(file);
                focus::start(&file);
                if file.clicked() {
                    self.actions.push(Action::PickLocal { is_folder: false });
                }
            });
        } else if let Some(problem) = self.shop_problem.as_ref().filter(|_| !self.is_refreshing) {
            problem_card(ui, problem, |ui| {
                if ui.add(Button::new("Try again").small()).clicked() {
                    self.actions.push(Action::RefreshShop);
                }
            });
            muted(ui, "Your installed mods work without a connection.");
        } else {
            waiting(ui, "Loading the list of mods");
        }
    }

    fn filters(&mut self, ui: &mut Ui, shop: &Shop) {
        let browse = &mut self.browse;
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 270.0).clamp(180.0, 460.0);
            let field = field(ui, &mut browse.search, |edit| {
                edit.id(Id::new("search"))
                    .hint_text("Search by name, author or description")
                    .desired_width(width)
                    .margin(Margin {
                        left: 34,
                        right: 10,
                        top: 8,
                        bottom: 8,
                    })
            });
            focus::start(&field);
            let icon = pos2(field.rect.left() + 18.0, field.rect.center().y);
            let icon = Rect::from_center_size(icon, vec2(17.0, 17.0));
            Icon::Search.paint(ui.painter(), icon, theme::MUTED);
            if std::mem::take(&mut browse.focus_search) {
                field.request_focus();
            }
            let has_downloads = shop.mods.iter().any(|summary| summary.downloads.is_some());
            choices(ui, "order", 190.0, browse.order.name(), |ui| {
                for order in [Order::Updated, Order::Downloads, Order::Name] {
                    let is_possible = order != Order::Downloads || has_downloads;
                    if is_possible && choice(ui, browse.order == order, order.name()) {
                        browse.order = order;
                    }
                }
            });
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
            if chip(ui, "Fits my game", browse.only_fitting).clicked() {
                browse.only_fitting = !browse.only_fitting;
            }
            if chip(ui, "On this PC", browse.only_stored).clicked() {
                browse.only_stored = !browse.only_stored;
            }
            let (rect, _) = ui.allocate_exact_size(vec2(9.0, 28.0), Sense::hover());
            let line = theme::stroke(1.0, theme::LINE);
            ui.painter()
                .vline(rect.center().x, rect.y_range().shrink(4.0), line);
            let tags: BTreeSet<&String> = shop.mods.iter().flat_map(|entry| &entry.tags).collect();
            for tag in tags {
                let is_on = browse.tags.contains(tag);
                if chip(ui, tag, is_on).clicked() && !browse.tags.remove(tag) {
                    browse.tags.insert(tag.clone());
                }
            }
        });
        ui.add_space(6.0);
    }

    /// One mod: what it is, and the way to get it.
    fn offer(
        &mut self,
        ui: &mut Ui,
        rect: Rect,
        shop: &Shop,
        summary: &ModSummary,
        build: Option<&str>,
    ) {
        let name = &summary.name;
        let response = ui.interact(rect, offer_id(&summary.id), Sense::click());
        response.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, name));
        let is_hot = response.hovered() || response.has_focus();
        let fill = if is_hot { theme::RAISED } else { theme::PANEL };
        let edge = theme::stroke(1.0, if is_hot { theme::EDGE } else { theme::LINE });
        ui.painter()
            .rect(rect, theme::CARD_CORNER, fill, edge, StrokeKind::Inside);
        focus_ring(ui, rect, theme::CARD_CORNER, &response);

        let place =
            Rect::from_center_size(pos2(rect.left() + 42.0, rect.center().y), vec2(60.0, 60.0));
        let mut left = ui.new_child(UiBuilder::new().max_rect(place));
        let texture = self
            .images
            .of_mod(&summary.id, self.library.as_deref(), Some(shop));
        mod_icon(&mut left, texture, summary.id.as_str(), 60.0);

        let layout = Layout::right_to_left(Align::Center);
        let room = rect.shrink2(vec2(14.0, 0.0));
        let mut right = ui.new_child(UiBuilder::new().max_rect(room).layout(layout));
        self.get_button(&mut right, summary);
        let end = right.min_rect().left() - 14.0;

        let line = |top: f32, height: f32| {
            let corner = pos2(rect.left() + 86.0, rect.top() + top);
            Rect::from_min_size(corner, vec2((end - corner.x).max(40.0), height))
        };
        let layout = Layout::left_to_right(Align::Center);
        let mut head = ui.new_child(UiBuilder::new().max_rect(line(9.0, 22.0)).layout(layout));
        theme::compact(&mut head);
        head.set_clip_rect(head.clip_rect().intersect(line(5.0, 30.0)));
        let label = |ui: &mut Ui, text: RichText| {
            ui.add(egui::Label::new(text).selectable(false));
        };
        label(&mut head, RichText::new(name).font(theme::title(17.0)));
        let authors = format!("by {}", summary.authors.join(", "));
        label(&mut head, RichText::new(authors).color(theme::MUTED));

        let font = theme::body(14.0);
        let about = &summary.description;
        line_at(ui, line(31.0, 20.0), about, font, theme::TEXT, Align::Min);

        let mut foot = ui.new_child(UiBuilder::new().max_rect(line(55.0, 24.0)).layout(layout));
        theme::compact(&mut foot);
        foot.set_clip_rect(foot.clip_rect().intersect(line(53.0, 30.0)));
        side_mark(&mut foot, summary.side);
        trust_badge(&mut foot, summary.trust);
        let fits = compatibility(shop, &summary.id, summary, build);
        compatibility_badge(&mut foot, fits);
        let numbers = RichText::new(numbers(summary)).color(theme::MUTED);
        label(&mut foot, numbers.font(theme::body(13.0)));

        if response.clicked() {
            self.actions.push(Action::OpenMod(summary.id.clone()));
        }
    }

    /// Without a look at the page, for whoever knows the mod already. It asks before it installs.
    fn get_button(&mut self, ui: &mut Ui, summary: &ModSummary) {
        let id = &summary.id;
        let installed = self.installed(id);
        let has_update = installed.is_some_and(|m| summary.latest > m.locked.version);
        if installed.is_some() && !has_update {
            let text = RichText::new("Installed").font(theme::title(15.0));
            ui.add(egui::Label::new(text.color(theme::GOOD)).selectable(false));
            let (rect, _) = ui.allocate_exact_size(vec2(17.0, 17.0), Sense::hover());
            Icon::Check.paint(ui.painter(), rect, theme::GOOD);
            return;
        }
        let (text, icon, action) = if has_update {
            ("Update", Icon::Download, Action::Update(id.clone()))
        } else {
            let (text, icon) = self.get_words(id, &summary.latest);
            (text, icon, Action::Install(id.clone(), None))
        };
        let name = format!("{text} {}", summary.name);
        let button = Button::new(text).icon(icon).name(&name);
        if ui.add(button).clicked() {
            self.actions.push(action);
        }
    }
}

impl App {
    /// How to call the way to get a mod. What another instance has is not downloaded again.
    pub(crate) fn get_words(&self, id: &ModId, version: &Version) -> (&'static str, Icon) {
        if self.is_stored(id, version) {
            ("Add to instance", Icon::Plus)
        } else {
            ("Install", Icon::Download)
        }
    }
}

fn offer_id(id: &ModId) -> Id {
    Id::new(("offer", id))
}

fn numbers(summary: &ModSummary) -> String {
    let age = ago(summary.updated, SystemTime::now());
    match summary.downloads {
        Some(downloads) => {
            let downloads = count(downloads as usize, "download", "downloads");
            format!("{} \u{00b7} {age} \u{00b7} {downloads}", summary.latest)
        }
        None => format!("{} \u{00b7} {age}", summary.latest),
    }
}

fn compatibility<'a>(
    shop: &'a Shop,
    id: &ModId,
    summary: &ModSummary,
    build: Option<&str>,
) -> Option<&'a Compatibility> {
    shop.games.checked(id, &summary.latest, build?)
}

/// Every word has to appear somewhere. Matches in the name come first, then the chosen order.
fn find<'a>(shop: &'a Shop, state: &State, build: Option<&str>) -> Vec<&'a ModSummary> {
    let search = state.search.to_lowercase();
    let words: Vec<&str> = search.split_whitespace().collect();
    let mut found: Vec<&ModSummary> = shop
        .mods
        .iter()
        .filter(|summary| state.tags.iter().all(|tag| summary.tags.contains(tag)))
        .filter(|summary| {
            !state.only_fitting
                || matches!(
                    compatibility(shop, &summary.id, summary, build),
                    Some(Compatibility::Works)
                )
        })
        .filter(|summary| {
            let ModSummary {
                id,
                name,
                description,
                authors,
                tags,
                ..
            } = summary;
            let all = format!(
                "{name} {id} {description} {} {}",
                authors.join(" "),
                tags.join(" ")
            );
            let all = all.to_lowercase();
            words.iter().all(|word| all.contains(word))
        })
        .collect();
    match state.order {
        Order::Updated => found.sort_by_key(|summary| Reverse(summary.updated)),
        Order::Downloads => found.sort_by_key(|summary| Reverse(summary.downloads)),
        Order::Name => found.sort_by_key(|summary| summary.name.to_lowercase()),
    }
    if !words.is_empty() {
        found.sort_by_key(|summary| {
            let name = summary.name.to_lowercase();
            !words.iter().all(|word| name.contains(word))
        });
    }
    found
}

pub fn ago(time: Timestamp, now: SystemTime) -> String {
    let days = now
        .duration_since(time.into())
        .unwrap_or_default()
        .as_secs()
        / 86_400;
    let days = days as usize;
    match days {
        0 => "today".to_owned(),
        1 => "yesterday".to_owned(),
        2..=30 => format!("{days} days ago"),
        31..=364 => format!("{} ago", count(days / 30, "month", "months")),
        _ => format!("{} ago", count(days / 365, "year", "years")),
    }
}

/// Name and value under each other, for the side of a page.
pub fn fact(ui: &mut Ui, name: &str, value: &str) {
    ui.label(RichText::new(name).small().color(theme::MUTED));
    ui.add(egui::Label::new(value).wrap());
    ui.add_space(2.0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn ages_read_naturally() {
        let now = UNIX_EPOCH + Duration::from_secs(1_800_000_000);
        for (days, expected) in [
            (0, "today"),
            (1, "yesterday"),
            (30, "30 days ago"),
            (31, "1 month ago"),
            (90, "3 months ago"),
            (400, "1 year ago"),
        ] {
            let time = Timestamp::from(now - Duration::from_secs(days * 86_400 + 10));
            assert_eq!(ago(time, now), expected);
        }
        // The clock of the registry may be ahead.
        assert_eq!(
            ago(Timestamp::from(now + Duration::from_secs(99)), now),
            "today"
        );
    }
}
