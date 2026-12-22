//! A decal's words and tint as its settings say them: the fonts it can be
//! drawn in, the two lettering colours, the tint. Shared by the property
//! panel, the renderer and the I/O inputs (`SetFont`, `SetTextColor`,
//! `SetTint`).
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
/// files that are not in [`FONTS`].
pub fn other_fonts(root: &std::path::Path) -> Vec<(String, String)> {
    let mut others: Vec<(String, String)> = Vec::new();
    let dir = root.join("assets/fonts");
    let mut files = Vec::new();
    fn walk(dir: &std::path::Path, base: &std::path::Path, out: &mut Vec<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                walk(&p, base, out);
            } else if let Ok(rel) = p.strip_prefix(base) {
                out.push(rel.to_string_lossy().replace('\\', "/"));
            }
        }
    }
    walk(&dir, &dir, &mut files);
    files.sort();
    for f in files {
        let lower = f.to_lowercase();
        if !(lower.ends_with(".ttf") || lower.ends_with(".otf"))
            || f.starts_with("editor/")
            || FONTS.iter().any(|(_, p)| *p == f)
        {
            continue;
        }
        let Ok(data) = std::fs::read(dir.join(&f)) else {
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

/// [`font_names`], read once per project (`_other_fonts`' cache).
pub fn font_names_cached(root: &std::path::Path) -> Vec<String> {
    use std::sync::Mutex;
    static FOUND: Mutex<Option<(std::path::PathBuf, Vec<String>)>> = Mutex::new(None);
    let mut found = FOUND.lock().unwrap_or_else(|e| e.into_inner());
    match &*found {
        Some((at, names)) if at == root => names.clone(),
        _ => {
            let names = font_names(root);
            *found = Some((root.to_path_buf(), names.clone()));
            names
        }
    }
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
