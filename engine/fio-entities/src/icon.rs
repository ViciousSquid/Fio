//! The icon an entity is shown by in the editor: the one list of them, for
//! the 2D views, the 3D view and what is picked there. (Each had a list of
//! its own once, and what was missing from one was invisible there.)

use std::borrow::Cow;

use fio_json::{Map, Value};

fn text<'a>(p: &'a Map, key: &str) -> &'a str {
    p.get(key).and_then(Value::as_str).unwrap_or("")
}

/// The icon of an entity of type `kind`, written in any way (`LogicState`,
/// `logic_state`); none for what is drawn as a model, a portal's gizmo, a
/// path node's square or a light volume's box.
pub fn icon_path<'a>(kind: &str, props: &'a Map) -> Option<Cow<'a, str>> {
    let kind = kind.to_lowercase().replace('_', "");
    let path = match kind.as_str() {
        "light" => "assets/sprites/light.png",
        "speaker" => "assets/sprites/speaker.png",
        "levelchanger" => "assets/sprites/levelchanger.png",
        "shake" => "assets/sprites/shake.png",
        "reflectionprobe" => "assets/sprites/reflection_probe.png",
        "decal" => "assets/decal_button.png",
        "monster" => "assets/sprites/monster.png",
        "logicrelay" => "assets/sprites/logic_relay.png",
        "logictimer" => "assets/sprites/logic_timer.png",
        "logiccommand" => "assets/sprites/logic_command.png",
        "logicstate" => "assets/sprites/logic_state.png",
        "logicdice" => crate::dice::DICE_SPRITE,
        "logicswap" => crate::swap::SWAP_SPRITE,
        "logiccamera" => "assets/sprites/logic_camera.png",
        "logicspawner" => "assets/sprites/logic_spawner.png",
        "logicgate" => match text(props, "logic_type").trim().to_lowercase().as_str() {
            "or" => "assets/sprites/logic_or.png",
            "xor" => "assets/sprites/logic_xor.png",
            "nand" => "assets/sprites/logic_nand.png",
            "nor" => "assets/sprites/logic_nor.png",
            "not" => "assets/sprites/logic_not.png",
            "xnor" => "assets/sprites/logic_xnor.png",
            _ => "assets/sprites/logic_and.png",
        },
        "effect" => "assets/sprites/fire.png",
        "receptacle" => crate::goals::RECEPTACLE_SPRITE,
        "goal" => crate::goals::GOAL_SPRITE,
        "playerstart" | "portal" | "pathnode" | "lightvolume" => return None,
        _ => {
            let own = text(props, "sprite_path");
            return match own {
                "" if matches!(kind.as_str(), "prop" | "propphysics") => {
                    Some("assets/sprites/pickup.png".into())
                }
                "" => None,
                _ if own.contains('\\') => Some(own.replace('\\', "/").into()),
                _ => Some(own.into()),
            };
        }
    };
    Some(path.into())
}
