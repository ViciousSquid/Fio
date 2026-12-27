//! The images a cutscene shows (`engine/cutscene_images.py`): the one rule
//! for where they may come from, the canonical `image` event, how much of
//! it shows at a time and where on the screen. The Cutscene Wizard, the
//! runtime (`crate::cutscene`) and the Play view all ask here.
//!
//! An event names an `assets/...` file: a loose one or a member of an
//! archive. (A played package's: with packages.)

use std::path::Path;

use fio_json::{Map, Value};
use fio_logic::pystr::{py_repr, py_str};

use crate::cutscene::number;

/// `cutscene_images.IMAGE_SUFFIXES`, `PLACEMENTS`.
pub const IMAGE_SUFFIXES: [&str; 5] = [".png", ".jpg", ".jpeg", ".bmp", ".tga"];
pub const PLACEMENTS: [&str; 10] = [
    "fullscreen",
    "center",
    "top",
    "bottom",
    "left",
    "right",
    "top_left",
    "top_right",
    "bottom_left",
    "bottom_right",
];

fn string(s: &str) -> Value {
    Value::Str(s.to_string())
}

/// `_structural(path)`: the `assets/...` form of a path, by its text alone.
fn structural(path: &Value) -> Result<String, String> {
    let Value::Str(path) = path else {
        return Err("the image path must be text".into());
    };
    let raw = path.trim();
    if raw.is_empty() {
        return Err("no image chosen".into());
    }
    if raw.chars().any(|c| (c as u32) < 32) {
        return Err("the image path holds control characters".into());
    }
    if raw.starts_with("//") || raw.starts_with("\\\\") {
        return Err("a network path is not an asset".into());
    }
    if let Some((scheme, _)) = raw.split_once(':') {
        let mut c = scheme.chars();
        let word = c.next().is_some_and(|c| c.is_ascii_alphabetic())
            && c.all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c));
        if word && scheme.len() == 1 {
            return Err("an absolute path (another drive) is not an asset".into());
        }
        if word {
            return Err("a URL is not an asset".into());
        }
    }
    let text = raw.replace('\\', "/");
    if text.starts_with('/') {
        return Err("an absolute path is not an asset; use assets/...".into());
    }
    let parts: Vec<&str> = text.split('/').collect();
    if parts.contains(&"..") {
        return Err("'..' may not climb out of assets/".into());
    }
    let parts: Vec<&str> = parts
        .into_iter()
        .filter(|p| !p.is_empty() && *p != ".")
        .collect();
    if parts.len() < 2 || parts[0] != "assets" {
        return Err("the image must be inside the assets/ folder".into());
    }
    let norm = parts.join("/");
    if !is_image(&norm) {
        return Err(format!(
            "not a supported image ({})",
            IMAGE_SUFFIXES.join(", ")
        ));
    }
    Ok(norm)
}

pub fn is_image(path: &str) -> bool {
    let lower = path.to_lowercase();
    IMAGE_SUFFIXES.iter().any(|s| lower.ends_with(s))
}

/// `validate_cutscene_image`, for the project's own assets: `exists` says
/// whether an `assets/...` path names a loose file or an archive's member.
pub fn validate(
    path: &Value,
    root: &Path,
    exists: &mut dyn FnMut(&str) -> bool,
) -> Result<String, String> {
    let norm = structural(path)?;
    let folder = root.join("assets");
    let real = fio_format::user_files::in_project(root, &norm).canonicalize();
    if let (Ok(real), Ok(folder)) = (&real, folder.canonicalize()) {
        if !real.starts_with(folder) {
            return Err("the image resolves outside the assets/ folder".into());
        }
    }
    if exists(&norm) {
        Ok(norm)
    } else {
        Err(format!("'{norm}' is not in the assets/ folder"))
    }
}

