//! The pause menu's pages and cursor (Esc in Play), as `engine/pause_menu.py`.
//!
//! UI-free: the app draws a [`PauseMenu`] and feeds it keys and clicks; what
//! an item does is an [`Act`] the app carries out (resume, open a page, leave
//! Play, ...). A page is a title and its items; an item either acts, opens a
//! sub-page, or is a slider. Every sub-page ends with Back, and Esc goes back
//! one page -- from the first page it closes the menu.

/// What activating an item asks the app to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    Resume,
    /// To the game's own menu, a GUI.
    GameMenu,
    /// Build and open a sub-page.
    Open(PageKind),
    SaveSlot(u8),
    LoadSlot(u8),
    /// A window mode of Settings > Play Modes > Display Mode.
    VideoMode(usize),
    /// Leave Play for the editor.
    Exit,
    /// Kiosk mode's Quit, answered Yes: leave it and Play.
    QuitGame,
    /// Go up one page (every sub-page's last row).
    Back,
}

/// The menu's sub-pages (`_pause_*_page`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PageKind {
    Save,
    Load,
    Options,
    Video,
    /// Kiosk mode's "Quit game and return to editor?".
    Quit,
}

/// A slider's setting (`[Audio] sound_volume` / `music_volume`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SliderKey {
    Sound,
    Music,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Slider {
    pub key: SliderKey,
    pub value: i32,
    pub low: i32,
    pub high: i32,
    pub step: i32,
}

impl Slider {
    /// `slider_fraction`.
    pub fn fraction(&self) -> f32 {
        if self.high > self.low {
            (self.value.clamp(self.low, self.high) - self.low) as f32 / (self.high - self.low) as f32
        } else {
            0.0
        }
    }
}

/// One row of a page.
#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub act: Option<Act>,
    pub slider: Option<Slider>,
    pub enabled: bool,
    /// Drawn marked: the current choice of a set.
    pub checked: bool,
}

