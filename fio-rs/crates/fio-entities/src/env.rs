//! What entity construction reads from outside the map: the project's decal
//! images (a Decal's default `texture`) and where plugins live.

use std::path::Path;

/// `engine.decal_textures.IMAGE_SUFFIXES`.
pub const DECAL_IMAGE_SUFFIXES: [&str; 3] = [".png", ".jpg", ".jpeg"];
/// `engine.decal_textures.DECAL_FOLDER`, relative to the project root.
pub const DECAL_FOLDER: &str = "assets/textures/decals";

#[derive(Clone, Debug, PartialEq)]
pub struct EntityEnv {
    /// The decal image file names in layer order
    /// (`engine.decal_textures.images()`, without its text layers).
    pub decal_images: Vec<String>,
    /// The plugins folder as plugin entities write it into properties.
    /// Python uses the absolute `Path(__file__).parent` there (DeathmatchFlag's
    /// `sprite_path`), so this is machine dependent; default `plugins`.
    pub plugin_dir: String,
}

impl Default for EntityEnv {
    fn default() -> Self {
        Self { decal_images: Vec::new(), plugin_dir: "plugins".into() }
    }
}

impl EntityEnv {
    /// Read the decal folder under a Fio project root (missing folder: none),
    /// and locate the plugins folder the way Python does: plugin modules
    /// build paths from `Path(__file__).parent`, which is absolute and
    /// symlink-resolved, so `plugin_dir` is the canonical `<root>/plugins`.
    pub fn from_project_root(root: &Path) -> Self {
        Self { decal_images: scan_decal_images(&root.join(DECAL_FOLDER)), plugin_dir: plugins_dir(root) }
    }
}

/// `str(Path(plugins/__file__).parent)` for a project at `root`: absolute,
/// `..`-free, native separators. Falls back to an unresolved join when the
/// folder cannot be canonicalised (e.g. missing).
pub fn plugins_dir(root: &Path) -> String {
    let joined = root.join("plugins");
    let p = std::fs::canonicalize(&joined).unwrap_or(joined);
    let s = p.to_string_lossy().into_owned();
    // Windows canonicalize yields a verbatim `\\?\C:\...` path; CPython's
    // `__file__` is the plain drive path.
    match s.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => rest.to_string(),
        _ => s,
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
