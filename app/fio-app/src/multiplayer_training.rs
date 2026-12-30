//! How Multiplayer's bots were trained, and can be again: bots that weigh with
//! some numbers (`game/data/brain.txt`) play against bots that weigh with
//! others (`rival.txt`), and the numbers of those who do better are gone on
//! from. No test, but it needs the app as the tests have it. The example's
//! README says how to run it.
//!
//! What a trainer is told is only the score. No bot sees more in a match here
//! than it does in a match with a person.

use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};

use fio_editor::Editor;
use fio_json::Value;

use crate::example_game_tests::{copy, example, folder, key, run, state};
use crate::App;
use winit::keyboard::KeyCode;

const SECOND: usize = 60;
/// Set for a process that plays the matches it is told of.
const PLAYER: &str = "FIO_TRAIN_PLAYER";

fn var(name: &str, or: &str) -> String {
    std::env::var(name).unwrap_or(or.into())
}

/// Lines of a name and what it is.
fn table(text: &str) -> Vec<(String, f64)> {
    let lines = text.lines().map(|l| l.split('#').next().unwrap());
    let pair = |l: &str| {
        let (name, v) = l.trim().split_once(char::is_whitespace)?;
        Some((name.to_string(), v.trim().parse().ok()?))
    };
    lines.filter_map(pair).collect()
}

/// Each number's least and most, as `rules.rs` has them.
fn ranges() -> Vec<(String, f64, f64)> {
    let code = std::fs::read_to_string(example("multiplayer").join("src/rules.rs")).unwrap();
    let list = code.split("\nrules! {").nth(1).unwrap();
    let list = list.split("\n}").next().unwrap();
    let one = |l: &str| {
        let w: Vec<&str> = l.trim().trim_end_matches(',').split(' ').collect();
        match w[..] {
            [name, low, high] => Some((name.into(), low.parse().ok()?, high.parse().ok()?)),
            _ => None,
        }
    };
    list.lines().filter_map(one).collect()
}

/// One match: who plays by what, where, and with what luck.
#[derive(Clone)]
struct Match {
    map: &'static str,
    mode: &'static str,
    skill: &'static str,
    seed: u64,
    /// The bots at even places, and at odd ones: with teams, the two sides.
    sides: [Vec<f64>; 2],
}

/// What each side has at the end: frags and captures.
type Score = [[f64; 2]; 2];

impl Match {
    fn line(&self) -> String {
        let of = |v: &[f64]| v.iter().map(f64::to_string).collect::<Vec<_>>().join(" ");
        let [a, b] = [0, 1].map(|n| of(&self.sides[n]));
        format!(
            "{}|{}|{}|{}|{a}|{b}",
            self.map, self.mode, self.skill, self.seed
        )
    }
}

/// How much better the first side did, -1 to 1.
fn margin(mode: &str, score: Score) -> f64 {
    let of = |n: usize, few: f64| {
        let (a, b) = (score[0][n].max(0.0), score[1][n].max(0.0));
        (a - b) / (a + b + few)
    };
    match mode {
        "flags" | "flying_flags" => 0.7 * of(1, 2.0) + 0.3 * of(0, 10.0),
        _ => of(0, 10.0),
    }
}

/// A match in `dir/multiplayer`, a copy of the example, as it begins.
fn begun(dir: &Path, [map, mode, skill, seed]: [&str; 4]) -> App {
    let project = dir.join("multiplayer");
    let rules = std::fs::read_to_string(project.join("game/data/match.txt")).unwrap();
    // (Those of the match before are after the empty line.)
    let rules = rules.split("\n\n").next().unwrap().to_string()
        + &format!(
            "\n\nmenu no\nmode {mode}\nskill {skill}\nbots 8\ntime_limit 0\ncapture_limit 0\ncountdown 0\n"
        );
    std::fs::write(project.join("game/data/match.txt"), rules).unwrap();
    let map = project.join(format!("maps/{map}.json"));
    let ed = Editor::open(
        &map,
        fio_editor::default_registry(None),
        crate::new_context(),
    );
    let mut a = crate::headless_app(ed.unwrap(), project);
    a.nav_map_changed();
    assert!(!a.nav_doc().meshes.is_empty(), "no navigation");
    a.toggle_play();
    let s = a.session.as_mut().unwrap();
    assert!(s.game.is_some(), "{}", a.ui.status);
    s.reseed(seed.parse().unwrap());
    a.grabbed = true;
    run(&mut a, 1);
    a
}

