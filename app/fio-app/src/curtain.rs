//! What hides a game from when its package is opened until its own menu is up:
//! Fio's picture of the start-up splash, on black, over the 3D view. (Without
//! it one sees for a moment what the first PlayerStart looks at.) A game
//! without a menu of its own has no curtain.
use crate::App;
use egui::{pos2, vec2, Color32, Rect};
use std::time::{Duration, Instant};

pub(crate) struct Curtain {
    picture: Option<egui::TextureHandle>,
    /// Frames of play so far without anything being loaded, and since when.
    frames: u32,
    since: Option<Instant>,
}

/// A game says in its first ticks whether it has a menu; and one whose menu
/// never comes is not hidden for longer than [`LONGEST`].
const SETTLED: u32 = 12;
const LONGEST: Duration = Duration::from_secs(20);

/// Whether the curtain goes up: `menu` is whether the game has a menu of its
/// own and, if so, whether that is up.
fn goes_up(menu: Option<bool>, frames: u32, for_: Duration) -> bool {
    match menu {
        Some(up) => up || for_ > LONGEST,
        None => frames > SETTLED,
    }
}

impl App {
    /// A game package starts, as the game alone.
    pub(crate) fn curtain_down(&mut self) {
        self.curtain = Some(Curtain { picture: None, frames: 0, since: None });
    }

    /// Draws the curtain, while there is one, over all but the loading panel.
    pub(crate) fn draw_curtain(&mut self, ctx: &egui::Context) {
        let Some(c) = &mut self.curtain else { return };
        let Some(s) = self.session.as_ref().filter(|_| self.kiosk.on) else {
            // (Play ended, or never began.)
            if self.loading.is_none() {
                self.curtain = None;
            }
            return;
        };
        if self.loading.is_none() {
            c.frames += 1;
            let since = *c.since.get_or_insert_with(Instant::now);
            let menu = s.has_own_menu().then(|| !s.escape_opens_gui(0));
            if goes_up(menu, c.frames, since.elapsed()) {
                self.curtain = None;
                return;
            }
        }
        if c.picture.is_none() {
            let mut assets = fio_sim::assets::Assets::new(&self.root);
            let image = assets.bytes("assets/splash.png").and_then(|b| fio_sim::pictures::load(&b).ok());
            c.picture = image.map(|i| {
                let i = i.to_rgba8();
                let size = [i.width() as usize, i.height() as usize];
                let i = egui::ColorImage::from_rgba_unmultiplied(size, &i.into_raw());
                ctx.load_texture("curtain", i, egui::TextureOptions::LINEAR)
            });
        }
        ctx.request_repaint();
        let window = ctx.content_rect();
        let layer = egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("curtain"));
        let p = ctx.layer_painter(layer);
        p.rect_filled(window, 0.0, Color32::BLACK);
        if let Some(t) = &c.picture {
            let fits = ((window.width() - 24.0) / t.resolution_vec2().x).clamp(0.1, 1.0);
            let at = Rect::from_center_size(window.center(), t.resolution_vec2() * fits);
            let all = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
            p.image(t.id(), at, all, Color32::WHITE);
        }
    }

    /// Where the loading panel, `size` large, has its middle: below the
    /// curtain's picture, if that is there.
    pub(crate) fn loading_at(&self, window: Rect, size: egui::Vec2) -> egui::Pos2 {
        let down = self.curtain.as_ref().and_then(|c| c.picture.as_ref()).map_or(0.0, |t| {
            let most = (window.height() - size.y) / 2.0 - 8.0;
            (t.resolution_vec2().y / 2.0 + 24.0 + size.y / 2.0).min(most)
        });
        window.center() + vec2(0.0, down.max(0.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_goes_up_with_the_games_menu() {
        let short = Duration::from_secs(1);
        // Until the menu is up, but not for ever.
        assert!(!goes_up(Some(false), 500, short) && goes_up(Some(true), 1, short));
        assert!(goes_up(Some(false), 1, Duration::from_secs(21)));
        // No menu will come.
        assert!(!goes_up(None, 3, short) && goes_up(None, 13, short));
    }
}
