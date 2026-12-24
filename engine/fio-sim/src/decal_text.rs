//! A decal's words and tint as its settings say them: the fonts it can be
//! drawn in (a GUI's too), the two lettering colours, the tint. Shared by
//! the property panel, the GUI editor, the renderer and the I/O inputs
//! (`SetFont`, `SetTextColor`, `SetTint`).
//!
//! Python reference: `engine/decal_text.py` (`FONTS`, `font_names`,
//! `font_name`, `text_colour`), `engine/decal_table.py::tint_of`.

use fio_json::Value;

/// `decal_text.FONTS`: the fonts listed first, by name, and their files
/// under `assets/fonts`.
pub const FONTS: [(&str, &str); 6] = [
    ("Fio UI", "editor/FioUI-Regular.ttf"),
    ("Fio UI Bold", "editor/FioUI-Bold.ttf"),
    ("Rushford Clean", "Rushfordclean-rgz89.otf"),
    ("O.K. Retro", "O.K.Retro.otf"),
    ("Hornet Display", "HornetDisplay-Regular.ttf"),
    ("LCD AT&T Phone Time/Date", "LCDAT&TPhoneTimeDate.ttf"),
];

/// `decal_text.font_names`: [`FONTS`], then every other font file under
/// `root/assets/fonts` (not `editor/`) named as it names itself (family,
/// and its style unless Regular), sorted without case.
pub fn font_names(root: &std::path::Path) -> Vec<String> {
    let own = FONTS.iter().map(|(n, _)| n.to_string());
    own.chain(other_fonts(root).into_iter().map(|(n, _)| n)).collect()
}

/// `_other_fonts`: the names and files (under `assets/fonts`) of the font
/// files that are not in [`FONTS`]: loose, the user's own, a pack's and the
/// played package's (the last two Rust only).
pub fn other_fonts(root: &std::path::Path) -> Vec<(String, String)> {
    let mut others: Vec<(String, String)> = Vec::new();
    let mut assets = crate::assets::Assets::new(root);
    let mut files = Vec::new();
    fn walk(assets: &mut crate::assets::Assets, below: &str, depth: usize, out: &mut Vec<String>) {
        for name in assets.list(&format!("assets/fonts/{below}")) {
            let rel = format!("{below}{name}");
            let lower = rel.to_lowercase();
            if lower.ends_with(".ttf") || lower.ends_with(".otf") {
                out.push(rel);
            } else if depth < 8 && rel != "editor" {
                walk(assets, &format!("{rel}/"), depth + 1, out);
            }
        }
    }
    walk(&mut assets, "", 0, &mut files);
    files.sort();
    for f in files {
        let lower = f.to_lowercase();
        if !(lower.ends_with(".ttf") || lower.ends_with(".otf"))
            || f.starts_with("editor/")
            || FONTS.iter().any(|(_, p)| *p == f)
        {
            continue;
        }
        let Some(data) = assets.bytes(&format!("assets/fonts/{f}")) else {
            continue;
        };
        let Ok(face) = ttf_parser::Face::parse(&data, 0) else {
            continue;
        };
        let name_of = |id: u16| {
            face.names()
                .into_iter()
                .find(|n| n.name_id == id && n.is_unicode())
                .and_then(|n| n.to_string())
        };
        let Some(family) = name_of(ttf_parser::name_id::FAMILY) else {
            continue;
        };
        let style = name_of(ttf_parser::name_id::SUBFAMILY).unwrap_or_default();
        let name = if style.is_empty() || style == "Regular" {
            family
        } else {
            format!("{family} {style}")
        };
        if !name.is_empty() && !FONTS.iter().any(|(n, _)| *n == name) && !others.iter().any(|(n, _)| *n == name) {
            others.push((name, f));
        }
    }
    others.sort_by_key(|(n, _)| n.to_lowercase());
    others
}

