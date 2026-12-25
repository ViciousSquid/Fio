//! What can be said about a roll in one line of text: the console's `dice`,
//! the command line's `--roll` and LogicDice's input Roll all read this.

use crate::{seed_of, Ask, Look};

/// Where a roll is to be seen.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub enum Where {
    /// Nowhere: the console says that it was rolled, not what it came to.
    Silent,
    /// Its result, as a line of text.
    #[default]
    Text,
    /// Falling, among the console's lines.
    Console,
    /// Falling, in the Dice window.
    Window,
    /// Falling, in a box over the view.
    View,
    /// Falling, on the GUI of this name.
    Gui(String),
}

/// `4d6 14 times 3 for "a strong door" window view scale 2 seed 7`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Order {
    pub ask: Ask,
    pub times: u32,
    pub label: String,
    /// Draw from this, not from where the others come from.
    pub seed: Option<u64>,
    /// `None`: not said.
    pub to: Option<Where>,
    pub look: Look,
}

/// No more rolls than this at once: as many as are kept.
pub const TIMES: u32 = crate::KEPT as u32;

const WORDS: [&str; 16] = [
    "silent", "quiet", "text", "console", "view", "animate", "window", "scale", "size", "speed",
    "hold", "times", "seed", "for", "label", "in",
];

/// The words of `text`; what is in quotes is one (and no keyword).
fn words(text: &str) -> Vec<(String, bool)> {
    let mut out: Vec<(String, bool)> = Vec::new();
    for (i, part) in text.split('"').enumerate() {
        if i % 2 == 1 {
            out.push((part.trim().to_string(), true));
            continue;
        }
        for word in part.split_whitespace() {
            // `--scale=2` is `scale 2`.
            let bare = word.trim_start_matches("--");
            match bare.split_once('=') {
                Some((key, value)) if is_keyword(key) => {
                    out.push((key.to_ascii_lowercase(), false));
                    out.extend((!value.is_empty()).then(|| (value.to_string(), true)));
                }
                _ if is_keyword(bare) => out.push((bare.to_ascii_lowercase(), false)),
                _ => out.push((word.to_string(), false)),
            }
        }
    }
    out
}

fn is_keyword(word: &str) -> bool {
    WORDS.iter().any(|w| w.eq_ignore_ascii_case(word))
}

impl std::str::FromStr for Order {
    type Err = String;

    fn from_str(text: &str) -> Result<Order, String> {
        Order::read(text, "")
    }
}

impl Order {
    /// `text`, whose dice are `own` where it names none.
    pub fn read(text: &str, own: &str) -> Result<Order, String> {
        let words = words(text);
        let mut at = 0;
        let mut dice: Vec<&str> = Vec::new();
        let (mut times, mut label, mut seed, mut to, mut look) =
            (1, String::new(), None, None, Look::default());
        let ends = |at: usize| {
            words
                .get(at)
                .is_none_or(|(w, quoted)| !quoted && is_keyword(w))
        };
        while at < words.len() {
            let (word, quoted) = &words[at];
            at += 1;
            if *quoted || !is_keyword(word) {
                dice.push(word);
                continue;
            }
            // A name or a label is what is in quotes, or goes on to the next keyword.
            let name = |at: &mut usize| {
                let from = *at;
                let quoted = words.get(from).is_some_and(|w| w.1);
                while !ends(*at) && !(quoted && *at > from) {
                    *at += 1;
                }
                let said: Vec<&str> = words[from..*at].iter().map(|(w, _)| w.as_str()).collect();
                said.join(" ")
            };
            let value = |at: &mut usize| {
                *at += 1;
                words.get(*at - 1).map_or("", |(w, _)| w.as_str())
            };
            let wrong = |what: &str, got: &str| Err(format!("{word} needs {what}, not '{got}'"));
            match word.as_str() {
                "silent" | "quiet" => to = Some(Where::Silent),
                "text" => to = Some(Where::Text),
                "console" => to = Some(Where::Console),
                "view" | "animate" => to = Some(Where::View),
                "window" | "in" => {
                    // `window view`, `window console`: what `view` and `console` say.
                    if words
                        .get(at)
                        .is_some_and(|(w, _)| w == "view" || w == "console")
                    {
                        continue;
                    }
                    let name = name(&mut at);
                    to = Some(match name.to_ascii_lowercase().as_str() {
                        "" | "dice" => Where::Window,
                        "game" | "screen" => Where::View,
                        _ => Where::Gui(name),
                    });
                }
                "scale" => {
                    let got = value(&mut at);
                    look.percent = Look::percent_of(got);
                    if look.percent.is_none() {
                        return wrong("a number from 0.1 to 10", got);
                    }
                }
                "size" => {
                    let got = value(&mut at);
                    look.size = Look::size_of(got);
                    if look.size.is_none() {
                        return wrong("a width and a height, as in 400x200", got);
                    }
                }
                "speed" => {
                    let got = value(&mut at);
                    look.speed = Look::percent_of(got);
                    if look.speed.is_none() {
                        return wrong("a number from 0.1 to 10", got);
                    }
                }
                "hold" => {
                    let got = value(&mut at);
                    look.hold = Look::seconds_of(got);
                    if look.hold.is_none() {
                        return wrong("seconds, up to 3600", got);
                    }
                }
                "times" => {
                    let got = value(&mut at);
                    match got.parse() {
                        Ok(n @ 1..=TIMES) => times = n,
                        _ => return wrong(&format!("a whole number from 1 to {TIMES}"), got),
                    }
                }
                "seed" => {
                    let got = value(&mut at);
                    seed = seed_of(got);
                    if seed.is_none() {
                        return wrong("a number or a word", got);
                    }
                }
                _ => label = name(&mut at),
            }
        }
        let mut said = dice.join(" ");
        // (`advantage` alone is about its own dice.)
        if ["", "advantage", "disadvantage"].contains(&said.to_lowercase().as_str()) {
            said = format!("{own} {said}");
        }
        let ask = said.parse().map_err(|e: crate::NotDice| e.to_string())?;
        Ok(Order {
            ask,
            times,
            label,
            seed,
            to,
            look,
        })
    }
}