/// `normalise_image_event(event)`, or why it is refused.
pub fn image_event(
    event: &Map,
    root: &Path,
    exists: &mut dyn FnMut(&str) -> bool,
) -> Result<Map, String> {
    let image = validate(event.get("image").unwrap_or(&Value::Null), root, exists)?;
    let of = |k: &str, d: f64| number(event.get(k), d);
    let duration = of("duration", 3.0).max(0.05);
    let (mut fade_in, mut fade_out) = (of("fade_in", 0.0).max(0.0), of("fade_out", 0.0).max(0.0));
    if fade_in + fade_out > duration {
        let scale = duration / (fade_in + fade_out);
        (fade_in, fade_out) = (fade_in * scale, fade_out * scale);
    }
    let placement = event
        .get("placement")
        .filter(|v| v.truthy())
        .map_or("center".into(), py_str)
        .trim()
        .to_lowercase();
    let placement = if PLACEMENTS.contains(&placement.as_str()) {
        placement
    } else {
        "center".into()
    };
    let r4 = |v: f64| Value::Float(fio_geometry::py::py_round(v, 4));
    Ok(fields(vec![
        ("time", Value::Float(of("time", 0.0).max(0.0))),
        ("type", string("image")),
        ("image", string(&image)),
        ("duration", r4(duration)),
        ("fade_in", r4(fade_in)),
        ("fade_out", r4(fade_out)),
        ("placement", string(&placement)),
        ("size", r4(of("size", 0.5).clamp(0.05, 1.0))),
    ]))
}

fn fields(rows: Vec<(&str, Value)>) -> Map {
    let mut out = Map::new();
    for (k, v) in rows {
        out.insert(k, v);
    }
    out
}

/// `filter_image_events`: image events made canonical, those refused left
/// out with a word to `warn`.
pub fn filter_image_events(
    events: &[Map],
    root: &Path,
    exists: &mut dyn FnMut(&str) -> bool,
    source: &str,
    warn: &mut dyn FnMut(String),
) -> Vec<Map> {
    let mut kept = Vec::new();
    for e in events {
        if e.get("type").and_then(Value::as_str) != Some("image") {
            kept.push(e.clone());
            continue;
        }
        match image_event(e, root, exists) {
            Ok(e) => kept.push(e),
            Err(why) => {
                let place = if source.is_empty() {
                    String::new()
                } else {
                    format!(" in '{source}'")
                };
                warn(format!(
                    "dropped image event{place} ({}): {why}",
                    py_repr(e.get("image").unwrap_or(&Value::Null))
                ));
            }
        }
    }
    kept
}

/// One canonical `image` event of a running cutscene.
#[derive(Clone, Debug, PartialEq)]
pub struct ImageEvent {
    pub time: f64,
    pub image: String,
    pub duration: f64,
    pub fade_in: f64,
    pub fade_out: f64,
    pub placement: String,
    pub size: f64,
}

impl ImageEvent {
    /// Of an event [`image_event`] made.
    pub fn of(e: &Map) -> ImageEvent {
        let word = |k: &str, d: &str| e.get(k).and_then(Value::as_str).unwrap_or(d).to_string();
        ImageEvent {
            time: number(e.get("time"), 0.0),
            image: word("image", ""),
            duration: number(e.get("duration"), 3.0),
            fade_in: number(e.get("fade_in"), 0.0),
            fade_out: number(e.get("fade_out"), 0.0),
            placement: word("placement", "center"),
            size: number(e.get("size"), 0.5),
        }
    }

    /// `image_opacity(event, elapsed)`: how much of it shows, 0 to 1.
    pub fn opacity(&self, elapsed: f64) -> f64 {
        let local = elapsed - self.time;
        if local < 0.0 || local >= self.duration {
            return 0.0;
        }
        let mut alpha = 1.0f64;
        if self.fade_in > 0.0 && local < self.fade_in {
            alpha = alpha.min(local / self.fade_in);
        }
        if self.fade_out > 0.0 && local > self.duration - self.fade_out {
            alpha = alpha.min((self.duration - local) / self.fade_out);
        }
        alpha.clamp(0.0, 1.0)
    }
}