/// The player of this computer only watches.
fn watches(a: &mut App) {
    // (Which keys are the game's is known only once they were asked for: a
    // press before that is nobody's.)
    key(a, KeyCode::KeyV, false);
    key(a, KeyCode::KeyV, true);
    let me = state(a);
    let me = me
        .lines()
        .find(|l| l.starts_with("fighter\t!player\t"))
        .unwrap();
    assert_eq!(
        me.split('\t').nth(7),
        Some("1"),
        "not out of the match: {me}"
    );
}

/// Plays one for so many seconds.
fn played(dir: &Path, of: [&str; 4], seconds: usize) -> (Score, Option<Value>) {
    let mut a = begun(dir, of);
    watches(&mut a);
    run(&mut a, seconds * SECOND);
    // (Without its code the world goes on, and nobody learns anything.)
    let game = a.session.as_ref().unwrap().game.as_ref();
    assert!(game.is_some_and(|g| g.running()), "{}", a.ui.status);
    let mut score = Score::default();
    let fighters = state(&mut a);
    let bots = fighters.lines().filter(|l| l.starts_with("fighter\t"));
    assert!(bots.count() >= 8, "an arena needs eight bots");
    for (i, l) in fighters
        .lines()
        .filter_map(|l| l.strip_prefix("fighter\t"))
        .enumerate()
    {
        let w: Vec<&str> = l.split('\t').collect();
        if w[1] == "1" {
            score[i % 2][0] += w[3].parse::<f64>().unwrap();
            score[i % 2][1] += w[5].parse::<f64>().unwrap();
        }
    }
    a.toggle_play();
    (
        score,
        crate::persistence::said_in(&a.memory_file().unwrap()),
    )
}

/// The bots play each other everywhere, one match after another, and remember:
/// what they know then is what they are shipped with. What they have against
/// each other is forgotten.
fn practice(dir: &Path, seconds: usize, rounds: usize, seed: usize) -> String {
    let mut knows = None;
    for round in 0..rounds {
        for (n, (map, mode)) in elsewhere()
            .unwrap_or_else(|| PRACTICE.to_vec())
            .into_iter()
            .enumerate()
        {
            let seed = (seed + 100 * round + n).to_string();
            let (score, said) = played(dir, [map, mode, "mixed", &seed], seconds);
            println!("{round} {map} {mode} {score:?}");
            // (So far, for who does not want to wait for the end.)
            if let (Some(so_far), Ok(out)) = (&said, std::env::var("FIO_TRAIN_OUT")) {
                let _ = std::fs::write(out + ".part", fio_json::dumps_indent(so_far, 1));
            }
            knows = said;
        }
    }
    let mut knows = knows.expect("they learn");
    let minds = knows
        .as_object_mut()
        .and_then(|k| k.get_mut("minds"))
        .and_then(Value::as_object_mut)
        .unwrap();
    for name in minds.keys().map(|k| k.to_string()).collect::<Vec<_>>() {
        minds
            .get_mut(&*name)
            .and_then(Value::as_object_mut)
            .unwrap()
            .remove("aggro");
    }
    fio_json::dumps_indent(&knows, 1)
}

/// Who gets less far than this in so many seconds stands still.
const STILL: f64 = 60.0;
const STILL_SECONDS: usize = 3;

