//! One picture to choose by, its name under it: the characters of Settings >
//! Appearance, and of a GUI's buttons ([`fio_sim::gui::character_of`]). Those
//! not chosen are faint, less so under the pointer; the chosen one is framed
//! and walks at the game's pace.

use std::collections::HashMap;
use std::time::Duration;

use egui::{
    pos2, vec2, Align2, Color32, FontId, Painter, Rect, Stroke, StrokeKind, TextureHandle,
    TextureOptions,
};
use fio_sim::play_camera::WALK_FPS;

use crate::monster_looks::{Look, BEAT_RATE};

pub const BACK: [u8; 3] = [0x55, 0x56, 0x60];
/// How plain one is that is not chosen: at rest, and under the pointer.
pub const FAINT: [f32; 2] = [0.65, 0.85];
/// Round the picture, and under it for the name.
pub const ROOM: [f32; 2] = [4.0, 20.0];

/// The room under it for a name in letters of `size`.
pub fn room_for(size: f32) -> f32 {
    if size > 24.0 { size + 6.0 } else { ROOM[1] }
}
/// A portrait's size.
pub const PORTRAIT: [u32; 2] = [160, 240];

/// How a tile is drawn, in points.
pub struct Style {
    /// The frame of the chosen one, of the one under the pointer, of others.
    pub mark: Color32,
    pub hover: Color32,
    pub border: Color32,
    pub font: FontId,
    /// Times the size it has in Settings.
    pub scale: f32,
    /// Room under the picture, in that scale: [`ROOM`]'s.
    pub under: f32,
    /// 1, or less while it comes in.
    pub strength: f32,
}

/// Draws one in `r`. `lift`: how far up its picture is (a flyer's bobbing).
pub fn paint(
    painter: &Painter,
    r: Rect,
    picture: Option<&TextureHandle>,
    lift: f32,
    name: &str,
    [chosen, hovered]: [bool; 2],
    s: &Style,
) {
    let (mut p, k) = (painter.clone(), s.scale);
    let faint = if chosen {
        1.0
    } else {
        FAINT[usize::from(hovered)]
    };
    if faint * s.strength < 1.0 {
        p.multiply_opacity(faint * s.strength);
    }
    p.rect_filled(r, 0.0, Color32::from_rgb(BACK[0], BACK[1], BACK[2]));
    let [round, under] = [ROOM[0] * k, s.under * k];
    let area = Rect::from_min_max(r.min + vec2(round, round), r.max - vec2(round, under));
    if let Some(t) = picture {
        let size = t.resolution_vec2();
        let fit = (area.width() / size.x).min(area.height() / size.y);
        let at = Rect::from_center_size(area.center() - vec2(0.0, lift * k), size * fit);
        p.with_clip_rect(area.intersect(p.clip_rect())).image(
            t.id(),
            at,
            Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
            Color32::WHITE,
        );
    }
    p.text(
        pos2(r.center().x, r.max.y - (under - 9.0 * k)),
        Align2::CENTER_CENTER,
        name,
        s.font.clone(),
        Color32::WHITE,
    );
    let (w, c) = match (chosen, hovered) {
        (true, _) => (3.0, s.mark),
        (_, true) => (2.0, s.hover),
        _ => (2.0, s.border),
    };
    p.rect_stroke(r, 0.0, Stroke::new(w * k, c), StrokeKind::Inside);
}

/// How long one takes to its new place in a carousel, in seconds.
const SLIDE: f64 = 0.22;

/// Tiles on their way: a character that is shown in another tile than before
/// slides there, growing or shrinking to its size, and a new one fades in. So
/// a row of buttons whose characters a game moves on by one is a carousel.
#[derive(Default)]
pub struct Slides(HashMap<(usize, String), Slide>);

struct Slide {
    from: Option<Rect>,
    to: Rect,
    since: f64,
    seen: f64,
}

impl Slide {
    /// Where it is at `now`, and how much of it is there.
    fn at(&self, now: f64) -> (Rect, f32) {
        let t = ((now - self.since) / SLIDE).clamp(0.0, 1.0) as f32;
        let t = t * t * (3.0 - 2.0 * t);
        match self.from {
            Some(from) => (
                Rect::from_min_max(from.min.lerp(self.to.min, t), from.max.lerp(self.to.max, t)),
                1.0,
            ),
            None => (self.to, t),
        }
    }
}

impl Slides {
    /// Where the character `who` of the player at `place` is to be drawn, of
    /// which the tile is at `to`; how much of it is there; and whether it is
    /// still on its way.
    pub fn place(&mut self, place: usize, who: &str, to: Rect, now: f64) -> (Rect, f32, bool) {
        let s = self.0.entry((place, who.to_string())).or_insert(Slide {
            from: None,
            to,
            since: now,
            seen: now,
        });
        if s.to != to {
            let (from, _) = s.at(now);
            (s.from, s.to, s.since) = (Some(from), to, now);
        }
        s.seen = now;
        let (at, strength) = s.at(now);
        (at, strength, now - s.since < SLIDE)
    }

