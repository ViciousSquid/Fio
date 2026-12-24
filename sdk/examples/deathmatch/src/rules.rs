//! The rules of the match, from `game/data/match.txt`: a table anybody can
//! change without building the game again.

pub const FILE: &str = "match.txt";

#[derive(Clone, Debug, PartialEq)]
pub struct Rules {
    pub teams: bool,
    pub frag_limit: i32,
    /// Seconds, as are those below.
    pub time_limit: f64,
    pub respawn: f64,
    /// How long nothing hurts a fighter who has just come back.
    pub protection: f64,
    pub intermission: f64,
    /// Times a monster's usual speed.
    pub bot_speed: f64,
}

impl Default for Rules {
    fn default() -> Self {
        Rules {
            teams: false,
            frag_limit: 15,
            time_limit: 300.0,
            respawn: 3.0,
            protection: 2.0,
            intermission: 12.0,
            bot_speed: 2.0,
        }
    }
}

impl Rules {
    /// What `text` says, the rest as usual; and a line for the console about
    /// each that means nothing.
    pub fn read(text: &str) -> (Rules, Vec<String>) {
        let (mut rules, mut wrong) = (Rules::default(), Vec::new());
        for line in text.lines().map(str::trim) {
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let (name, value) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
            if rules.set(name, value.trim()).is_none() {
                wrong.push(format!("{FILE}: '{line}' is no rule"));
            }
        }
        (rules, wrong)
    }

    fn set(&mut self, name: &str, value: &str) -> Option<()> {
        let number = || {
            value
                .parse::<f64>()
                .ok()
                .filter(|n| (0.0..=86_400.0).contains(n))
        };
        match name {
            "mode" => self.teams = ["free", "teams"].iter().position(|m| *m == value)? == 1,
            "frag_limit" => self.frag_limit = number()? as i32,
            "time_limit" => self.time_limit = number()?,
            "respawn" => self.respawn = number()?,
            "protection" => self.protection = number()?,
            "intermission" => self.intermission = number()?,
            "bot_speed" => self.bot_speed = number()?,
            _ => return None,
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrong_line_is_told_and_changes_nothing() {
        let (rules, wrong) =
            Rules::read("# x\n mode teams\nfrag_limit 5\ntime_limit soon\nlives 3\n");
        assert_eq!(
            rules,
            Rules {
                teams: true,
                frag_limit: 5,
                ..Rules::default()
            }
        );
        assert_eq!(wrong.len(), 2, "{wrong:?}");
        assert_eq!(
            Rules::read(include_str!("../game/data/match.txt")),
            (Rules::default(), vec![])
        );
    }
}
