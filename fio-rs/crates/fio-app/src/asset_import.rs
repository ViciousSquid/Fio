//! "Other File...": a file from anywhere on the disk, made one of the
//! project's assets.
//!
//! Python does this for a sky's panorama alone (`editor/sky_assets.py`,
//! `store_sky_image_in_project`) and refuses a sound, a cookie or a texture
//! from elsewhere, or keeps a path no other machine has; here every picker
//! copies by the sky's rule. A model brings its materials and textures.

use std::path::{Path, PathBuf};

use fio_format::{package_assets, user_files};

/// A picked file as a project path: in place when it already is under one
/// of `inside` (`assets/sounds/`), else copied into `into`. Nothing there is
/// ever written over: the same content is used again, another file of that
/// name gets `_1`, `_2`...
pub fn bring(root: &Path, picked: &Path, into: &str, inside: &[&str]) -> Result<String, String> {
    if !picked.is_file() {
        return Err(format!("There is no file {}", picked.display()));
    }
    if let Some(rel) = user_files::project_path(root, picked).filter(|r| inside.iter().any(|i| r.starts_with(i))) {
        return Ok(rel);
    }
    let name = picked.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let into = into.trim_end_matches('/');
    let with = companions(picked, &name)?;
    if with.is_empty() {
        return copy_free(root, picked, into, &name);
    }
    // A model of several files gets a folder: they name each other.
    let stem = Path::new(&name).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let from = picked.parent().unwrap_or(Path::new(""));
    let files: Vec<(PathBuf, String)> =
        std::iter::once((picked.to_path_buf(), name.clone())).chain(with.into_iter().map(|c| (from.join(&c), c))).collect();
    for n in 0.. {
        let folder = if n == 0 { format!("{into}/{stem}") } else { format!("{into}/{stem}_{n}") };
        // Its files there already, or none of them.
        let clash = files.iter().any(|(src, rel)| {
            let to = user_files::find(root, format!("{folder}/{rel}"));
            to.exists() && !same(src, &to)
        });
        if clash {
            continue;
        }
        for (src, rel) in &files {
            let rel = format!("{folder}/{rel}");
            if !user_files::find(root, &rel).exists() {
                copy(src, &user_files::to_write(root, &rel))?;
            }
        }
        return Ok(format!("{folder}/{name}"));
    }
    unreachable!()
}

fn copy_free(root: &Path, picked: &Path, into: &str, name: &str) -> Result<String, String> {
    let (stem, ext) = match name.rfind('.').filter(|&i| i > 0) {
        Some(i) => name.split_at(i),
        None => (name, ""),
    };
    for n in 0.. {
        let rel = if n == 0 { format!("{into}/{name}") } else { format!("{into}/{stem}_{n}{ext}") };
        let there = user_files::find(root, &rel);
        if !there.exists() {
            copy(picked, &user_files::to_write(root, &rel))?;
            return Ok(rel);
        }
        if same(picked, &there) {
            return Ok(rel);
        }
    }
    unreachable!()
}

fn same(a: &Path, b: &Path) -> bool {
    let len = |p: &Path| std::fs::metadata(p).map(|m| m.len()).ok();
    len(a) == len(b) && matches!((std::fs::read(a), std::fs::read(b)), (Ok(a), Ok(b)) if a == b)
}

fn copy(from: &Path, to: &Path) -> Result<(), String> {
    let made = to.parent().map_or(Ok(()), std::fs::create_dir_all);
    made.and_then(|_| std::fs::copy(from, to)).map(|_| ()).map_err(|e| format!("Could not copy {} into the project: {e}", from.display()))
}

/// The files beside a model it is drawn with (its materials, their maps),
/// as paths from its folder. One outside that folder, or not there, is not
/// taken; the model is then drawn without it, as it is where it is now.
fn companions(picked: &Path, name: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    let mut look = vec![name.to_string()];
    let folder = picked.parent().unwrap_or(Path::new(""));
    while let Some(rel) = look.pop() {
        let lower = rel.to_lowercase();
        if ![".obj", ".mtl", ".glb", ".gltf"].iter().any(|e| lower.ends_with(e)) {
            continue;
        }
        let data = std::fs::read(folder.join(&rel)).map_err(|e| format!("{rel}: {e}"))?;
        for c in package_assets::companion_assets(&rel, &data, &mut Vec::new()) {
            if c.split('/').all(|p| p != "..") && c != name && !out.contains(&c) && folder.join(&c).is_file() {
                out.push(c.clone());
                look.push(c);
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_from_elsewhere_becomes_an_asset() {
        let t = std::env::temp_dir().join(format!("fio-import-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&t);
        let (root, away) = (t.join("project"), t.join("away"));
        std::fs::create_dir_all(root.join("assets/sounds")).unwrap();
        std::fs::create_dir_all(away.join("maps")).unwrap();
        let write = |p: PathBuf, s: &str| {
            std::fs::write(&p, s).unwrap();
            p
        };
        let sounds = |p: &Path| bring(&root, p, "assets/sounds", &["assets/sounds/", "assets/music/"]);
        let own = write(root.join("assets/sounds/own.wav"), "own");
        assert_eq!(sounds(&own).unwrap(), "assets/sounds/own.wav");
        // Copied once; the same again; another of that name beside it.
        let beep = write(away.join("beep.wav"), "beep");
        assert_eq!(sounds(&beep).unwrap(), "assets/sounds/beep.wav");
        assert_eq!(sounds(&beep).unwrap(), "assets/sounds/beep.wav");
        write(away.join("beep.wav"), "boop");
        assert_eq!(sounds(&beep).unwrap(), "assets/sounds/beep_1.wav");
        assert_eq!(std::fs::read_to_string(root.join("assets/sounds/beep.wav")).unwrap(), "beep");
        assert!(sounds(&away.join("none.wav")).is_err());

        // A model with its material and that one's picture, and no more.
        let obj = write(away.join("chair.obj"), "mtllib chair.mtl\nv 0 0 0\n");
        write(away.join("chair.mtl"), "newmtl a\nmap_Kd maps/wood.png\nmap_Bump ../secret.png\n");
        write(away.join("maps/wood.png"), "wood");
        write(t.join("secret.png"), "no");
        let model = |p: &Path| bring(&root, p, "assets/models", &["assets/models/"]);
        assert_eq!(model(&obj).unwrap(), "assets/models/chair/chair.obj");
        assert!(root.join("assets/models/chair/chair.mtl").is_file() && root.join("assets/models/chair/maps/wood.png").is_file());
        assert_eq!(model(&obj).unwrap(), "assets/models/chair/chair.obj");
        write(away.join("maps/wood.png"), "oak");
        assert_eq!(model(&obj).unwrap(), "assets/models/chair_1/chair.obj");
        assert_eq!(std::fs::read_dir(root.join("assets/models")).unwrap().count(), 2);
        std::fs::remove_dir_all(&t).unwrap();
    }
}
