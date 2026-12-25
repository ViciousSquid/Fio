//! The dice do what Miniwind's do (`game/tests/test_diceroll.py`,
//! `test_dice_checks.py`), and the numbers are the same after the same seed.

use fio_dice::probability::{all_of, any_of, at_least, tries_for};
use fio_dice::*;

fn dice(text: &str) -> Dice {
    text.parse().unwrap_or_else(|e| panic!("{text}: {e}"))
}

/// Gives these, whatever it is asked for.
struct Given(Vec<i64>);

impl Source for Given {
    fn whole(&mut self, _: i64, _: i64) -> i64 {
        self.0.remove(0)
    }
}

#[test]
fn an_expression_is_read_as_miniwind_reads_it() {
    let r = dice("d20 + 2d6 - 3").roll(&mut Given(vec![11, 4, 2]), None);
    assert_eq!((r.total, r.added), (14, -3));
    assert_eq!((r.faces, r.sides), (vec![11, 4, 2], vec![20, 6, 6]));
    assert_eq!(r.dice, "d20 + 2d6 - 3");
    let r = dice("2D8-1d4").roll(&mut Given(vec![8, 1, 3]), None);
    assert_eq!((r.total, r.faces), (6, vec![8, 1, 3]));
    for (text, range) in [("2d6+3", (5, 15)), ("1d4-1d6", (-5, 3)), ("d3+0", (1, 3))] {
        assert_eq!(dice(text).range(), range, "{text}");
    }
}

#[test]
fn what_is_not_dice_is_refused() {
    for text in [
        "",
        " ",
        "1d20oops",
        "7",
        "1d",
        "d",
        "0d6",
        "1d1",
        "1001d6",
        "1d10001",
        "2d6 3",
        "1d6+",
        "1d6++2",
        "99999999999999999999d6",
        "1d6+99999999999999999999",
        "hello",
        "1d6+é",
    ] {
        assert!(text.parse::<Dice>().is_err(), "{text:?}");
    }
    assert!(vec!["d6"; 200].join("+").parse::<Dice>().is_err());
}

#[test]
fn a_target_is_reached_or_not() {
    let roll = |n| dice("1d20").roll(&mut Given(vec![n]), Some(14));
    assert_eq!(roll(14).success(), Some(true));
    assert_eq!(roll(13).success(), Some(false));
    assert_eq!(roll(7).to_string(), "7 (need 14+): FAILED");
    let r = dice("1d20").roll(&mut Given(vec![7]), None);
    assert_eq!((r.success(), r.to_string()), (None, "7".into()));
}

#[test]
fn advantage_keeps_the_better_of_two() {
    let two = |best| dice("1d20").roll_twice(&mut Given(vec![5, 12]), None, best);
    assert_eq!(two(Best::Advantage).total, 12);
    assert_eq!(two(Best::Disadvantage).total, 5);
}

#[test]
fn a_chance_becomes_a_check_on_a_d20() {
    let faces = [0.0, 0.25, 0.5, 0.75, 1.0].map(|c| check_faces(c, CHECK_DIE));
    assert_eq!(faces, [0, 5, 10, 15, 20]);
    // Never unrollable, and never a free pass.
    assert_eq!([0.001, 0.999].map(|c| check_faces(c, CHECK_DIE)), [1, 19]);
    assert_eq!(
        [f64::NAN, -5.0, 12.0].map(|c| check_faces(c, CHECK_DIE)),
        [0, 0, 20]
    );
    assert_eq!(
        [0.0, 0.25, 1.0].map(|c| check_target(c, CHECK_DIE)),
        [21, 16, 1]
    );
    let mut r = Random::new(7);
    for chance in [0.25, 0.5, 0.75] {
        let target = Some(check_target(chance, CHECK_DIE));
        let won = (0..4000).filter(|_| dice("1d20").roll(&mut r, target).success() == Some(true));
        assert!((won.count() as f64 / 4000.0 - chance).abs() < 0.03);
    }
}

#[test]
fn the_odds_are_exact() {
    let odds = dice("2d6").odds().unwrap();
    assert_eq!(
        [2, 7, 12].map(|n| odds.exactly(n)),
        [1.0 / 36.0, 6.0 / 36.0, 1.0 / 36.0]
    );
    assert_eq!(odds.totals().len(), 11);
    assert!((odds.at_least(2) - 1.0).abs() < 1e-12);
    let odds = dice("d4-d6+10").odds().unwrap();
    assert_eq!(
        (odds.exactly(5), odds.exactly(10), odds.exactly(13)),
        (1.0 / 24.0, 4.0 / 24.0, 1.0 / 24.0)
    );
    assert!((dice("1d20").odds_of(14).unwrap() - 0.35).abs() < 1e-12);
    assert!(dice("1000d10000").odds().is_none());
}

#[test]
fn a_flat_maximum_becomes_the_fewest_dice() {
    for (most, text) in [
        (1, "1d4"),
        (6, "1d6"),
        (7, "1d8"),
        (20, "1d20"),
        (24, "2d12"),
    ] {
        let d = Dice::reaching(most);
        assert_eq!(d.to_string(), text);
        assert_eq!(d, dice(text));
    }
}

