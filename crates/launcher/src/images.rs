//! Pictures of mods, loaded when they are first seen.

use crate::backend::{Library, Shop};
use crate::jobs::Jobs;
use eframe::egui::{ColorImage, Context, TextureHandle, TextureOptions};
use patchbay_core::registry::Catalog;
use patchbay_core::{ModId, Task, files};
use std::collections::HashMap;
use std::path::PathBuf;

/// Enough for the largest place they are shown in, on a display with a scale of 175 %.
const SIZE: u32 = 168;
/// About 40 MB. Beyond that everything not visible is loaded again when needed.
const KEEP: usize = 400;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// SHA-256 of an image of the registry.
    Registry(String),
    File(PathBuf),
}

enum Picture {
    Loading,
    Ready(TextureHandle),
    Failed,
}

#[derive(Default)]
pub struct Images {
    pictures: HashMap<Source, Picture>,
    wanted: Vec<Source>,
}

impl Images {
    /// The picture, if it is there. Otherwise it will be loaded after this frame.
    pub fn get(&mut self, source: &Source) -> Option<&TextureHandle> {
        match self.pictures.get(source) {
            Some(Picture::Ready(texture)) => Some(texture),
            Some(_) => None,
            None => {
                self.wanted.push(source.clone());
                None
            }
        }
    }

    /// The picture of a mod, installed or not.
    pub fn of_mod(
        &mut self,
        id: &ModId,
        library: Option<&Library>,
        shop: Option<&Shop>,
    ) -> Option<&TextureHandle> {
        let installed = library
            .and_then(|library| {
                library
                    .mods
                    .iter()
                    .find(|installed| installed.locked.id == *id)
            })
            .and_then(|installed| installed.icon.clone())
            .map(Source::File);
        let offered = || Some(Source::Registry(shop?.find(id)?.icon.clone()));
        self.get(&installed.or_else(offered)?)
    }

    /// After a refresh the connection is better, so it is worth trying again.
    pub fn forget_failures(&mut self) {
        self.pictures
            .retain(|_, picture| !matches!(picture, Picture::Failed));
    }

    pub fn load(&mut self, jobs: &mut Jobs, catalog: Option<&Catalog>, context: &Context) {
        if self.pictures.len() > KEEP {
            self.pictures
                .retain(|_, picture| matches!(picture, Picture::Loading));
            context.request_repaint();
        }
        for source in std::mem::take(&mut self.wanted) {
            if self
                .pictures
                .insert(source.clone(), Picture::Loading)
                .is_some()
            {
                continue;
            }
            let (catalog, context) = (catalog.cloned(), context.clone());
            let load = move |task: Task| {
                let content = match &source {
                    Source::Registry(sha256) => catalog?.icon(sha256, task).ok(),
                    Source::File(path) => files::read(path).ok(),
                };
                let texture = decode(&content?)
                    .map(|image| context.load_texture("mod", image, TextureOptions::LINEAR));
                Some((source, texture))
            };
            // Without a catalog the source stays unknown here, but then no such source exists.
            jobs.start(None, load, |app, loaded| {
                if let Some((source, texture)) = loaded {
                    let picture = texture.map_or(Picture::Failed, Picture::Ready);
                    app.images.pictures.insert(source, picture);
                }
            });
        }
    }
}

/// Reads a PNG by a stranger, so it may not ask for more memory than an icon needs.
fn decode(png: &[u8]) -> Option<ColorImage> {
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 << 20);
    let cursor = std::io::Cursor::new(png);
    let mut reader = image::ImageReader::with_format(cursor, image::ImageFormat::Png);
    reader.limits(limits);
    let picture = reader.decode().ok()?.thumbnail_exact(SIZE, SIZE).to_rgba8();
    let size = [picture.width() as usize, picture.height() as usize];
    Some(ColorImage::from_rgba_unmultiplied(size, picture.as_raw()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_reasonable_pictures_are_decoded() {
        assert!(decode(&crate::logo::png(256)).is_some());
        assert!(decode(b"not a picture").is_none());
        // Claims to be 60000 pixels wide.
        let mut huge = crate::logo::png(16);
        huge[16..20].copy_from_slice(&60_000u32.to_be_bytes());
        assert!(decode(&huge).is_none());
    }
}