/// One line for each time a bot stands still in the match, alive and with no
/// enemy in view: where, and what it was at. And how many such stretches of
/// time there were in all.
fn stands(a: &mut App, [map, mode]: [&str; 2], seconds: usize) -> (usize, Vec<String>) {
    let bots = |a: &mut App| -> Vec<(String, Vec<String>, bool)> {
        let all = state(a);
        let all = all.split("\nfighter\t").skip(1);
        let one = |f: &str| {
            let (first, mind) = f.split_once('\n').unwrap_or((f, ""));
            let w: Vec<String> = first.split('\t').map(String::from).collect();
            // (Not in the match, or dead.)
            let calm = w[6] == "0" && w[7] == "-1" && !mind.contains("\nview\t");
            (w[0].clone(), w, calm)
        };
        all.map(one).filter(|b| b.1[1] == "1").collect()
    };
    let place = |a: &App, id: &str| {
        let t = &a.ed.world.things;
        let row = (0..t.len()).find(|&r| *t.ids[r] == *id).unwrap();
        (row, t.pos[row].to_array())
    };
    let (mut whole, mut lines) = (0, Vec::new());
    for time in 0..seconds / STILL_SECONDS {
        let begin = bots(a);
        let from: Vec<[f64; 3]> = begin.iter().map(|b| place(a, &b.0).1).collect();
        let mut calm: Vec<bool> = begin.iter().map(|b| b.2).collect();
        for _ in 0..4 * STILL_SECONDS {
            run(a, SECOND / 4);
            for (i, b) in bots(a).iter().enumerate() {
                let at = place(a, &b.0).1;
                let far: f64 = (0..3).map(|k| (at[k] - from[i][k]).powi(2)).sum();
                calm[i] &= b.2 && far.sqrt() < STILL;
            }
        }
        whole += begin.iter().filter(|b| b.2).count();
        let ways = a
            .session
            .as_ref()
            .unwrap()
            .monsters
            .ai
            .save_ways(&a.ed.world);
        let ways = ways.get("ways").cloned();
        for (b, _) in bots(a).iter().zip(&calm).filter(|b| *b.1) {
            let (row, [x, y, z]) = place(a, &b.0);
            let props = &a.ed.world.things.props[row];
            let is = |k: &str| {
                props
                    .get(k)
                    .map(fio_json::dumps_compact)
                    .unwrap_or_default()
            };
            let way = ways.as_ref().and_then(|w| w.as_object()?.get(&b.0));
            lines.push(format!(
                "STILL {} {} {}\t{x:.0} {y:.0} {z:.0}\t{}\twants {}\tto {}\tcalm {}\t{}",
                map,
                mode,
                time * STILL_SECONDS,
                b.1.last().unwrap(),
                b.1[11],
                is("walk_to"),
                is("non_hostile"),
                way.map(fio_json::dumps_compact).unwrap_or_default(),
            ));
        }
    }
    (whole, lines)
}

/// Arenas that are not in the package (`FIO_TRAIN_ARENAS`): a folder with
/// `maps` and `navigation`, and `assets` if they have their own.
fn with_arenas(dir: &Path) {
    if let Ok(more) = std::env::var("FIO_TRAIN_ARENAS") {
        copy(Path::new(&more), &dir.join("multiplayer"));
    }
}

/// Forget what was learned in the match before.
fn forget(dir: &Path) {
    let _ = std::fs::remove_dir_all(dir.join("multiplayer/saves"));
}

/// One of the processes that play.
struct Player(Child, ChildStdin, BufReader<ChildStdout>);

impl Player {
    fn new() -> Player {
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "multiplayer_training::trains_the_bots",
                "--ignored",
                "--nocapture",
            ])
            .env(PLAYER, "yes")
            .env("RAYON_NUM_THREADS", "1")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (to, from) = (child.stdin.take().unwrap(), child.stdout.take().unwrap());
        Player(child, to, BufReader::new(from))
    }

    fn play(&mut self, m: &Match) -> Score {
        writeln!(self.1, "{}", m.line()).unwrap();
        let mut line = String::new();
        loop {
            line.clear();
            assert!(
                self.2.read_line(&mut line).unwrap() > 0,
                "a player has stopped: {}",
                m.line()
            );
            if let Some((_, said)) = line.split_once("SCORE ") {
                let n: Vec<f64> = said
                    .split_whitespace()
                    .map(|w| w.parse().unwrap())
                    .collect();
                return [[n[0], n[1]], [n[2], n[3]]];
            }
        }
    }
}

