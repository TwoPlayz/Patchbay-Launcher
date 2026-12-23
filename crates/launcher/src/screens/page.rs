//! Everything about one mod.

use super::browse::{ago, fact};
use super::scrolled;
use crate::app::{Action, App, Page};
use crate::backend::Details;
use crate::icons::Icon;
use crate::widgets::{
    Button, card, compatibility_badge, count, icon_button, internet_line, link, mod_icon, muted,
    problem_card, prose, section, side_badge, size, trust_badge, waiting,
};
use crate::{focus, theme};
use eframe::egui::{self, Align, Layout, RichText, Ui, vec2};
use patchbay_core::registry::{Trust, VersionEntry};
use patchbay_core::{ModId, Version, internet, sandbox};
use std::time::SystemTime;

/// Older ones are rarely needed and would make the page long.
const VERSIONS_SHOWN: usize = 8;

impl App {
    pub(crate) fn mod_page(&mut self, ui: &mut Ui) {
        // It goes back when the frame is drawn, unless another page was opened meanwhile.
        let Some(page) = self.page.take() else { return };
        ui.horizontal(|ui| {
            let back = ui.add(Button::new("Back").icon(Icon::Back).quiet());
            focus::start(&back);
            if back.clicked() {
                self.actions.push(Action::ClosePage);
            }
            if let Some(instance) = self.shown_instance() {
                muted(ui, format!("Instance \u{201c}{}\u{201d}", instance.name));
            }
        });
        scrolled(ui, |ui| match &page.details {
            None => waiting(ui, "Loading the page"),
            Some(Err(problem)) => problem_card(ui, problem, |ui| {
                if ui.add(Button::new("Try again").small()).clicked() {
                    self.actions.push(Action::OpenMod(page.id.clone()));
                }
            }),
            Some(Ok(details)) => self.page_contents(ui, &page, details),
        });
        self.page = Some(page);
    }

