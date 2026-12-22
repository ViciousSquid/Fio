//! The GUI Editor's picture of a layout: baked by [`Baker`], as the 3D view
//! and Play bake it, on a thread of its own, so a drag keeps up with the
//! pointer whatever the canvas costs to draw. One bake is in the works at a
//! time and only the newest layout waits for it.
//!
//! Python reference: `GuiCanvas._current_bake` / `_anim_image`: the still
//! elements in one picture, each animated one in its own, which the canvas
//! moves.

use crate::gui_bake::{Baker, Picture};
use fio_json::Map;
use fio_sim::gui::{self, ElementView};
use fio_sim::gui_edit;
use std::sync::mpsc::{channel, Receiver, Sender};

/// What one bake shows.
#[derive(Clone, Debug, PartialEq)]
pub struct Scene {
    pub layout: Map,
    pub views: Vec<ElementView>,
    /// The clock its GIFs are drawn at.
    pub now: f64,
}

/// A layout's pictures.
pub struct Baked {
    pub scene: Scene,
    pub still: Picture,
    /// Each animated element shown now, by index.
    pub moving: Vec<(usize, Picture)>,
    /// A terminal's still in inverse video (what the player's aim lights).
    pub inverse: Option<Picture>,
    /// When one of its GIFs is at its next frame.
    pub next: Option<f64>,
}

/// Bake `scene`: its still elements, then each moving one.
pub fn bake(baker: &mut Baker, scene: Scene) -> Baked {
    let Scene { layout, views, now } = &scene;
    baker.now = *now;
    let films = baker.films(layout, views);
    let next = films
        .iter()
        .filter_map(|p| p.film.get_or_init(|| crate::gui_film::decode(&p.bytes)).as_ref())
        .map(|f| now + f.wait(*now))
        .min_by(f64::total_cmp);
    let on = layout.get("enabled").map_or(true, fio_json::Value::truthy);
    let mut stills = views.clone();
    let mut moving = Vec::new();
    for (i, e) in gui::elements(layout).iter().enumerate() {
        let (Some(e), Some(v)) = (e.as_object(), views.get(i)) else {
            continue;
        };
        if !v.shown || !gui_edit::is_animated(e) {
            continue;
        }
        stills[i].shown = false;
        if let Some(p) = baker.bake_element(layout, i, v).filter(|_| on) {
            moving.push((i, p));
        }
    }
    let still = baker.bake(layout, &stills);
    let inverse = gui::is_terminal(layout).then(|| {
        let (ink, _) = Baker::phosphor(layout);
        let mut p = still.clone();
        for px in p.px.chunks_exact_mut(4) {
            for k in 0..3 {
                px[k] = px[k].abs_diff(ink[k]);
            }
        }
        p
    });
    Baked {
        scene,
        still,
        moving,
        inverse,
        next,
    }
}

/// The baking thread of one canvas; it ends with this.
pub struct CanvasBaker {
    ask: Sender<Scene>,
    made: Receiver<Baked>,
    /// The scene on the thread, and the one to send after it.
    busy: Option<Scene>,
    next: Option<Scene>,
    /// The scene last taken.
    held: Option<Scene>,
}

impl CanvasBaker {
    pub fn new(root: &std::path::Path) -> CanvasBaker {
        let (ask, asked) = channel::<Scene>();
        let (give, made) = channel();
        let root = root.to_path_buf();
        std::thread::Builder::new()
            .name("fio-gui-canvas".into())
            .spawn(move || {
                let mut baker = Baker::new(&root);
                while let Ok(scene) = asked.recv() {
                    if give.send(bake(&mut baker, scene)).is_err() {
                        return;
                    }
                }
            })
            .expect("a thread for the GUI Editor's canvas");
        CanvasBaker {
            ask,
            made,
            busy: None,
            next: None,
            held: None,
        }
    }

    /// Show `scene`: nothing to do when it is what was last asked for.
    pub fn show(&mut self, scene: Scene) {
        let last = self
            .next
            .as_ref()
            .or(self.busy.as_ref())
            .or(self.held.as_ref());
        if last == Some(&scene) {
            return;
        }
        if self.busy.is_some() {
            self.next = Some(scene);
        } else {
            self.send(scene);
        }
    }

    fn send(&mut self, scene: Scene) {
        if self.ask.send(scene.clone()).is_ok() {
            self.busy = Some(scene);
        }
    }

    /// The pictures finished since the last call, if any.
    pub fn take(&mut self) -> Option<Baked> {
        let b = self.made.try_recv().ok()?;
        self.held = self.busy.take();
        if let Some(n) = self.next.take() {
            self.send(n);
        }
        Some(b)
    }

    /// Whether a bake is still to come.
    pub fn working(&self) -> bool {
        self.busy.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scene(style: &str, n: i64) -> Scene {
        let text = format!(
            r#"{{"size": [200, 100], "style": "{style}", "bezel": false, "elements": [
                {{"type": "image", "image": "@dot", "rect": [10, 10, 40, 40]}},
                {{"type": "image", "image": "@block", "tint": [255, 0, 0], "rect": [60, {n}, 40, 40]}},
                {{"type": "image", "image": "@dot", "rect": [120, 10, 40, 60], "animation": "scroll_up"}}]}}"#
        );
        let layout = fio_json::parse(&text).unwrap().as_object().unwrap().clone();
        let views = gui::resolve(&layout, &gui::NoLookup);
        Scene { layout, views, now: 0.0 }
    }

    #[test]
    fn moving_elements_are_pictures_of_their_own() {
        let mut baker = Baker::new(&fio_sim::assets::default_project_root());
        let b = bake(&mut baker, scene("modern", 10));
        assert_eq!((b.still.w, b.still.h), (200, 100));
        assert_eq!(b.moving.len(), 1);
        assert_eq!(
            (b.moving[0].0, b.moving[0].1.w, b.moving[0].1.h),
            (2, 40, 60)
        );
        let at = |p: &Picture, x: u32, y: u32| p.px[((y * p.w + x) * 4) as usize..][..4].to_vec();
        assert_eq!(at(&b.still, 30, 30)[0], 255, "the still dot");
        assert_eq!(
            at(&b.still, 140, 40),
            [22, 26, 32, 255],
            "nothing where the moving one goes"
        );
        assert_eq!(at(&b.moving[0].1, 20, 30), [255; 4]);
        assert_eq!(at(&b.moving[0].1, 1, 1)[3], 0, "on transparency");
        assert!(b.inverse.is_none());
        let t = bake(&mut baker, scene("terminal", 10));
        let (s, i) = (at(&t.still, 5, 5), at(t.inverse.as_ref().unwrap(), 5, 5));
        assert_eq!(i[1], s[1].abs_diff(255));
        assert!(at(&t.moving[0].1, 20, 30)[3] > 200);
    }

    #[test]
    fn only_the_newest_layout_waits() {
        let mut c = CanvasBaker::new(&fio_sim::assets::default_project_root());
        for n in 0..50 {
            c.show(scene("modern", n));
            c.show(scene("modern", n));
        }
        let mut got = Vec::new();
        while c.working() {
            match c.take() {
                Some(b) => got.push(b.scene),
                None => std::thread::yield_now(),
            }
        }
        assert_eq!(got.len(), 2, "the first and the last");
        assert_eq!(got[1], scene("modern", 49));
        c.show(scene("modern", 49));
        assert!(!c.working(), "shown already");
    }
}