/// Plays all of `matches`, some at a time, and how much better the first side
/// did in each.
fn all(players: &mut [Player], matches: &[Match]) -> Vec<f64> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let done = std::sync::Mutex::new(vec![0.0; matches.len()]);
    std::thread::scope(|scope| {
        for p in players {
            scope.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(m) = matches.get(i) else { return };
                let score = p.play(m);
                println!("      {i} {} {} {score:?}", m.map, m.mode);
                done.lock().unwrap()[i] = margin(m.mode, score);
            });
        }
    });
    done.into_inner().unwrap()
}

/// What they train in: every mode, in the arenas made for it.
const WHERE: [(&str, &str); 6] = [
    ("DM_Retro", "free"),
    ("DM_Fan", "free"),
    ("CTF_Tunnel", "flags"),
    ("crossfire", "flags"),
    ("CTF_Fortress", "flying_flags"),
    ("DM_Retro", "teams"),
];

/// The same with `FIO_TRAIN_FLYING`.
const WHERE_FLYING: [(&str, &str); 5] = [
    ("DM_Retro", "flying"),
    ("crossfire", "flying_flags"),
    ("CTF_Fortress", "flying_flags"),
    ("CTF_Fortress", "flying"),
    ("crossfire", "flying"),
];

/// Where they play instead, if `FIO_TRAIN_WHERE` says: `DM_Retro free,
/// CTF_Fortress flying_flags`.
fn elsewhere() -> Option<Vec<(&'static str, &'static str)>> {
    let said: &'static str = std::env::var("FIO_TRAIN_WHERE").ok()?.leak();
    let one = |w: &'static str| w.trim().split_once(' ').expect("a map and a mode");
    Some(said.split(',').map(one).collect())
}

fn places() -> Vec<(&'static str, &'static str)> {
    elsewhere().unwrap_or_else(|| match std::env::var("FIO_TRAIN_FLYING") {
        Ok(_) => WHERE_FLYING.to_vec(),
        Err(_) => WHERE.to_vec(),
    })
}

/// Each arena as long as the next, in the mode it is best with and another.
const PRACTICE: [(&str, &str); 11] = [
    ("DM_Retro", "free"),
    ("DM_Fan", "free"),
    ("CTF_Tunnel", "flags"),
    ("crossfire", "flags"),
    ("CTF_Fortress", "flying_flags"),
    ("DM_Retro", "teams"),
    ("DM_Fan", "teams"),
    ("CTF_Tunnel", "flying_flags"),
    ("crossfire", "flying_flags"),
    ("DM_Retro", "flying"),
    ("DM_Fan", "flying"),
];

/// `a` against `b`, both ways round, `rounds` times everywhere.
fn against(a: &[f64], b: &[f64], rounds: u64, seed: u64) -> Vec<(Match, f64)> {
    let mut matches = Vec::new();
    for round in 0..rounds {
        for (n, (map, mode)) in places().into_iter().enumerate() {
            let skill = ["normal", "hard", "easy"][(round as usize + n) % 3];
            for way in [1.0, -1.0] {
                let sides = if way > 0.0 { [a, b] } else { [b, a] }.map(<[f64]>::to_vec);
                let seed = seed + 100 * round + n as u64;
                matches.push((
                    Match {
                        map,
                        mode,
                        skill,
                        seed,
                        sides,
                    },
                    way,
                ));
            }
        }
    }
    matches
}

/// The mean, and how far it may be off (95 times in 100).
fn mean(all: &[f64]) -> (f64, f64) {
    let n = all.len() as f64;
    let m = all.iter().sum::<f64>() / n;
    let var = all.iter().map(|v| (v - m).powi(2)).sum::<f64>() / (n - 1.0).max(1.0);
    (m, 1.96 * (var / n).sqrt())
}