impl Item {
    pub fn act(label: impl Into<String>, act: Act) -> Item {
        Item { label: label.into(), act: Some(act), slider: None, enabled: true, checked: false }
    }
    pub fn slider(label: impl Into<String>, key: SliderKey, value: i32, low: i32, high: i32, step: i32) -> Item {
        Item {
            label: label.into(),
            act: None,
            slider: Some(Slider { key, value: value.clamp(low, high), low, high, step }),
            enabled: true,
            checked: false,
        }
    }
    pub fn enabled(mut self, on: bool) -> Item {
        self.enabled = on;
        self
    }
    pub fn checked(mut self, on: bool) -> Item {
        self.checked = on;
        self
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Page {
    pub title: String,
    pub items: Vec<Item>,
}

impl Page {
    pub fn new(title: impl Into<String>, items: Vec<Item>) -> Page {
        Page { title: title.into(), items }
    }
}

/// A stack of pages with a selected row on each.
#[derive(Clone, Debug)]
pub struct PauseMenu {
    stack: Vec<(Page, usize)>,
    /// One line under the title ("Saved to Slot 1"), cleared on page change.
    pub notice: String,
}

impl PauseMenu {
    pub fn new(root: Page) -> PauseMenu {
        let mut m = PauseMenu { stack: vec![(root, 0)], notice: String::new() };
        m.skip_disabled(1);
        m
    }

    pub fn page(&self) -> &Page {
        &self.stack.last().expect("a page").0
    }

    pub fn selected(&self) -> usize {
        self.stack.last().expect("a page").1
    }

    pub fn select(&mut self, index: usize) {
        if index < self.page().items.len() {
            self.stack.last_mut().expect("a page").1 = index;
        }
    }

    pub fn depth(&self) -> usize {
        self.stack.len()
    }

    pub fn item(&self) -> &Item {
        &self.page().items[self.selected()]
    }

    fn skip_disabled(&mut self, step: isize) {
        let n = self.page().items.len();
        for _ in 0..n {
            if self.item().enabled {
                return;
            }
            let i = (self.selected() as isize + step).rem_euclid(n as isize) as usize;
            self.stack.last_mut().expect("a page").1 = i;
        }
    }

    /// Up / Down: the next enabled row, round the end.
    pub fn move_by(&mut self, step: isize) {
        let n = self.page().items.len() as isize;
        let mut i = self.selected() as isize;
        for _ in 0..n {
            i = (i + step).rem_euclid(n);
            if self.page().items[i as usize].enabled {
                self.stack.last_mut().expect("a page").1 = i as usize;
                return;
            }
        }
    }

    /// Open `page` below the current one; it gains a Back row.
    pub fn push(&mut self, mut page: Page) {
        page.items.push(Item::act("Back", Act::Back));
        self.stack.push((page, 0));
        self.skip_disabled(1);
        self.notice.clear();
    }

    /// Go up one page. False on the first page (the caller closes).
    pub fn back(&mut self) -> bool {
        if self.stack.len() == 1 {
            return false;
        }
        self.stack.pop();
        self.notice.clear();
        true
    }

    /// Run the selected (or `index`) row. Back is done here; anything else
    /// is returned for the app (an `Open` asks it to build and `push` the
    /// page). A disabled row or a slider does nothing.
    pub fn activate(&mut self, index: Option<usize>) -> Option<Act> {
        if let Some(i) = index {
            self.select(i);
        }
        let item = self.item();
        if !item.enabled {
            return None;
        }
        match item.act {
            Some(Act::Back) => {
                self.back();
                None
            }
            other => other,
        }
    }

    /// Left / Right: step the selected slider; its key and new value.
    pub fn adjust(&mut self, direction: i32) -> Option<(SliderKey, i32)> {
        let i = self.selected();
        let item = &mut self.stack.last_mut().expect("a page").0.items[i];
        let s = item.slider.as_mut().filter(|_| item.enabled)?;
        s.value = (s.value.clamp(s.low, s.high) + s.step * direction).clamp(s.low, s.high);
        Some((s.key, s.value))
    }

    /// A click on row `index`'s bar at `fraction` of its width: the value
    /// there, to the slider's step (`set_slider_fraction`).
    pub fn set_fraction(&mut self, index: usize, fraction: f32) -> Option<(SliderKey, i32)> {
        self.select(index);
        let item = &mut self.stack.last_mut().expect("a page").0.items[index];
        let s = item.slider.as_mut().filter(|_| item.enabled)?;
        let f = fraction.clamp(0.0, 1.0) as f64;
        let value = s.low as f64 + f * (s.high - s.low) as f64;
        let stepped = ((value / s.step as f64).round() as i32) * s.step;
        s.value = stepped.clamp(s.low, s.high);
        Some((s.key, s.value))
    }
}

/// How far the paused frame is shrunk before it is drawn back at full size
/// (`ViewPause.PAUSE_BLUR_FACTOR`): the backdrop's blur.
pub const BLUR_FACTOR: u32 = 16;
/// Seconds the backdrop takes to fade in, and out again.
pub const FADE_SECONDS: f32 = 1.0;

/// The pause menu's backdrop from a frame (RGBA8, `w`x`h`), as
/// `ViewPause._blurred_backdrop`: each pixel of a `factor`-times smaller
/// picture is the mean of a `factor` x `factor` block (`shrink_image`: a
/// last row or column too few to fill a block is dropped), then scaled
/// smoothly (bilinear) to a quarter of the frame. Drawn stretched over the
/// view with linear filtering, it is an even blur from one grab: the world
/// is paused while it shows.
pub fn blurred_backdrop(rgba: &[u8], w: u32, h: u32, factor: u32) -> (Vec<u8>, u32, u32) {
    let f = factor.max(1) as usize;
    let (w, h) = (w as usize, h as usize);
    let (sw, sh) = ((w / f).max(1), (h / f).max(1));
    let (fx, fy) = (f.min(w), f.min(h));
    let mut small = vec![0u8; sw * sh * 4];
    let n = (fx * fy) as u32;
    for by in 0..sh {
        for bx in 0..sw {
            let mut sum = [0u32; 4];
            for y in by * fy..by * fy + fy {
                let row = &rgba[(y * w + bx * fx) * 4..(y * w + bx * fx + fx) * 4];
                for px in row.chunks_exact(4) {
                    for c in 0..4 {
                        sum[c] += px[c] as u32;
                    }
                }
            }
            let o = (by * sw + bx) * 4;
            for c in 0..4 {
                small[o + c] = ((sum[c] + n / 2) / n) as u8;
            }
        }
    }
    let (ow, oh) = ((w / 4).max(1), (h / 4).max(1));
    let mut out = vec![0u8; ow * oh * 4];
    let sample = |x: usize, y: usize, c: usize| small[(y * sw + x) * 4 + c] as f32;
    for y in 0..oh {
        let v = ((y as f32 + 0.5) * sh as f32 / oh as f32 - 0.5).clamp(0.0, (sh - 1) as f32);
        let (y0, ty) = (v.floor() as usize, v.fract());
        let y1 = (y0 + 1).min(sh - 1);
        for x in 0..ow {
            let u = ((x as f32 + 0.5) * sw as f32 / ow as f32 - 0.5).clamp(0.0, (sw - 1) as f32);
            let (x0, tx) = (u.floor() as usize, u.fract());
            let x1 = (x0 + 1).min(sw - 1);
            for c in 0..4 {
                let top = sample(x0, y0, c) * (1.0 - tx) + sample(x1, y0, c) * tx;
                let bottom = sample(x0, y1, c) * (1.0 - tx) + sample(x1, y1, c) * tx;
                out[(y * ow + x) * 4 + c] = (top * (1.0 - ty) + bottom * ty).round() as u8;
            }
        }
    }
    (out, ow as u32, oh as u32)
}

/// The backdrop's fade (`_pause_fade_level`): from `from` to `to` over
/// [`FADE_SECONDS`], `t` seconds after it started.
pub fn fade_level(from: f32, to: f32, t: f32) -> f32 {
    let k = if FADE_SECONDS <= 0.0 { 1.0 } else { (t / FADE_SECONDS).clamp(0.0, 1.0) };
    from + (to - from) * k
}

#[cfg(test)]
mod tests {
    use super::*;

    fn root() -> Page {
        Page::new(
            "Paused",
            vec![
                Item::act("Resume", Act::Resume),
                Item::act("Save Game", Act::Open(PageKind::Save)),
                Item::act("Load Game", Act::Open(PageKind::Load)).enabled(false),
                Item::act("Options", Act::Open(PageKind::Options)),
                Item::act("Exit to Editor", Act::Exit),
            ],
        )
    }

    /// As `tests` of engine/pause_menu.py: moving skips disabled rows and
    /// wraps; a sub-page gains Back; Back and Esc go up; the first page's
    /// Esc is the caller's to close.
    #[test]
    fn navigates_as_python() {
        let mut m = PauseMenu::new(root());
        assert_eq!(m.selected(), 0);
        m.move_by(1);
        assert_eq!(m.item().label, "Save Game");
        m.move_by(1);
        assert_eq!(m.item().label, "Options", "the disabled row is skipped");
        m.move_by(1);
        m.move_by(1);
        assert_eq!(m.item().label, "Resume", "wraps");
        m.move_by(-1);
        assert_eq!(m.item().label, "Exit to Editor");
        assert_eq!(m.activate(Some(2)), None, "a disabled row does nothing");
        assert_eq!(m.activate(Some(3)), Some(Act::Open(PageKind::Options)));
        m.push(Page::new(
            "Options",
            vec![
                Item::slider("Sound", SliderKey::Sound, 100, 0, 100, 5),
                Item::slider("Music", SliderKey::Music, 40, 0, 100, 5),
            ],
        ));
        assert_eq!(m.depth(), 2);
        assert_eq!(m.page().items.last().unwrap().label, "Back");
        assert_eq!(m.adjust(1), Some((SliderKey::Sound, 100)), "clamped");
        assert_eq!(m.adjust(-1), Some((SliderKey::Sound, 95)));
        assert_eq!(m.set_fraction(1, 0.62), Some((SliderKey::Music, 60)), "to the step");
        assert_eq!(m.page().items[1].slider.as_ref().unwrap().fraction(), 0.6);
        assert_eq!(m.activate(Some(2)), None, "Back is done by the menu");
        assert_eq!(m.depth(), 1);
        assert!(!m.back(), "the first page: the caller closes");
        m.notice = "Saved to Slot 1".into();
        m.push(Page::new("Save Game", vec![]));
        assert!(m.notice.is_empty(), "a page change clears the notice");
    }

    #[test]
    fn a_page_of_disabled_rows_lands_on_back() {
        let mut m = PauseMenu::new(root());
        m.push(Page::new("Load Game", vec![Item::act("Slot 1    Empty", Act::LoadSlot(1)).enabled(false)]));
        assert_eq!(m.item().label, "Back");
    }

    #[test]
    fn the_backdrop_is_block_means_scaled_to_a_quarter() {
        // 64x32: left half black, right half white, so 4x2 blocks of 16.
        let (w, h) = (64u32, 32u32);
        let mut rgba = Vec::new();
        for _y in 0..h {
            for x in 0..w {
                let v = if x < 32 { 0 } else { 255 };
                rgba.extend([v, v, v, 255]);
            }
        }
        let (out, ow, oh) = blurred_backdrop(&rgba, w, h, BLUR_FACTOR);
        assert_eq!((ow, oh), (16, 8));
        let px = |x: usize, y: usize| out[(y * 16 + x) * 4];
        assert_eq!(px(0, 0), 0, "the far left stays black");
        assert_eq!(px(15, 7), 255, "the far right stays white");
        assert!(px(7, 3) > 0 && px(8, 3) < 255, "the edge between is soft");
        assert!(px(7, 3) < px(8, 3));
        assert!(out.chunks_exact(4).all(|p| p[3] == 255));
        // A frame smaller than a block is one pixel's mean.
        let (one, w1, h1) = blurred_backdrop(&[10, 20, 30, 255, 30, 40, 50, 255], 2, 1, 16);
        assert_eq!((w1, h1), (1, 1));
        assert_eq!(&one[..3], &[20, 30, 40]);
        assert_eq!(fade_level(0.0, 1.0, 0.5), 0.5);
        assert_eq!(fade_level(1.0, 0.0, 3.0), 0.0);
    }
}
