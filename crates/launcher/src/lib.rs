//! The Patchbay desktop app for players.
//!
//! `patchbay-core` does the work. This crate asks it from worker threads ([`jobs`]), keeps what it
//! answered ([`app`]) and draws it ([`screens`]). Two traits mark where the outside world begins:
//! [`platform::Platform`] for Steam and the game, [`prepare::Prepare`] for analysing a new build of
//! the game and checking mods against it. The demo mode ([`demo`]) replaces both.

pub mod app;
pub mod backend;
mod control;
pub mod demo;
mod dialogs;
mod focus;
pub mod from_game;
mod icons;
mod images;
mod jobs;
mod keyboard;
pub mod link;
pub mod logo;
mod markdown;
pub mod pads;
pub mod platform;
pub mod prepare;
mod screens;
mod theme;
pub mod updates;
mod watch;
mod widgets;

use app::App;
use backend::Backend;
use eframe::egui;

/// Opens the window and returns when it is closed.
pub fn run(backend: Backend, link: Option<String>) -> eframe::Result {
    const ICON: u32 = 128;
    let icon = egui::IconData {
        rgba: logo::pixels(ICON),
        width: ICON,
        height: ICON,
    };
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("Patchbay")
            .with_icon(icon)
            .with_inner_size([1120.0, 740.0])
            .with_min_inner_size([820.0, 560.0]),
        centered: true,
        ..Default::default()
    };
    eframe::run_native(
        "Patchbay",
        options,
        Box::new(move |context| {
            Ok(Box::new(App::new(
                &context.egui_ctx,
                backend,
                link.as_deref(),
            )))
        }),
    )
}