/// How `a` fares against `b`, by mode; each both ways round counts as one.
fn compare(players: &mut [Player], a: &[f64], b: &[f64], rounds: u64, seed: u64) -> (f64, f64) {
    let matches = against(a, b, rounds, seed);
    let (list, ways): (Vec<Match>, Vec<f64>) = matches.into_iter().unzip();
    let got = all(players, &list);
    let pairs: Vec<(usize, f64)> = got
        .chunks(2)
        .zip(ways.chunks(2))
        .enumerate()
        .map(|(n, (g, w))| (n % places().len(), (g[0] * w[0] + g[1] * w[1]) / 2.0))
        .collect();
    for (n, (map, mode)) in places().iter().enumerate() {
        let here: Vec<f64> = pairs.iter().filter(|p| p.0 == n).map(|p| p.1).collect();
        let (m, off) = mean(&here);
        println!(
            "   {map} {mode}: {m:+.3} +-{off:.3} of {} pairs",
            here.len()
        );
    }
    mean(&pairs.iter().map(|p| p.1).collect::<Vec<_>>())
}

/// Bots keep moving, on foot and in the air, also while the player lies dead
/// and watches their killer; one that flies gets off from every place it can
/// come back at.
#[test]
fn bots_do_not_stand_about() {
    let dir = folder("stands");
    copy(&example("multiplayer"), &dir.join("multiplayer"));
    let mut a = begun(&dir, ["CTF_Tunnel", "flying_flags", "mixed", "1000000"]);
    run(&mut a, 2 * SECOND);
    a.session.as_mut().unwrap().players.vitals.health = 0.0;
    let (whole, lines) = stands(&mut a, ["CTF_Tunnel", "flying_flags"], 24);
    assert!(
        a.session.as_ref().unwrap().players.vitals.dead,
        "the player is not dead"
    );
    assert!(
        whole > 20 && lines.len() * 10 < whole,
        "{whole}: {lines:#?}"
    );
    a.toggle_play();
    std::fs::remove_dir_all(dir).unwrap();
}

