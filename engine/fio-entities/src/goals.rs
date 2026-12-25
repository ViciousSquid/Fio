//! Goals and receptacles: what a map or a game sets a player to do, counted
//! (`fio_sim::goals`, `fio_sim::receptacles` run them).
//!
//! They began as Python Fio's Tidy plugin (`plugins/tidy`); a record it saved
//! loads as these ([`from_tidy`]).

use crate::class::EntityClass;
use crate::core_types::{b, f, fv, i, s};
use fio_json::{Key, Map, Value};

/// Python's names of the two, as type tokens.
const TIDY_GOAL: &str = "tidygoal";
const TIDY_RECEPTACLE: &str = "tidyreceptacle";

/// What the editor shows them by.
pub const GOAL_SPRITE: &str = "assets/sprites/goal.png";
pub const RECEPTACLE_SPRITE: &str = "assets/sprites/receptacle.png";

fn m(pairs: Vec<(&str, Value)>) -> Map {
    pairs.into_iter().map(|(k, v)| (k.to_string(), v)).collect()
}

/// Goal and Receptacle, both under "Gameplay".
pub(crate) fn classes() -> [EntityClass; 2] {
    let goal = m(vec![
        // "inputs": what Add and the rest say; "put_away": the Props of its
        // category that are in receptacles.
        ("counts", s("inputs")),
        ("target", s("10")),
        ("category", s("any")),
        ("label", s("")),
        ("show_hud", b(true)),
        ("achievement", s("")),
        ("achievement_text", s("")),
        ("disabled", b(false)),
    ]);
    let receptacle = m(vec![
        ("accepts", s("any")),
        ("capacity", i(24)),
        ("slot_cols", i(6)),
        ("slot_spacing", fv(&[28.0, 40.0, 0.0])),
        ("slot_offset", fv(&[0.0, 0.0, 0.0])),
        ("reach", f(140.0)),
        ("rotation", fv(&[0.0, 0.0, 0.0])),
        ("disabled", b(false)),
    ]);
    [
        ("Goal", "goal", goal),
        ("Receptacle", "receptacle", receptacle),
    ]
    .map(|(name, token, defaults)| {
        EntityClass::declarative(name, "Thing", Some(token), defaults).placeable(Some("Gameplay"))
    })
}

/// Files that lay in Python's `plugins` folder, where they lie now.
pub fn moved_file(path: &str) -> Option<String> {
    let slashed = path.replace('\\', "/");
    let at = slashed
        .find("plugins/")
        .filter(|&at| at == 0 || slashed.as_bytes()[at - 1] == b'/')?;
    let rest = &slashed[at + "plugins/".len()..];
    if rest == "bigworld/assets/bigworldsettings.png" {
        return Some("assets/sprites/bigworldsettings.png".into());
    }
    let file = rest.strip_prefix("tidy/assets/")?;
    Some(match file {
        "tidygoal.png" => GOAL_SPRITE.into(),
        "tidyreceptacle.png" => RECEPTACLE_SPRITE.into(),
        "tidyobject.png" => "assets/sprites/put_away.png".into(),
        _ => match file.strip_prefix("covers/") {
            Some(cover) => format!("assets/textures/books/{}", cover.replace(" - Copy", "")),
            None => format!("assets/models/{file}"),
        },
    })
}

/// A record of Tidy's, brought up to date in place: its two types, a Prop's
/// `tidy_category`, and where its files lay. The type token it has now.
pub(crate) fn from_tidy(token: String, props: &mut Map) -> String {
    for key in ["sprite_path", "model_path", "texture"] {
        if let Some(Value::Str(path)) = props.get_mut(key) {
            if let Some(now) = moved_file(path) {
                *path = now;
            }
        }
    }
    let now = match token.as_str() {
        TIDY_GOAL => "goal",
        TIDY_RECEPTACLE => "receptacle",
        "prop" | "propphysics" => {
            if props.contains_key("tidy_category") {
                rename(props, "tidy_category", "category");
            }
            return token;
        }
        _ => return token,
    };
    if let Some(t) = props.get_mut("type") {
        *t = now.into();
    }
    if now == "goal" {
        // As it was: Props put away, all of them unless it says how many.
        for (key, value) in [
            ("target", "all"),
            ("counts", "put_away"),
            ("label", "Tidied"),
        ] {
            if !props.contains_key(key) {
                props.insert(key, value.into());
            }
        }
    }
    now.into()
}

/// The key `from` called `to`, where it was.
fn rename(props: &mut Map, from: &str, to: &str) {
    if props.contains_key(to) {
        props.remove(from);
        return;
    }
    *props = std::mem::take(props)
        .into_iter()
        .map(|(k, v)| {
            if k == from {
                (Key::from(to), v)
            } else {
                (k, v)
            }
        })
        .collect();
}