    fn page_contents(&mut self, ui: &mut Ui, page: &Page, details: &Details) {
        self.page_head(ui, details);
        ui.add_space(10.0);
        self.advisory(ui, details);
        // Side by side if there is room for both.
        let width = ui.available_width();
        let side = if width > 860.0 { 300.0 } else { 236.0 };
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 24.0;
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.set_width(width - side - 24.0);
                page.readme.show(ui);
            });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                theme::compact(ui);
                ui.set_width(side);
                self.page_side(ui, details);
            });
        });
    }

    fn page_head(&mut self, ui: &mut Ui, details: &Details) {
        let manifest = &details.manifest;
        let id = &details.id;
        let entry = details
            .versions
            .iter()
            .find(|v| v.manifest.version == manifest.version);
        let trust = entry.map_or(Trust::Local, |entry| entry.trust);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 18.0;
            let texture = self
                .images
                .of_mod(id, self.library.as_deref(), self.shop.as_deref());
            mod_icon(ui, texture, id.as_str(), 96.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                let name = RichText::new(&manifest.name).font(theme::title(27.0));
                ui.add(egui::Label::new(name).wrap());
                muted(ui, format!("by {}", manifest.authors.join(", ")));
                ui.add(egui::Label::new(&manifest.description).wrap());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = vec2(6.0, 6.0);
                    trust_badge(ui, trust);
                    if let Some(entry) = entry {
                        let build = self.build();
                        let games = self.shop.as_ref().map(|shop| &shop.games);
                        let fits = games
                            .zip(build.as_ref())
                            .and_then(|(games, build)| games.compatibility(entry, build));
                        compatibility_badge(ui, fits);
                    }
                    side_badge(ui, manifest.side);
                });
                ui.add_space(4.0);
                self.main_button(ui, details, trust);
            });
        });
    }

    fn main_button(&mut self, ui: &mut Ui, details: &Details, trust: Trust) {
        let id = &details.id;
        ui.horizontal_wrapped(|ui| {
            let Some(installed) = self.installed(id).cloned() else {
                let is_revoked = self.revoked(id, &details.manifest.version).is_some();
                if trust != Trust::Local && !is_revoked {
                    let (text, icon) = self.get_words(id, &details.manifest.version);
                    let install = Button::new(text).icon(icon).primary();
                    let install = ui.add(install);
                    focus::start(&install);
                    if install.clicked() {
                        self.actions.push(Action::Install(id.clone(), None));
                    }
                }
                return;
            };
            let version = &installed.locked.version;
            let update = self
                .shop
                .as_ref()
                .and_then(|shop| shop.update_for(&installed))
                .cloned();
            if let Some(newer) = update {
                let text = format!("Update to {newer}");
                let update = ui.add(Button::new(&text).icon(Icon::Download).primary());
                focus::start(&update);
                if update.clicked() {
                    self.actions.push(Action::Update(id.clone()));
                }
            }
            let state = if installed.locked.enabled {
                "Installed"
            } else {
                "Installed, but off"
            };
            ui.colored_label(theme::GOOD, format!("{state}: {version}"));
            if installed.wanted.is_some() {
                if ui
                    .add(Button::new("Remove").icon(Icon::Trash).quiet())
                    .clicked()
                {
                    self.actions.push(Action::Remove(id.clone()));
                }
            } else {
                muted(ui, format!("Needed by {}", installed.needed_by.join(", ")));
            }
        });
    }

    fn revoked(&self, id: &ModId, version: &Version) -> Option<&str> {
        let advisories = &self.shop.as_ref()?.advisories;
        advisories
            .find(id, version)
            .map(|advisory| advisory.reason.as_str())
    }

    /// Withdrawn versions, if the player has one of them.
    fn advisory(&mut self, ui: &mut Ui, details: &Details) {
        let installed = self
            .installed(&details.id)
            .map(|installed| &installed.locked.version);
        let version = installed.unwrap_or(&details.manifest.version);
        let Some(reason) = self.revoked(&details.id, version) else {
            return;
        };
        let edge = theme::stroke(1.0, theme::BAD);
        crate::widgets::framed(ui, theme::BACKGROUND, edge, |ui| {
            let title = RichText::new(format!("Version {version} was withdrawn"));
            ui.label(title.font(theme::title(16.0)).color(theme::BAD));
            ui.label(reason);
            muted(ui, "Patchbay does not start the game with it.");
        });
        ui.add_space(10.0);
    }

    fn page_side(&mut self, ui: &mut Ui, details: &Details) {
        let manifest = &details.manifest;
        card(ui, |ui| {
            section(ui, "What it can do");
            muted(
                ui,
                match manifest.code {
                    Some(_) => sandbox::FOR_PLAYERS,
                    None => "It contains no code, only content.",
                },
            );
            if let Some(internet) = internet::describe(manifest.hosts()) {
                internet_line(ui, &internet);
            }
        });
        let relations = [
            ("Needs", manifest.dependencies.keys().collect::<Vec<_>>()),
            ("Works together with", manifest.optional.keys().collect()),
            ("Does not work with", manifest.conflicts.keys().collect()),
        ];
        if relations.iter().any(|(_, ids)| !ids.is_empty()) {
            card(ui, |ui| {
                for (title, ids) in relations.iter().filter(|(_, ids)| !ids.is_empty()) {
                    section(ui, title);
                    for id in ids {
                        self.related(ui, id);
                    }
                }
                for conflict in manifest.conflicts.values() {
                    if let Some(reason) = &conflict.reason {
                        prose(ui, reason, theme::body(13.5), theme::MUTED);
                    }
                }
            });
        }
        if !details.versions.is_empty() {
            card(ui, |ui| {
                section(ui, "Versions");
                for entry in details.versions.iter().take(VERSIONS_SHOWN) {
                    self.version(ui, &details.id, entry);
                }
                if details.versions.len() > VERSIONS_SHOWN {
                    let more = details.versions.len() - VERSIONS_SHOWN;
                    muted(
                        ui,
                        format!("and {}", count(more, "older one", "older ones")),
                    );
                }
            });
        }
        card(ui, |ui| {
            section(ui, "About");
            fact(ui, "Id", details.id.as_str());
            if let Some(license) = &manifest.license {
                fact(ui, "Licence", license);
            }
            if !manifest.tags.is_empty() {
                fact(ui, "Tags", &manifest.tags.join(", "));
            }
            if let Some(website) = &manifest.website {
                let link = link(ui, "Website of the author").on_hover_text(website);
                if link.clicked() {
                    ui.ctx().open_url(egui::OpenUrl::new_tab(website));
                }
            }
        });
    }

    fn related(&mut self, ui: &mut Ui, id: &ModId) {
        let offered = self.shop.as_ref().and_then(|shop| shop.find(id));
        let name = offered.map_or(id.as_str(), |summary| &summary.name);
        let is_installed = self.installed(id).is_some();
        ui.horizontal_wrapped(|ui| {
            if link(ui, name).on_hover_text(id.as_str()).clicked() {
                self.actions.push(Action::OpenMod(id.clone()));
            }
            if is_installed {
                ui.colored_label(theme::GOOD, "installed");
            }
        });
    }

    fn version(&mut self, ui: &mut Ui, id: &ModId, entry: &VersionEntry) {
        let version = &entry.manifest.version;
        let is_installed = self
            .installed(id)
            .is_some_and(|m| m.locked.version == *version);
        let is_revoked = self.revoked(id, version).is_some();
        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
            if !is_installed && !is_revoked && !entry.yanked {
                let name = format!("Install version {version}");
                if icon_button(ui, Icon::Download, &name).clicked() {
                    self.actions
                        .push(Action::Install(id.clone(), Some(version.clone())));
                }
            }
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.y = 1.0;
                let color = if is_installed {
                    theme::GOOD
                } else {
                    theme::TEXT
                };
                ui.label(
                    RichText::new(version.to_string())
                        .font(theme::title(15.0))
                        .color(color),
                );
                let age = ago(entry.published, SystemTime::now());
                let note = match (is_revoked, entry.yanked, is_installed) {
                    (true, ..) => "withdrawn".to_owned(),
                    (_, true, _) => "no longer offered".to_owned(),
                    (.., true) => "installed".to_owned(),
                    _ => size(entry.size),
                };
                ui.label(
                    RichText::new(format!("{age} \u{00b7} {note}"))
                        .small()
                        .color(theme::MUTED),
                );
            });
        });
    }
}
