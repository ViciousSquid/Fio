//! A cutscene's images over the Play view, under its message lines
//! (`engine/cutscene_image_overlay.py`).
//!
//! The files are read and decoded on a thread as the cutscene starts, not
//! when they are first shown (Python; the picture would stall on a large
//! one). An image that is needed sooner is waited for. One that cannot be
//! read is left out, with a line on the console.

use std::path::Path;
use std::sync::mpsc::{Receiver, TryRecvError};

use egui::{pos2, vec2, Color32, Painter, Rect, TextureHandle, TextureOptions};
use fio_app::asset_thumbs::{shrink, Picture};
use fio_sim::cutscene_images::image_rect;
use fio_sim::pictures::Held;
use fio_sim::session::PlaySession;

enum Load {
    Going(Receiver<Option<(Picture, Held)>>),
    /// The texture and the size of the file's picture (a texture may be
    /// smaller than that).
    Done(Option<(TextureHandle, [u32; 2], Held)>),
}

struct Shown {
    image: String,
    placement: String,
    size: f64,
    opacity: f64,
}

#[derive(Default)]
pub(crate) struct CutsceneImages {
    /// The cutscene the files are of (`CutsceneRuntime::images`).
    serial: Option<u64>,
    files: Vec<(String, Load)>,
    shown: Vec<Shown>,
}

/// The image at `path`, decoded.
fn decode(assets: &mut fio_sim::assets::Assets, path: &str) -> Option<(Picture, Held)> {
    let bytes = assets.bytes(path)?;
    // A .tga says nothing of itself: only its name does.
    let image = if path.to_lowercase().ends_with(".tga") {
        fio_sim::pictures::load_as(&bytes, image::ImageFormat::Tga)
    } else {
        fio_sim::pictures::load(&bytes)
    };
    let image = image.ok()?.into_rgba8();
    let (w, h) = image.dimensions();
    let held = fio_sim::pictures::hold(image.len())?;
    let rgba = image.into_raw();
    Some((Picture { w, h, rgba }, held))
}

impl CutsceneImages {
    /// The hand-off's read: what shows now, and a new cutscene's files.
    pub(crate) fn read(&mut self, s: &PlaySession, root: &Path) {
        self.shown.clear();
        let running = s.cutscene.images();
        let serial = running.map(|(serial, _)| serial);
        if serial != self.serial {
            self.serial = serial;
            self.files.clear();
            if let Some((_, images)) = running.filter(|(_, i)| !i.is_empty()) {
                self.load(images.iter().map(|e| e.image.as_str()), root);
            }
        }
        for (e, opacity) in s.cutscene.visible_images() {
            let (image, placement) = (e.image.clone(), e.placement.clone());
            self.shown.push(Shown {
                image,
                placement,
                size: e.size,
                opacity,
            });
        }
    }

    fn load<'a>(&mut self, images: impl Iterator<Item = &'a str>, root: &Path) {
        let mut work = Vec::new();
        for image in images {
            if self.files.iter().any(|f| f.0 == image) {
                continue;
            }
            let (tx, rx) = std::sync::mpsc::channel();
            self.files.push((image.to_string(), Load::Going(rx)));
            work.push((image.to_string(), tx));
        }
        let root = root.to_path_buf();
        std::thread::spawn(move || {
            let mut assets = fio_sim::assets::Assets::new(&root);
            for (image, tx) in work {
                if tx.send(decode(&mut assets, &image)).is_err() {
                    return; // The cutscene is over.
                }
            }
        });
    }

    /// `CutsceneImageOverlay.paint` over the view `rect`.
    pub(crate) fn draw(&mut self, painter: &Painter, rect: Rect) {
        // (A file that has come is given to the card before it is needed.)
        for (image, load) in &mut self.files {
            let Load::Going(rx) = load else { continue };
            let needed = self.shown.iter().any(|s| s.image == *image);
            let picture = match rx.try_recv() {
                Ok(p) => p,
                Err(TryRecvError::Empty) if needed => rx.recv().unwrap_or(None),
                Err(TryRecvError::Empty) => continue,
                Err(TryRecvError::Disconnected) => None,
            };
            if picture.is_none() {
                println!(
                    "[Cutscene] WARNING: image '{}' refused at playback: it cannot be read",
                    fio_format::user_files::said(image)
                );
            }
            *load = Load::Done(picture.map(|(p, held)| {
                let size = [p.w, p.h];
                let edge = painter.ctx().input(|i| i.max_texture_side) as u32;
                let p = shrink(p, edge);
                let pixels =
                    egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.rgba);
                let name = format!("cutscene:{image}");
                (
                    painter
                        .ctx()
                        .load_texture(name, pixels, TextureOptions::LINEAR),
                    size,
                    held,
                )
            }));
        }
        let view = [rect.width() as u32, rect.height() as u32];
        for s in &self.shown {
            let file = self.files.iter().find(|f| f.0 == s.image);
            let Some((_, Load::Done(Some((texture, size, _))))) = file else {
                continue;
            };
            let alpha = (s.opacity * 255.0).round() as u8;
            if s.placement == "fullscreen" {
                painter.rect_filled(rect, 0.0, Color32::from_black_alpha(alpha));
            }
            let [x, y, w, h] = image_rect(&s.placement, s.size, *size, view).map(|v| v as f32);
            let at = Rect::from_min_size(rect.min + vec2(x, y), vec2(w, h));
            let whole = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            painter.image(texture.id(), at, whole, Color32::from_white_alpha(alpha));
        }
    }
}
