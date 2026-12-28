//! Where a sound may come from: `assets/sounds` or `assets/music`, and
//! which archive members are audio.
//!
//! Python reference: `engine/speaker_audio.py` (`speaker_sound_path`,
//! `is_music`, `SPEAKER_AUDIO_FOLDERS`, `AUDIO_EXTENSIONS`) and
//! `engine/audio_archives.py` (`_valid_member`). Pure path rules, shared by
//! the simulation (a Speaker's or a portal's sound) and the audio layer
//! (finding the file), and the asset browser's Audio tab.

/// The folders under `assets/` a Speaker plays from.
pub const SPEAKER_AUDIO_FOLDERS: [&str; 2] = ["sounds", "music"];
/// The audio file suffixes (`AUDIO_EXTENSIONS`), lower case.
pub const AUDIO_EXTENSIONS: [&str; 3] = [".wav", ".ogg", ".mp3"];

/// Whether `name` ends with an audio suffix (any case).
pub fn is_audio_name(name: &str) -> bool {
    let lower = name.to_lowercase();
    AUDIO_EXTENSIONS.iter().any(|e| lower.ends_with(e))
}

/// What is heard once before the music `path` repeats, and once as it stops:
/// `Track 01 Intro.ogg` and `Track 01 Ending.ogg` beside `Track 01.ogg`
/// (Rust only).
pub fn music_ends(path: &str) -> Option<[String; 2]> {
    let (name, ext) = path.rsplit_once('.')?;
    let ends = ["Intro", "Ending"];
    let is = |end: &&str| name.ends_with(&format!(" {end}"));
    let has = path.starts_with("assets/music/") && !ends.iter().any(|e| is(e));
    has.then(|| ends.map(|end| format!("{name} {end}.{ext}")))
}

/// The console's `music`: a bare name is one of `assets/music` (Rust only).
pub fn music_path(value: &str) -> Option<String> {
    match value.contains(['/', '\\']) {
        true => speaker_sound_path(value),
        false => speaker_sound_path(&format!("music/{value}")),
    }
}

/// `speaker_sound_path(value)`: `assets/<sounds|music>/...` for `value`, or
/// `None` when not allowed. Accepts `assets/music/x.ogg`, `music/x.ogg` and a
/// bare `x.wav` (meaning `assets/sounds/x.wav`), with either slash.
pub fn speaker_sound_path(value: &str) -> Option<String> {
    let raw = py_strip(value).replace('\\', "/");
    if raw.is_empty() || raw.starts_with('/') {
        return None;
    }
    // `len(raw) > 1 and raw[1] == ':'` (a drive letter), by characters.
    if raw.chars().nth(1) == Some(':') {
        return None;
    }
    let mut parts: Vec<&str> = raw.split('/').filter(|p| !p.is_empty() && *p != ".").collect();
    if parts.is_empty() || parts.contains(&"..") {
        return None;
    }
    if parts.len() == 1 {
        parts.splice(0..0, ["assets", "sounds"]);
    } else if SPEAKER_AUDIO_FOLDERS.contains(&parts[0]) {
        parts.insert(0, "assets");
    }
    if parts.len() < 3 || parts[0] != "assets" || !SPEAKER_AUDIO_FOLDERS.contains(&parts[1]) {
        return None;
    }
    if !is_audio_name(parts[parts.len() - 1]) {
        return None;
    }
    Some(parts.join("/"))
}

/// `is_music(value)`: a file in `assets/music` plays at the music volume.
pub fn is_music(value: &str) -> bool {
    speaker_sound_path(value).is_some_and(|p| p.starts_with("assets/music/"))
}

/// `audio_archives._valid_member(member, asset_root, AUDIO_EXTENSIONS)`: a
/// safe audio path beneath `asset_root` (e.g. `assets/sounds`).
pub fn valid_member(member: &str, asset_root: &str) -> bool {
    if member.is_empty() || member.contains('\\') || member.starts_with('/') {
        return false;
    }
    if member.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return false;
    }
    let root = asset_root.trim_matches('/');
    if root.is_empty() || root.split('/').any(|p| matches!(p, "" | "." | "..")) {
        return false;
    }
    member.starts_with(&format!("{root}/")) && is_audio_name(member)
}

/// Python's `str.strip()` (Unicode whitespace).
fn py_strip(s: &str) -> &str {
    s.trim_matches(|c: char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(&c))
}

#[cfg(test)]
mod tests {
    use super::*;

    // tests/engine/test_speaker_audio.py's cases.
    #[test]
    fn speaker_paths_follow_python() {
        let ok = |v: &str, want: &str| assert_eq!(speaker_sound_path(v).as_deref(), Some(want), "{v}");
        ok("x.wav", "assets/sounds/x.wav");
        ok("  x.WAV ", "assets/sounds/x.WAV");
        ok("music/theme.ogg", "assets/music/theme.ogg");
        ok("assets/music/theme.ogg", "assets/music/theme.ogg");
        ok("sounds\\gibs.wav", "assets/sounds/gibs.wav");
        ok("./sounds//1970s/./hum.wav", "assets/sounds/1970s/hum.wav");
        for bad in ["", "/abs.wav", "C:/x.wav", "../x.wav", "sounds/../x.wav", "notes.txt",
            "textures/x.wav", "assets/textures/x.wav", "assets/sounds", "sounds/"] {
            assert_eq!(speaker_sound_path(bad), None, "{bad}");
        }
        assert!(is_music("music/a.mp3"));
        assert!(!is_music("a.mp3"));
        assert!(!is_music("../music/a.mp3"));
    }

    #[test]
    fn archive_members_follow_python() {
        assert!(valid_member("assets/sounds/a.wav", "assets/sounds"));
        assert!(valid_member("assets/sounds/sub/a.MP3", "assets/sounds/"));
        assert!(!valid_member("assets/sounds/../a.wav", "assets/sounds"));
        assert!(!valid_member("assets/sounds/a.txt", "assets/sounds"));
        assert!(!valid_member("assets/music/a.wav", "assets/sounds"));
        assert!(!valid_member("assets\\sounds\\a.wav", "assets/sounds"));
        assert!(!valid_member("assets/sounds//a.wav", "assets/sounds"));
    }
}
