//! What entity construction reads from outside the map: the project's decal
//! images (a Decal's default `texture`).

use std::path::Path;

/// `engine.decal_textures.IMAGE_SUFFIXES`.
pub const DECAL_IMAGE_SUFFIXES: [&str; 3] = [".png", ".jpg", ".jpeg"];
/// `engine.decal_textures.DECAL_FOLDER`, relative to the project root.
pub const DECAL_FOLDER: &str = "assets/textures/decals";

#[derive(Clone, Debug, Default, PartialEq)]
pub struct EntityEnv {
    /// The decal image file names in layer order
    /// (`engine.decal_textures.images()`, without its text layers).
    pub decal_images: Vec<String>,
}

impl EntityEnv {
    /// Read the decal folder under a Fio project root (missing folder: none).
    pub fn from_project_root(root: &Path) -> Self {
        Self {
            decal_images: scan_decal_images(&root.join(DECAL_FOLDER)),
        }
    }
}

/// The image files in `dir`, sorted as `sorted(..., key=str.casefold)`
/// (lowercase is used for casefold: they agree on every ASCII name).
pub fn scan_decal_images(dir: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = rd
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| {
            let l = n.to_lowercase();
            DECAL_IMAGE_SUFFIXES.iter().any(|s| l.ends_with(s))
        })
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// `engine.decal_textures.is_wet_image`.
pub fn is_wet_image(name: &str) -> bool {
    let norm = name.replace('\\', "/");
    let base = norm.rsplit('/').next().unwrap_or("").to_lowercase();
    base.contains("wet") || base.contains("puddle")
}

/// `Decal.default_texture()`: the first image that is neither blood nor a
/// wet mask, else the first image, else `''`.
pub fn default_decal_texture(env: &EntityEnv) -> String {
    let files = &env.decal_images;
    files
        .iter()
        .find(|n| !n.to_lowercase().starts_with("blood_") && !is_wet_image(n))
        .or_else(|| files.first())
        .cloned()
        .unwrap_or_default()
}
