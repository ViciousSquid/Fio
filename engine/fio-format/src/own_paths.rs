//! A package says nothing of the computer it was made on (Rust only): a full
//! path in a map or a cutscene becomes the project's own (`assets/...`), or,
//! to a file outside the project, its name alone.

use crate::package_assets::COMPANION_SUFFIXES;
use fio_json::Value;
use std::path::Path;

/// The folders `doc`'s full paths may start with: the project's and the
/// user's own for it, as given and with links followed.
#[derive(Debug)]
pub struct OwnPaths(Vec<String>);

impl OwnPaths {
    pub fn new(root: &Path) -> OwnPaths {
        let mut starts = Vec::new();
        for base in crate::user_files::dir(root)
            .into_iter()
            .chain([root.to_path_buf()])
        {
            for base in [base.canonicalize().unwrap_or_else(|_| base.clone()), base] {
                let text = base.to_string_lossy().replace('\\', "/");
                let text = text
                    .strip_prefix("//?/")
                    .unwrap_or(&text)
                    .trim_end_matches('/')
                    .to_string()
                    + "/";
                // Not a whole disk.
                if text.len() > 4 && !starts.contains(&text) {
                    starts.push(text);
                }
            }
        }
        // The longest first: one may lie in another.
        starts.sort_by_key(|s| std::cmp::Reverse(s.len()));
        OwnPaths(starts)
    }

    /// The project's files, by the project's names. Whether any changed.
    pub fn inside(&self, doc: &mut Value) -> bool {
        strings(doc, &mut |s| {
            let slashed = s.replace('\\', "/");
            let start = self.0.iter().find(|p| slashed.contains(p.as_str()))?;
            if slashed.starts_with(start.as_str()) {
                return Some(slashed[start.len()..].to_string());
            }
            // Within other words, which stay as they are. (Both have a
            // character's place where the other has it.)
            let mut out = s.to_string();
            while let Some(at) = out.replace('\\', "/").find(start.as_str()) {
                out.replace_range(at..at + start.len(), "");
            }
            Some(out)
        })
    }

    /// Files elsewhere on this computer, by their names alone.
    pub fn outside(doc: &mut Value) -> bool {
        strings(doc, &mut |s| {
            let slashed = s.replace('\\', "/");
            let drive = slashed.as_bytes().get(1..3) == Some(b":/")
                && slashed.as_bytes()[0].is_ascii_alphabetic();
            let (_, name) = slashed.rsplit_once('/')?;
            let suffix = name.rsplit_once('.')?.1.to_ascii_lowercase();
            let file = COMPANION_SUFFIXES.iter().any(|c| c[1..] == suffix)
                || FILES.contains(&suffix.as_str());
            if !(slashed.starts_with('/') || drive) || !file {
                return None;
            }
            Some(name.to_string())
        })
    }
}

/// A model's material file: where its maker had a picture (`map_Kd
/// C:\\Users\\...\\wood.png`, as Blender writes) becomes the picture's name.
/// None when it has no such line. (Fio finds no picture by a full path.)
pub fn material(data: &[u8]) -> Option<Vec<u8>> {
    let full = |t: &[u8]| {
        matches!(t, [b'/' | b'\\', b, ..] if !b.is_ascii_whitespace())
            || matches!(t, [d, b':', b'/' | b'\\', ..] if d.is_ascii_alphabetic())
    };
    let mut out = Vec::with_capacity(data.len());
    let mut any = false;
    for line in data.split_inclusive(|b| *b == b'\n') {
        let at = (1..line.len()).find(|&i| line[i - 1].is_ascii_whitespace() && full(&line[i..]));
        let name = at.and_then(|at| {
            Some((
                at,
                at + line[at..].iter().rposition(|b| matches!(b, b'/' | b'\\'))? + 1,
            ))
        });
        match name {
            Some((at, name)) => {
                any = true;
                out.extend_from_slice(&line[..at]);
                out.extend_from_slice(&line[name..]);
            }
            None => out.extend_from_slice(line),
        }
    }
    any.then_some(out)
}

const FILES: [&str; 22] = [
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "tga", "tif", "tiff", "dds", "svg", "wav", "ogg",
    "mp3", "flac", "ttf", "otf", "bin", "json", "paint", "txt", "fiopak",
];

fn strings(v: &mut Value, change: &mut impl FnMut(&str) -> Option<String>) -> bool {
    match v {
        Value::Str(s) => match change(s) {
            Some(new) => {
                *s = new;
                true
            }
            None => false,
        },
        Value::Array(a) => a.iter_mut().fold(false, |any, v| strings(v, change) | any),
        Value::Object(m) => m
            .iter_mut()
            .fold(false, |any, (_, v)| strings(v, change) | any),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_materials_pictures_are_named() {
        let file = b"newmtl wood\r\nKd 1 0.5 0\r\nmap_Kd C:\\Users\\Ana B\\my wood.png\r\nmap_Bump -bm 1 /home/ana/n.png\nmap_d leaf/a.png\n# a / b";
        let want = b"newmtl wood\r\nKd 1 0.5 0\r\nmap_Kd my wood.png\r\nmap_Bump -bm 1 n.png\nmap_d leaf/a.png\n# a / b";
        assert_eq!(
            String::from_utf8(material(file).unwrap()).unwrap(),
            String::from_utf8_lossy(want)
        );
        assert_eq!(material(want), None);
    }

    #[test]
    fn full_paths_go() {
        let own = OwnPaths(vec![
            "/home/Ana Lúcia/Fio/".into(),
            "C:/Users/ana/Fio/".into(),
        ]);
        let change = |s: &str| {
            let mut v = Value::Str(s.into());
            own.inside(&mut v);
            OwnPaths::outside(&mut v);
            v.as_str().unwrap().to_string()
        };
        for (from, to) in [
            (
                "/home/Ana Lúcia/Fio/assets/textures/é.png",
                "assets/textures/é.png",
            ),
            (
                r"C:\Users\ana\Fio\assets\models\a.obj",
                "assets/models/a.obj",
            ),
            (
                "map /home/Ana Lúcia/Fio/maps/b.json now",
                "map maps/b.json now",
            ),
            (
                r"say \o/ C:\Users\ana\Fio\maps\b.json",
                r"say \o/ maps\b.json",
            ),
            ("/home/Ana Lúcia/Pictures/me.PNG", "me.PNG"),
            (r"D:\Work\crate.glb", "crate.glb"),
            // Not paths of a computer.
            ("assets/textures/a.png", "assets/textures/a.png"),
            (r"textures\a.png", r"textures\a.png"),
            ("/noclip", "/noclip"),
            ("a/b.png or c", "a/b.png or c"),
            ("", ""),
        ] {
            assert_eq!(change(from), to);
        }
    }
}