    /// Those that `place` no longer showed at `now` are forgotten.
    pub fn end(&mut self, place: usize, now: f64) {
        self.0.retain(|k, s| k.0 != place || s.seen == now);
    }
}

/// The step the chosen one is on at `time`, and how long until the next.
pub fn step(time: f64) -> (usize, Duration) {
    let at = time * WALK_FPS;
    let wait = ((1.0 - at.fract()) / WALK_FPS).max(0.01);
    (at as usize % 4, Duration::from_secs_f64(wait))
}

/// The same for `look`, whose wings may beat faster than others walk.
pub fn step_of(look: &Look, time: f64) -> (usize, Duration) {
    if !look.beats() {
        return step(time);
    }
    let at = time * BEAT_RATE;
    let wait = ((1.0 - at.fract()) / BEAT_RATE).max(0.01);
    (at as usize, Duration::from_secs_f64(wait))
}

/// The picture of a step (`None`: standing still), and how far up it is.
pub fn pose(look: &Look, step: Option<usize>) -> (String, f32) {
    match step {
        None => ("idle".into(), 0.0),
        Some(n) if look.beats() => (format!("{}{}", fio_sim::character::BEAT, n + 1), 0.0),
        Some(n) if look.flies() => {
            let mouth = if n < 2 { "idle" } else { "shoot" };
            (mouth.into(), [0.0, 3.0, 5.0, 3.0][n % 4])
        }
        Some(n) => (format!("walk_{}", n + 1), 0.0),
    }
}

/// `look`'s portrait as a texture.
pub fn portrait(
    ctx: &egui::Context,
    root: &std::path::Path,
    look: &Look,
    pose: &str,
    size: [u32; 2],
) -> Option<TextureHandle> {
    let img = look.portrait(root, pose, size, size[0] == size[1] && !look.flies())?;
    let size = [img.width() as usize, img.height() as usize];
    let img = egui::ColorImage::from_rgba_unmultiplied(size, &img);
    Some(ctx.load_texture("character", img, TextureOptions::LINEAR))
}

/// Portraits made so far.
#[derive(Default)]
pub struct Portraits(
    HashMap<(Look, String), Option<TextureHandle>>,
    /// How many pictures the beat of a flyer's wings has.
    HashMap<Look, usize>,
);

impl Portraits {
    pub fn get(
        &mut self,
        ctx: &egui::Context,
        root: &std::path::Path,
        look: &Look,
        pose: &str,
    ) -> Option<TextureHandle> {
        // (A beat of wings, from the first again after the last.)
        let beat = pose.strip_prefix(fio_sim::character::BEAT);
        let pose = match beat
            .and_then(|n| n.parse::<usize>().ok())
            .filter(|n| *n > 0)
        {
            Some(n) => {
                let pictures = *self.1.entry(*look).or_insert_with(|| look.beat_of(root));
                format!(
                    "{}{}",
                    fio_sim::character::BEAT,
                    1 + (n - 1) % pictures.max(1)
                )
            }
            None => pose.to_string(),
        };
        let made = self.0.entry((*look, pose.clone()));
        made.or_insert_with(|| {
            // One whose pictures are not there is a plain flyer.
            let made = portrait(ctx, root, look, &pose, PORTRAIT);
            made.or_else(|| portrait(ctx, root, &look.or_plain(|_| false), "idle", PORTRAIT))
        })
        .clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_character_slides_to_its_new_tile_and_a_new_one_fades_in() {
        let tile = |x: f32, w: f32| Rect::from_min_size(pos2(x, 0.0), vec2(w, w * 1.5));
        let mut s = Slides::default();
        assert_eq!(
            s.place(0, "A", tile(0.0, 100.0), 1.0),
            (tile(0.0, 100.0), 0.0, true)
        );
        s.end(0, 1.0);
        assert_eq!(
            s.place(0, "A", tile(0.0, 100.0), 2.0),
            (tile(0.0, 100.0), 1.0, false)
        );
        // The other tile is larger; halfway it is half as much so.
        s.place(0, "A", tile(200.0, 200.0), 3.0);
        let (at, strength, moves) = s.place(0, "A", tile(200.0, 200.0), 3.0 + SLIDE / 2.0);
        assert!(
            (at.min.x - 100.0).abs() < 0.1 && (at.width() - 150.0).abs() < 0.1,
            "{at:?}"
        );
        assert!(strength == 1.0 && moves);
        assert_eq!(
            s.place(0, "A", tile(200.0, 200.0), 4.0),
            (tile(200.0, 200.0), 1.0, false)
        );
        // One that was away has no way behind it. The other player's is another's.
        s.place(1, "A", tile(0.0, 100.0), 4.0);
        s.end(0, 5.0);
        assert_eq!(s.place(0, "A", tile(0.0, 100.0), 6.0).1, 0.0);
        assert_eq!(s.place(1, "A", tile(0.0, 100.0), 6.0).1, 1.0);
    }
}