/// `FIO_TRAIN` is `train`, `compare` (brain.txt with the table in
/// `FIO_TRAIN_WITH`), `practice` or `still`; the rest is in the README.
#[test]
#[ignore = "trains the bots of Multiplayer: takes an hour"]
fn trains_the_bots() {
    let number = |name, or: &str| var(name, or).parse::<usize>().unwrap();
    let ranges = ranges();
    let write = |file: &Path, numbers: &mut dyn Iterator<Item = f64>| {
        let lines = ranges
            .iter()
            .zip(numbers)
            .map(|(r, n)| format!("{} {n}\n", r.0));
        std::fs::write(file, lines.collect::<String>()).unwrap();
    };
    if std::env::var(PLAYER).is_ok() {
        let dir = folder("training");
        copy(&example("multiplayer"), &dir.join("multiplayer"));
        with_arenas(&dir);
        let data = dir.join("multiplayer/game/data");
        for line in std::io::stdin().lines() {
            let line = line.unwrap();
            let w: Vec<&str> = line.split('|').collect();
            for (file, n) in [("brain.txt", 4), ("rival.txt", 5)] {
                write(
                    &data.join(file),
                    &mut w[n].split(' ').map(|v| v.parse().unwrap()),
                );
            }
            forget(&dir);
            let (score, _) = played(
                &dir,
                [w[0], w[1], w[2], w[3]],
                number("FIO_TRAIN_SECONDS", "240"),
            );
            let [a, b] = score;
            println!("SCORE {} {} {} {}", a[0], a[1], b[0], b[1]);
        }
        return std::fs::remove_dir_all(dir).unwrap();
    }
    let read = |file: &Path| -> Vec<f64> {
        let has = table(&std::fs::read_to_string(file).unwrap());
        let of = |r: &(String, f64, f64)| has.iter().find(|h| h.0 == r.0).expect(&r.0).1;
        ranges.iter().map(of).collect()
    };
    let shipped = match std::env::var("FIO_TRAIN_FROM") {
        Ok(from) => read(Path::new(&from)),
        Err(_) => read(&example("multiplayer").join("game/data/brain.txt")),
    };
    let out = var("FIO_TRAIN_OUT", "/tmp/brain.txt");
    let seed = number("FIO_TRAIN_SEED", "1") as u64 * 1_000_000;
    let rounds = number("FIO_TRAIN_ROUNDS", "1") as u64;
    if var("FIO_TRAIN", "") == "practice" {
        let dir = folder("practice");
        copy(&example("multiplayer"), &dir.join("multiplayer"));
        with_arenas(&dir);
        // From nothing, or from what they know already.
        if std::env::var("FIO_TRAIN_MORE").is_err() {
            let _ = std::fs::remove_file(dir.join("multiplayer/game/data/practice.json"));
        }
        let knows = practice(
            &dir,
            number("FIO_TRAIN_SECONDS", "300"),
            rounds as usize,
            seed as usize,
        );
        std::fs::write(&out, knows).unwrap();
        return std::fs::remove_dir_all(dir).unwrap();
    }
    if var("FIO_TRAIN", "") == "still" {
        let dir = folder("still");
        copy(&example("multiplayer"), &dir.join("multiplayer"));
        with_arenas(&dir);
        let seconds = number("FIO_TRAIN_SECONDS", "240");
        for (map, mode) in places() {
            for round in 0..rounds {
                forget(&dir);
                let seed = (seed + round).to_string();
                let mut a = begun(&dir, [map, mode, "mixed", &*seed]);
                // (Else they stand where they begin, are killed now and then
                // and come back late.)
                if std::env::var("FIO_TRAIN_WATCH").is_ok() {
                    watches(&mut a);
                }
                let (whole, lines) = stands(&mut a, [map, mode], seconds);
                a.toggle_play();
                lines.iter().for_each(|l| println!("{l}"));
                println!("OF {map} {mode} {seed}: {} still of {whole}", lines.len());
            }
        }
        return std::fs::remove_dir_all(dir).unwrap();
    }
    let mut players: Vec<Player> = (0..number("FIO_TRAIN_PLAYERS", "4"))
        .map(|_| Player::new())
        .collect();
    match &*var("FIO_TRAIN", "train") {
        "compare" => {
            let with = read(Path::new(&var("FIO_TRAIN_WITH", &out)));
            let (m, off) = compare(&mut players, &with, &shipped, rounds, seed);
            println!("ALL {m:+.4} +-{off:.4}");
        }
        _ => train(
            &mut players,
            &ranges,
            &shipped,
            rounds,
            seed,
            &mut |numbers| {
                write(Path::new(&out), &mut numbers.iter().copied());
            },
        ),
    }
    for Player(mut child, to, _) in players {
        drop(to);
        child.wait().unwrap();
    }
}

