//! Which console commands a map may not run: the one gate for a
//! LogicCommand and for a game's own code.

/// `USER_ONLY_COMMANDS`: what a map may not run through a logic_command.
pub const USER_ONLY: [&str; 13] = [
    "bind", "r_renderer", "phys_mode", "vsync", "r_vsync", "quit", "botdebug", "monsterdebug", "condump",
    "r_nativekiosk", "play", "stop", "pick",
];

/// Whether `cmd`, a command's word in lower case, is one of those.
pub fn user_only(cmd: &str) -> bool {
    USER_ONLY.contains(&cmd)
}