/// `image_rect(placement, size, ...)`: `[x, y, w, h]` of an image in a view,
/// its proportions kept. Fullscreen fits the view; the others are `size` of
/// its height, never wider than it.
pub fn image_rect(placement: &str, size: f64, image: [u32; 2], view: [u32; 2]) -> [i64; 4] {
    let [iw, ih] = image.map(|v| v.max(1) as f64);
    let [vw, vh] = view.map(|v| v.max(1) as f64);
    let round = |v: f64| fio_geometry::py::py_round(v, 0) as i64;
    let full = placement == "fullscreen";
    let scale = if full {
        (vw / iw).min(vh / ih)
    } else {
        (size * vh / ih).min(vw / iw)
    };
    let (w, h) = (round(iw * scale).max(1), round(ih * scale).max(1));
    let margin = if full { 0 } else { round(vh * 0.04) };
    let (vw, vh) = (vw as i64, vh as i64);
    let mut x = (vw - w).div_euclid(2);
    let mut y = (vh - h).div_euclid(2);
    if placement.contains("left") {
        x = margin;
    } else if placement.contains("right") {
        x = vw - w - margin;
    }
    if placement.starts_with("top") {
        y = margin;
    } else if placement.starts_with("bottom") {
        y = vh - h - margin;
    }
    [x.min(vw - w).max(0), y.min(vh - h).max(0), w, h]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event(text: &str) -> Map {
        let v = fio_json::parse(text).unwrap();
        v.as_object().unwrap().clone()
    }

    #[test]
    fn an_image_keeps_its_proportions_and_stays_in_the_view() {
        let view = [1280, 720];
        // The whole view as far as its shape allows, in the middle.
        let full = |image| image_rect("fullscreen", 0.5, image, view);
        assert_eq!(full([640, 480]), [160, 0, 960, 720]);
        assert_eq!(full([1001, 3]), [0, 358, 1280, 4]);
        // Half as high as the view, a margin of a 25th of it from the edge.
        let at = |placement| image_rect(placement, 0.5, [640, 480], view);
        assert_eq!(at("center"), [400, 180, 480, 360]);
        assert_eq!(at("top_left"), [29, 29, 480, 360]);
        assert_eq!(at("bottom_right"), [771, 331, 480, 360]);
        assert_eq!(at("bottom"), [400, 331, 480, 360]);
        // One too wide is as wide as the view, and no margin pushes it out.
        let wide = image_rect("left", 1.0, [4000, 100], view);
        assert_eq!(wide, [0, 344, 1280, 32]);
        assert_eq!(
            image_rect("top", 0.5, [0, 0], [0, 0]),
            [0, 0, 1, 1],
            "nothing in nothing"
        );
    }

    #[test]
    fn it_fades_in_and_out() {
        let e = ImageEvent::of(&event(
            r#"{"time": 2, "duration": 4, "fade_in": 1, "fade_out": 2}"#,
        ));
        for (elapsed, shows) in [
            (1.9, 0.0),
            (2.0, 0.0),
            (2.5, 0.5),
            (3.5, 1.0),
            (5.0, 0.5),
            (6.0, 0.0),
        ] {
            assert_eq!(e.opacity(elapsed), shows, "at {elapsed}");
        }
    }

    #[test]
    fn only_an_image_of_the_assets_is_shown() {
        let root = std::env::temp_dir();
        let read = |text: &str| image_event(&event(text), &root, &mut |p| p == "assets/a/b.png");
        for path in [
            "",
            "assets/none.png",
            "assets/a/b.txt",
            "maps/a.png",
            "assets/../a.png",
            "/assets/a/b.png",
            "C:/a.png",
            "http://a/b.png",
            "//there/assets/a/b.png",
        ] {
            assert!(
                read(&format!(r#"{{"image": "{path}"}}"#)).is_err(),
                "{path}"
            );
        }
        assert!(read(r#"{"image": 3}"#).is_err());
        // What is odd is put right: fades longer than it lasts, a place there
        // is not, a size beyond the view.
        let e = read(
            r#"{"image": " assets\\a/./b.png ", "time": -1, "duration": 2,
                "fade_in": 3, "fade_out": 1, "placement": "Middle", "size": 9}"#,
        );
        let e = ImageEvent::of(&e.unwrap());
        assert_eq!((e.image.as_str(), e.time), ("assets/a/b.png", 0.0));
        assert_eq!((e.duration, e.fade_in, e.fade_out), (2.0, 1.5, 0.5));
        assert_eq!((e.placement.as_str(), e.size), ("center", 1.0));
    }
}