/// `font_file(name)`: the file (under `assets/fonts`) font `name` is drawn
/// from; `others` is [`other_fonts`].
pub fn font_file(value: Option<&Value>, others: &[(String, String)]) -> String {
    let own = FONTS.iter().map(|(n, f)| (n.to_string(), f.to_string()));
    let all: Vec<(String, String)> = own.chain(others.iter().cloned()).collect();
    let names: Vec<String> = all.iter().map(|(n, _)| n.clone()).collect();
    let name = font_name(value, &names);
    all.into_iter().find(|(n, _)| *n == name).map(|(_, f)| f).unwrap_or_default()
}

/// `_load_font(name)`: the font's file, else Fio UI's, as `read` makes it of
/// the path of one (under the project); None when it makes nothing of either.
pub fn load_font<T>(root: &std::path::Path, name: &str, mut read: impl FnMut(&str) -> Option<T>) -> Option<T> {
    let others = other_fonts_cached(root);
    let file = font_file(Some(&Value::Str(name.into())), &others);
    [file.as_str(), FONTS[0].1].iter().find_map(|f| read(&format!("assets/fonts/{f}")))
}

type Fonts = std::sync::Arc<Vec<(String, String)>>;

/// [`other_fonts`], read once per project and set of archives
/// (`_other_fonts`' cache): a package played brings its own.
pub fn other_fonts_cached(root: &std::path::Path) -> Fonts {
    use std::sync::Mutex;
    static FOUND: Mutex<Option<(std::path::PathBuf, u64, Fonts)>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    let now = fio_format::asset_archive::generation();
    match &*found {
        Some((at, seen, fonts)) if at == root && *seen == now => fonts.clone(),
        _ => {
            let fonts = Fonts::new(other_fonts(root));
            *found = Some((root.to_path_buf(), now, fonts.clone()));
            fonts
        }
    }
}

/// [`font_names`], by the same cache.
pub fn font_names_cached(root: &std::path::Path) -> Vec<String> {
    let own = FONTS.iter().map(|(n, _)| n.to_string());
    own.chain(other_fonts_cached(root).iter().map(|(n, _)| n.clone())).collect()
}

/// `decal_text.font_name`: `name` as one of `names` (any case), else the
/// default (the first).
pub fn font_name(value: Option<&Value>, names: &[String]) -> String {
    let name = value.and_then(Value::as_str).map(str::trim).unwrap_or("");
    names
        .iter()
        .find(|n| *n == name)
        .or_else(|| {
            names
                .iter()
                .find(|n| n.to_lowercase() == name.to_lowercase())
        })
        .or(names.first())
        .cloned()
        .unwrap_or_default()
}

/// `decal_text.text_colour(name)`: Black or White, any case; black for
/// anything else.
pub fn text_colour(name: &str) -> &'static str {
    if name.trim().eq_ignore_ascii_case("white") {
        "White"
    } else {
        "Black"
    }
}

/// `tint_of(value)`.
pub fn tint_of(value: Option<&Value>) -> [f64; 3] {
    const WHITE: [f64; 3] = [1.0; 3];
    let numbers: Option<Vec<f64>> = match value {
        None | Some(Value::Null) => return WHITE,
        Some(Value::Str(s)) => {
            let s = s.trim();
            if let Some(hex) = s.strip_prefix('#') {
                return match (hex.len(), u32::from_str_radix(hex, 16)) {
                    (6, Ok(n)) => [16, 8, 0].map(|k| (n >> k & 255) as f64 / 255.0),
                    _ => WHITE,
                };
            }
            s.replace(',', " ")
                .split_whitespace()
                .map(|t| t.parse().ok())
                .collect()
        }
        Some(v) => v
            .as_array()
            .and_then(|a| a.iter().map(fio_geometry::py::py_float).collect()),
    };
    match numbers.as_deref() {
        Some([r, g, b, ..]) if [r, g, b].iter().all(|v| v.is_finite()) => {
            let k = if [r, g, b].iter().any(|v| **v > 1.0) {
                255.0
            } else {
                1.0
            };
            [r, g, b].map(|v| (v / k).clamp(0.0, 1.0))
        }
        _ => WHITE,
    }
}
