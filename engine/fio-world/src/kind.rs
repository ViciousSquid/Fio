//! What a thing is, as a small number: its type token
//! ([`crate::store::type_token`]) for the kinds the engine itself asks after.
//!
//! `ThingStore::kinds` holds one a row, so that a pass over every thing reads
//! a byte of each and no text. The token stays in `ThingStore::kind`: it is
//! what is saved, shown and looked up by name, and it alone tells one
//! [`Kind::Other`] from another (a plugin's, a game's own).

macro_rules! kinds {
    ($($name:ident = $token:literal,)*) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
        #[repr(u8)]
        pub enum Kind {
            /// One the engine has no name for.
            #[default]
            Other,
            $($name,)*
        }

        impl Kind {
            /// How many there are, for a table with a place for each.
            pub const COUNT: usize = 1 + Kind::NAMED.len();
            /// Every kind that has a name.
            pub const NAMED: &'static [Kind] = &[$(Kind::$name,)*];

            /// The kind of a type token.
            pub fn of(token: &str) -> Kind {
                match token {
                    $($token => Kind::$name,)*
                    _ => Kind::Other,
                }
            }

            /// Its type token; none for [`Kind::Other`].
            pub fn token(self) -> Option<&'static str> {
                match self {
                    Kind::Other => None,
                    $(Kind::$name => Some($token),)*
                }
            }
        }
    };
}

kinds! {
    Monster = "monster",
    PathNode = "pathnode",
    PlayerStart = "playerstart",
    Prop = "prop",
    PropPhysics = "propphysics",
    Light = "light",
    LightVolume = "lightvolume",
    Decal = "decal",
    Effect = "effect",
    ReflectionProbe = "reflectionprobe",
    Portal = "portal",
    Speaker = "speaker",
    LevelChanger = "levelchanger",
    LogicState = "logicstate",
    LogicRelay = "logicrelay",
    LogicGate = "logicgate",
    LogicTimer = "logictimer",
    LogicSpawner = "logicspawner",
    LogicCommand = "logiccommand",
    LogicCamera = "logiccamera",
    BigWorld = "bigworld",
    LogicDice = "logicdice",
    LogicSwap = "logicswap",
    Goal = "goal",
    Receptacle = "receptacle",
}

impl Kind {
    /// A Prop of either sort: scenery, or a body with physics.
    pub fn is_prop(self) -> bool {
        matches!(self, Kind::Prop | Kind::PropPhysics)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_named_kind_and_its_token_are_one() {
        for &kind in Kind::NAMED {
            let token = kind.token().unwrap();
            assert_eq!(Kind::of(token), kind);
            assert_eq!(
                crate::store::type_token(token),
                token,
                "as the store has it"
            );
        }
        for other in ["", "Monster", "brush", "somebodys_own"] {
            assert_eq!(Kind::of(other), Kind::Other);
        }
    }
}