#[test]
fn the_last_fifty_rolls_are_kept() {
    let (mut h, mut r) = (History::default(), Random::new(1));
    for i in 0..53 {
        let by = ["luck", ""][(i % 2) as usize].to_string();
        h.keep(Rolled {
            by,
            to: if i % 2 == 0 {
                Where::View
            } else {
                Where::Silent
            },
            ..dice("1d20").roll(&mut r, Some(i)).into()
        });
    }
    let targets: Vec<_> = h.rolls().map(|r| r.roll.target.unwrap()).collect();
    assert_eq!(targets, (3..53).collect::<Vec<_>>());
    let last = h.last().unwrap();
    assert_eq!(
        (last.roll.target, last.number, h.made()),
        (Some(52), 53, 53)
    );
    h.clear();
    assert_eq!((h.rolls().len(), h.made()), (0, 53));
}

#[test]
fn every_face_comes_as_often_as_the_others() {
    let mut r = Random::new(DEFAULT_SEED);
    let mut met = [0u32; 6];
    for _ in 0..60_000 {
        met[r.whole(1, 6) as usize - 1] += 1;
    }
    assert!(met.iter().all(|n| (9_600..10_400).contains(n)), "{met:?}");
    assert!((0..1000).all(|_| (-3..=3).contains(&r.whole(3, -3))));
    r.whole(i64::MIN, i64::MAX);
    assert_eq!(r.whole(5, 5), 5);
}

#[test]
fn the_same_seed_gives_the_same_numbers() {
    let draw = |mut r: Random| [(); 4].map(|_| r.whole(1, 100));
    assert_eq!(draw(Random::new(5)), draw(Random::new(5)));
    assert_ne!(draw(Random::new(5)), draw(Random::new(6)));
    // A save keeps where it is.
    let mut a = Random::new(5);
    a.word();
    assert_eq!(draw(Random::new(a.state())), draw(a));
    // Streams of one seed go their own ways.
    assert_ne!(
        draw(Random::stream(5, "logic")),
        draw(Random::stream(5, "game"))
    );
    // SplitMix64's own first number after 0.
    assert_eq!(Random::new(0).word(), 0xE220_A839_7B1D_CDAF);
}

#[test]
fn who_chooses_the_seed() {
    assert_eq!(Seeding::Same.seed(None), 1234);
    assert_eq!(Seeding::Fresh.seed(Some(9)), 9);
    assert_eq!(Seeding::Fixed(3).seed(Some(9)), 3);
    let fresh: std::collections::BTreeSet<_> = (0..20).map(|_| Seeding::Fresh.seed(None)).collect();
    assert!(fresh.len() > 15);
    assert_eq!((seed_of(" 42 "), seed_of("  ")), (Some(42), None));
    assert_eq!(seed_of("orchard"), seed_of("orchard "));
    assert_ne!(seed_of("orchard"), seed_of("Orchard"));
}

#[test]
fn a_list_is_picked_from_and_shuffled() {
    let mut r = Random::new(2);
    assert_eq!(r.pick::<u8>(&[]), None);
    let mut list: Vec<u32> = (0..50).collect();
    r.shuffle(&mut list);
    assert!(list.iter().enumerate().any(|(i, n)| i as u32 != *n));
    list.sort();
    assert_eq!(list, (0..50).collect::<Vec<_>>());
    assert!(!r.chance(0.0) && r.chance(1.0));
}

fn near(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} is not {b}");
}

#[test]
fn chances_are_put_together() {
    near(all_of(&[0.5, 0.5, 0.2]), 0.05);
    near(any_of(&[0.5, 0.5, 0.2]), 0.8);
    near(any_of(&[]), 0.0);
    // A six in four throws; two sixes or more in twenty-four.
    near(at_least(1, 4, 1.0 / 6.0), 1.0 - (5.0f64 / 6.0).powi(4));
    let (five, n) = (5.0f64 / 6.0, 24);
    let none_or_one = five.powi(n) + 24.0 * five.powi(n - 1) / 6.0;
    near(at_least(2, 24, 1.0 / 6.0), 1.0 - none_or_one);
    assert_eq!(
        [
            at_least(0, 0, 0.3),
            at_least(4, 3, 1.0),
            at_least(3, 3, 1.0)
        ],
        [1.0, 0.0, 1.0]
    );
    assert_eq!((tries_for(0.25), tries_for(0.0)), (Some(4.0), None));
}

#[test]
fn what_is_known_of_dice_before_they_fall() {
    let odds = dice("2d6").odds().unwrap();
    near(odds.mean(), 7.0);
    near(odds.spread(), (35.0f64 / 6.0).sqrt());
    near(odds.between(6, 8), 16.0 / 36.0);
    near(odds.at_most(4) + odds.at_least(5), 1.0);
    assert_eq!((odds.exactly(1), odds.between(8, 6)), (0.0, 0.0));
    let d20 = dice("1d20").odds().unwrap();
    assert_eq!([0.35, 1.0, 0.05].map(|c| d20.target_for(c)), [14, 1, 20]);
}