/// Each generation some try numbers around those of now, against those of now
/// or, every other time, against those it began with; from the better half, the best the most,
/// come the next (evolution strategies, with a step for each number).
fn train(
    players: &mut [Player],
    ranges: &[(String, f64, f64)],
    first: &[f64],
    rounds: u64,
    seed: u64,
    keep: &mut dyn FnMut(&[f64]),
) {
    let number = |name, or: &str| var(name, or).parse::<usize>().unwrap();
    let (tries, generations) = (
        number("FIO_TRAIN_TRIES", "24"),
        number("FIO_TRAIN_GENERATIONS", "12"),
    );
    let unit = |v: &[f64]| -> Vec<f64> {
        v.iter()
            .zip(ranges)
            .map(|(v, r)| (v - r.1) / (r.2 - r.1))
            .collect()
    };
    let real = |v: &[f64]| -> Vec<f64> {
        v.iter()
            .zip(ranges)
            .map(|(v, r)| r.1 + v * (r.2 - r.1))
            .collect()
    };
    let (mut now, mut step) = (unit(first), vec![0.15; first.len()]);
    // `FIO_TRAIN_STATE`: a file it goes on from if it is there, and leaves
    // off in after each generation; no other begins after so many minutes.
    let state = std::env::var("FIO_TRAIN_STATE").ok();
    let (minutes, began) = (
        number("FIO_TRAIN_MINUTES", "100000") as u64,
        std::time::Instant::now(),
    );
    let was = state.as_ref().and_then(|f| std::fs::read_to_string(f).ok());
    let mut from = 0;
    if let Some(was) = was {
        let of = |l: &str| -> Vec<f64> { l.split(' ').map(|v| v.parse().unwrap()).collect() };
        let l: Vec<&str> = was.lines().collect();
        (from, now, step) = (l[0].parse().unwrap(), of(l[1]), of(l[2]));
        assert!(now.len() == first.len() && step.len() == first.len());
    }
    for generation in from..generations as u64 {
        if began.elapsed().as_secs() >= minutes * 60 {
            break;
        }
        let mut dice = fio_dice::Random::new(seed + generation);
        let mut bell = || (0..12).map(|_| dice.unit()).sum::<f64>() - 6.0;
        let mut all_tries = Vec::new();
        for _ in 0..tries / 2 {
            // Each and its mirror image: luck does not lean one way.
            let by: Vec<f64> = step.iter().map(|s| s * bell()).collect();
            for way in [1.0, -1.0] {
                all_tries.push(
                    now.iter()
                        .zip(&by)
                        .map(|(n, b)| (n + way * b).clamp(0.0, 1.0))
                        .collect::<Vec<f64>>(),
                );
            }
        }
        let mut matches = Vec::new();
        for (n, t) in all_tries.iter().enumerate() {
            let foe = if generation % 2 == 0 {
                real(&now)
            } else {
                first.to_vec()
            };
            let luck = seed + 10_000 * (generation + 1);
            matches.extend(
                against(&real(t), &foe, rounds, luck)
                    .into_iter()
                    .map(|m| (n, m)),
            );
        }
        let list: Vec<Match> = matches.iter().map(|m| m.1 .0.clone()).collect();
        let got = all(players, &list);
        let mut worth = vec![Vec::new(); tries];
        for ((n, (_, way)), g) in matches.iter().zip(&got) {
            worth[*n].push(g * way);
        }
        let worth: Vec<f64> = worth.iter().map(|w| mean(w).0).collect();
        let mut order: Vec<usize> = (0..tries).collect();
        order.sort_by(|a, b| worth[*b].total_cmp(&worth[*a]));
        let half = tries / 2;
        let weights: Vec<f64> = (0..half)
            .map(|i| (half as f64 + 0.5).ln() - (i as f64 + 1.0).ln())
            .collect();
        let whole: f64 = weights.iter().sum();
        let of = |f: &dyn Fn(&[f64]) -> f64| -> f64 {
            order
                .iter()
                .zip(&weights)
                .map(|(&i, w)| w * f(&all_tries[i]))
                .sum::<f64>()
                / whole
        };
        let next: Vec<f64> = (0..now.len()).map(|k| of(&|t| t[k])).collect();
        for k in 0..now.len() {
            let spread = of(&|t| (t[k] - now[k]).powi(2)).sqrt();
            step[k] = (0.8 * step[k] + 0.2 * spread).clamp(0.03, 0.25);
        }
        now = next;
        keep(&real(&now));
        if let Some(f) = &state {
            let row = |v: &[f64]| v.iter().map(f64::to_string).collect::<Vec<_>>().join(" ");
            let text = format!("{}\n{}\n{}\n", generation + 1, row(&now), row(&step));
            std::fs::write(f, text).unwrap();
        }
        println!(
            "generation {generation}: best {:+.3}, better half {:+.3}, all {:+.3}",
            worth[order[0]],
            order[..half].iter().map(|&i| worth[i]).sum::<f64>() / half as f64,
            mean(&worth).0
        );
        let said = ranges
            .iter()
            .zip(real(&now))
            .map(|(r, v)| format!("{} {v:.2}", r.0));
        println!("   {}", said.collect::<Vec<_>>().join(", "));
    }
}
