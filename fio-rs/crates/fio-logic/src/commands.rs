//! Which console commands a map may run: the one gate for a LogicCommand and
//! for a game's own code, either of which a stranger may have written.
//!
//! Every command of the console is in one of the two lists. One in neither is
//! refused, and a test (`fio_app::console`) fails until somebody has decided:
//! a command may be a map's when it changes no more than the Play it runs in,
//! writes nothing but the map's own save slots, and leaves the user's
//! settings as they are.

/// What a map may run.
pub const MAP_MAY: &[&str] = &[
    // The console, and what there is.
    "help", "list", "ents", "ls", "entities", "ent", "info", "get", "getprop", "connections", "list_connections",
    "outputs", "inputs", "missing", "pos", "saves", "listsaves", "portal_list", "phys_info", "r_list", "r_info",
    "r_presentation",
    // Things and wires.
    "set", "setprop", "fire", "ent_fire", "send", "toggle", "trigger", "hide", "show", "tint", "connect", "disconnect",
    "spawn", "clone", "delete", "kill", "each", "give", "take", "hurt", "push", "angle", "setpos", "teleport", "walkto",
    "respawn", "monster_kill", "kill_monster", "monster_revive", "monster_revive_all", "speed", "sound", "pause",
    "portal_create", "portal_link", "portal_color", "portal_enable", "portal_disable", "portal_delete",
    // The players and the game. (`quitgame` only asks the player; `map` goes only to a project's or a
    // package's own maps; `save` and `load` use the map's own slots.)
    "map", "quitgame", "save", "savegame", "load", "loadgame", "quicksave", "qs", "quickload", "ql", "god", "buddha", "notarget",
    "noclip", "cam", "camera", "ss", "physics", "phys", "phys_gravity", "phys_timescale", "phys_friction",
    "phys_damping", "phys_sleep", "phys_reset",
    // The screen, for this Play or this run of Fio: none of it is saved.
    "tip", "message", "message2", "message3", "hudstyle", "hudtext", "hudopacity", "hudfade", "fps", "skycycle",
    "r_skycycle", "r_ambient", "ambient", "r_viewdistance", "r_culldistance", "r_cullfogdist", "r_cullfogdistance",
    "viewdistance", "culldistance", "cullfogdist", "cullfogdistance", "farplane", "r_distancefog", "distancefog",
    "r_fogdistance", "fogdistance", "fogdist", "r_fogstart", "fogstart", "r_fogend", "fogend", "r_fogdensity",
    "fogdensity", "r_fogcolor", "r_fogcolour", "fogcolor", "fogcolour", "r_clearcolor", "r_parallax", "r_lodbias",
    "image_lodbias", "r_shadows", "shadows", "r_wireframe", "wireframe", "r_waterquality", "waterquality",
    "reflections", "decalfade", "showcollision", "collisionvis", "collision", "collisions", "sg", "hitboxes",
    "debugsounds",
];

/// `USER_ONLY_COMMANDS`: what only the user may: it writes a file or a
/// setting, ends the program or the Play, waits for the user's hand, or takes
/// away what the console has told them.
pub const USER_ONLY: [&str; 16] = [
    // (It records the navigation of the user's own map.)
    "nav_record",
    // (The picture is for whoever makes the map.)
    "nav_show",
    "bind", "r_renderer", "phys_mode", "vsync", "r_vsync", "quit", "botdebug", "monsterdebug", "condump",
    "r_nativekiosk", "play", "stop", "pick", "clear",
];

/// Whether `cmd`, a command's word in lower case, is refused to a map: one
/// of [`USER_ONLY`], or one nobody has decided on.
pub fn user_only(cmd: &str) -> bool {
    !MAP_MAY.contains(&cmd)
}