#[test]
fn numbers_of_other_shapes() {
    let mut r = Random::new(3);
    assert!((0..1000).all(|_| (-2.5..4.0).contains(&r.between(-2.5, 4.0))));
    let bell: Vec<f64> = (0..20_000).map(|_| r.bell(10.0, 2.0)).collect();
    let within = bell.iter().filter(|n| (**n - 10.0).abs() < 2.0).count();
    assert!((13_300..14_000).contains(&within), "{within}");
    let mut met = [0; 4];
    for _ in 0..40_000 {
        met[r.weighted(&[1.0, 0.0, 3.0, f64::NAN]).unwrap()] += 1;
    }
    assert!(
        (9_600..10_400).contains(&met[0]) && met[1] + met[3] == 0,
        "{met:?}"
    );
    assert_eq!((r.weighted(&[0.0, -1.0]), r.weighted(&[])), (None, None));
}

#[test]
fn dice_are_asked_for_with_a_target() {
    let ask = |text: &str| {
        text.parse::<Ask>()
            .unwrap_or_else(|e| panic!("{text}: {e}"))
    };
    let all = |text| {
        (
            ask(text).dice.to_string(),
            ask(text).target,
            ask(text).twice,
        )
    };
    assert_eq!(all("2d6 + 3"), ("2d6 + 3".into(), None, None));
    assert_eq!(all(" 1d20 14 "), ("1d20".into(), Some(14), None));
    assert_eq!(
        all("d6-1 2 Advantage"),
        ("d6-1".into(), Some(2), Some(Best::Advantage))
    );
    assert_eq!(
        all("1d20 disadvantage"),
        ("1d20".into(), None, Some(Best::Disadvantage))
    );
    assert_eq!(
        ask("1d20 14 advantage")
            .roll(&mut Given(vec![5, 12]))
            .to_string(),
        "12 (need 14+): FAILED"
    );
    for text in ["", "advantage", "1d20 x", "14", "1d20 14 2"] {
        assert!(text.parse::<Ask>().is_err(), "{text:?}");
    }
}

#[test]
fn one_line_says_all_about_a_roll() {
    let read = |text: &str| text.parse::<Order>();
    let o = read("2d6+3 10 advantage times 3 for the strong door window Score Board scale 2 size 400x200 speed 0.5 hold 9 seed 7").unwrap();
    assert_eq!(o.ask, "2d6+3 10 advantage".parse().unwrap());
    assert_eq!(
        (o.times, o.label.as_str(), o.seed),
        (3, "the strong door", Some(7))
    );
    assert_eq!(o.to, Some(Where::Gui("Score Board".into())));
    assert_eq!(
        (o.look.percent, o.look.size, o.look.speed),
        (Some(200), Some((400, 200)), Some(50))
    );
    // Said the way of a command line, in any order.
    assert_eq!(read("--window=\"Score Board\" --scale=2 --speed=0.5 --hold=9 --times=3 --seed=7 --size=400x200 --for=\"the strong door\" 2d6+3 10 advantage"), Ok(o));
    for (text, to) in [
        ("1d6", None),
        ("1d6 silent", Some(Where::Silent)),
        ("1d6 text", Some(Where::Text)),
        ("1d6 console", Some(Where::Console)),
        ("1d6 window", Some(Where::Window)),
        ("1d6 view", Some(Where::View)),
        ("1d6 window view", Some(Where::View)),
        ("1d6 in game", Some(Where::View)),
        ("1d6 for luck window dice", Some(Where::Window)),
        // A keyword in quotes is a name.
        ("1d6 window \"times\"", Some(Where::Gui("times".into()))),
    ] {
        assert_eq!(read(text).unwrap().to, to, "{text}");
    }
    for wrong in [
        "",
        "sheep",
        "1d6 times 0",
        "1d6 times 51",
        "1d6 scale",
        "1d6 scale big",
        "1d6 size 4",
        "1d6 seed",
        "1d6 hold -1",
    ] {
        assert!(read(wrong).is_err(), "{wrong}");
    }
    // Dice of one's own, where the text names none.
    assert_eq!(
        Order::read("times 2 advantage", "3d6").unwrap().ask,
        "3d6 advantage".parse().unwrap()
    );
    assert_eq!(
        Order::read("1d4 silent", "3d6").unwrap().ask,
        "1d4".parse().unwrap()
    );
}

#[test]
fn a_roll_is_announced_by_its_dice() {
    for (text, says) in [
        ("1d9", "Rolled a D9"),
        ("d20", "Rolled a D20"),
        ("1d20 14 advantage", "Rolled a D20 with advantage"),
        ("2d6+3", "Rolled 2D6+3"),
        ("1d20+1d4", "Rolled 1D20+1D4"),
        ("10d6", "Rolled 10D6"),
    ] {
        assert_eq!(text.parse::<Ask>().unwrap().announced(""), says);
    }
    assert_eq!(
        "d6".parse::<Ask>().unwrap().announced("the lock"),
        "Rolled a D6 for the lock"
    );
}
