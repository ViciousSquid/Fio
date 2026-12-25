//! LogicDice through the real I/O handlers: asked by inputs, it answers by
//! outputs.

mod common;

use common::*;
use fio_dice::{Random, Source, Where};
use fio_json::Value;
use fio_logic::{register_all_input_handlers, EntityRef, IoManager};

/// A LogicDice named "dice", its outputs of its own all known to the host.
fn bench(extra: &[(&str, Value)]) -> (IoManager, MockHost, EntityRef) {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let mut host = MockHost::new();
    let mut props = vec![("dice", s("1d6"))];
    props.extend(extra.iter().cloned());
    let e = host.thing("logic_dice", "dice", &props);
    (io, host, e)
}

/// What an input has it answer: each output, with what it says.
fn ask(
    b: &mut (IoManager, MockHost, EntityRef),
    input: &str,
    param: &str,
) -> Vec<(String, String)> {
    let (io, host, e) = b;
    host.fired.clear();
    send_from(io, host, *e, input, param, *e);
    let fired = host.fired.iter().filter(|(who, _, _)| who == "dice");
    fired
        .map(|(_, output, value)| (output.clone(), value.clone().unwrap_or_default()))
        .collect()
}

fn answers(pairs: &[(&str, &str)]) -> Vec<(String, String)> {
    pairs
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// The manager's next draws, as the map's own seed gives them.
fn next(b: &(IoManager, MockHost, EntityRef)) -> Random {
    b.0.random.clone()
}

#[test]
fn a_roll_says_what_it_came_to_and_whether_that_is_enough() {
    let mut b = bench(&[("target", s("4"))]);
    for _ in 0..20 {
        let n = next(&b).whole(1, 6).to_string();
        let own = format!("OnRoll_{n}");
        let won = if n.parse::<i64>().unwrap() >= 4 {
            "OnSuccess"
        } else {
            "OnFailure"
        };
        assert_eq!(
            ask(&mut b, "Roll", ""),
            answers(&[("OnRoll", &n), (&own, &n), (won, &n)])
        );
    }
    // Other dice for once: too many totals for an output each.
    let got = ask(&mut b, "Roll", "3d20+5");
    assert_eq!(got.len(), 2, "{got:?}");
    assert_eq!(
        ask(&mut b, "Roll", "2d20 41").last().unwrap().0,
        "OnFailure"
    );
    // Not dice: said, and nothing else happens.
    assert_eq!(ask(&mut b, "Roll", "3 sheep"), []);
    assert_eq!(b.1.errors().len(), 1);
    ask(&mut b, "Disable", "");
    assert_eq!(ask(&mut b, "Roll", ""), []);
}

#[test]
fn it_answers_with_numbers_and_odds() {
    let mut b = bench(&[("dice", s("1d20")), ("target", s("14"))]);
    let n = next(&b).whole(3, 9).to_string();
    assert_eq!(
        ask(&mut b, "RandomNumber", "3, 9"),
        answers(&[("OnResult", &n)])
    );
    let got = ask(&mut b, "RandomNumber", "0,1.0");
    assert!(
        (0.0..1.0).contains(&got[0].1.parse::<f64>().unwrap()),
        "{got:?}"
    );
    let chance = |got: Vec<(String, String)>| got[0].1.parse::<f64>().unwrap();
    assert!((chance(ask(&mut b, "Odds", "")) - 0.35).abs() < 1e-12);
    assert!((chance(ask(&mut b, "Odds", "20")) - 0.05).abs() < 1e-12);
    assert!((chance(ask(&mut b, "Odds", "2d6,7")) - 21.0 / 36.0).abs() < 1e-12);
    // (A check is a d20 with the target of its chance.)
    ask(&mut b, "Check", "35%");
    assert_eq!(b.0.rolls.last().unwrap().roll.target, Some(14));
    let before = next(&b);
    for (input, param) in [
        ("RandomNumber", "3"),
        ("RandomNumber", "1,nan"),
        ("Check", "often"),
        ("Odds", "x"),
    ] {
        assert_eq!(ask(&mut b, input, param), [], "{input} {param}");
    }
    assert_eq!((b.1.errors().len(), next(&b)), (4, before));
}

#[test]
fn the_last_fifty_results_can_be_asked_for_and_cleared() {
    let mut b = bench(&[]);
    assert_eq!(ask(&mut b, "GetResult", ""), answers(&[("OnNoResult", "")]));
    let all: Vec<i64> = (0..60)
        .map(|_| ask(&mut b, "Roll", "")[0].1.parse().unwrap())
        .collect();
    let kept = &all[10..];
    let told = |b: &mut _, what: &str| ask(b, "GetResult", what)[0].1.clone();
    assert_eq!(told(&mut b, ""), kept[49].to_string());
    assert_eq!(told(&mut b, "2"), kept[48].to_string());
    assert_eq!(told(&mut b, "50"), kept[0].to_string());
    let sum: i64 = kept.iter().sum();
    assert_eq!(told(&mut b, "sum"), sum.to_string());
    assert_eq!(
        told(&mut b, "average").parse::<f64>().unwrap(),
        sum as f64 / 50.0
    );
    assert_eq!(
        [told(&mut b, "highest"), told(&mut b, "Lowest")],
        ["6", "1"]
    );
    assert_eq!(told(&mut b, "count"), "50");
    assert_eq!(ask(&mut b, "GetResult", "51"), []);
    ask(&mut b, "ClearResults", "");
    assert_eq!(told(&mut b, "count"), "0");
    assert_eq!(
        ask(&mut b, "GetResult", "highest"),
        answers(&[("OnNoResult", "")])
    );
}

#[test]
fn a_seed_of_its_own_leaves_the_maps_alone() {
    let rolls =
        |b: &mut _| -> Vec<String> { (0..8).map(|_| ask(b, "Roll", "")[0].1.clone()).collect() };
    let mut b = bench(&[("seed", s("orchard"))]);
    let of_map = next(&b);
    let first = rolls(&mut b);
    assert_ne!(first, rolls(&mut b));
    assert_eq!(next(&b), of_map);
    ask(&mut b, "SetSeed", "orchard");
    assert_eq!(rolls(&mut b), first);
    ask(&mut b, "SetSeed", "");
    rolls(&mut b);
    assert_ne!(next(&b), of_map);
}

#[test]
fn the_parameter_of_a_roll_says_where_it_is_seen_and_how() {
    let mut b = bench(&[("box_scale", s("3"))]);
    ask(
        &mut b,
        "Roll",
        "times 3 window Board speed 2 for the lock seed 5",
    );
    let kept: Vec<_> = b.0.rolls.rolls().cloned().collect();
    assert_eq!(kept.len(), 3);
    let one = &kept[0];
    assert_eq!(
        (one.by.as_str(), one.label.as_str(), &one.to),
        ("dice", "the lock", &Where::Gui("Board".into()))
    );
    assert_eq!((one.look.percent, one.look.speed), (Some(300), Some(200)));
    // Its screens find it, those of others do not.
    assert!(b.0.rolls.last_of("Board").is_some() && b.0.rolls.last_of("dice").is_some());
    assert!(b.0.rolls.last_of("Other").is_none());
    // The seed was for that alone: the map's numbers have not moved.
    let (before, fell) = (
        next(&b),
        kept.iter().map(|r| r.roll.total).collect::<Vec<_>>(),
    );
    ask(&mut b, "Roll", "times 3 seed 5");
    assert_eq!(
        b.0.rolls
            .rolls()
            .skip(3)
            .map(|r| r.roll.total)
            .collect::<Vec<_>>(),
        fell
    );
    assert_eq!(next(&b), before);
}

#[test]
fn a_logicstate_asks_the_dice_and_keeps_what_they_say() {
    let (mut io, mut host, dice) = bench(&[]);
    let store = host.logic_state("store", &[("store_name", s("dice_test"))]);
    let mut say = |to: EntityRef, input: &str, param: &str| {
        host.fired.clear();
        send_from(&mut io, &mut host, to, input, param, to);
        let fired = host.fired.iter().filter(|(who, _, _)| who == "store");
        fired
            .map(|(_, output, value)| format!("{output} {}", value.clone().unwrap_or_default()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        say(store, "CopyValue", "dice:dice,last"),
        ["OnKeyNotFound dice:dice"]
    );
    // Dice whose totals follow from their numbers alone.
    let fell: Vec<i64> = ["1d2+10", "1d2+20", "1d2+5"]
        .map(|dice_text| {
            let _ = say(dice, "Roll", &format!("{dice_text} seed 3"));
            dice_text
                .parse::<fio_dice::Dice>()
                .unwrap()
                .roll(&mut Random::new(3), None)
                .total
        })
        .to_vec();
    let (first, high, last, sum) = (fell[0], fell[1], fell[2], fell.iter().sum::<i64>());
    let set = |key: &str, n: i64| {
        vec![
            format!("OnValueSet {key}={n}"),
            format!("OnValueChanged {key}={n}"),
        ]
    };
    assert_eq!(say(store, "CopyValue", "dice:dice,last"), set("last", last));
    assert_eq!(
        say(store, "CopyValue", "dice:dice:3,first"),
        set("first", first)
    );
    assert_eq!(
        say(store, "CopyValue", "dice:dice:sum,all"),
        set("all", sum)
    );
    assert_eq!(
        say(store, "GetValue", "dice:dice:highest"),
        [format!("OnValueRead {high}")]
    );
    assert_eq!(
        say(store, "Compare", &format!("dice:dice >= {last}"))[0],
        format!("OnTrue {last}")
    );
    assert_eq!(
        say(store, "Compare", "dice:dice:2 < 2")[0],
        format!("OnFalse {high}")
    );
    // It has kept them: the dice may forget.
    say(dice, "ClearResults", "");
    assert_eq!(
        say(store, "GetValue", "all"),
        [format!("OnValueRead {sum}")]
    );
    for none in ["dice:dice", "dice:nobody", "dice:store", "dice:dice:sheep"] {
        assert_eq!(
            say(store, "GetValue", none),
            [format!("OnKeyNotFound {none}")]
        );
    }
}

#[test]
fn no_roll_and_no_random_number_goes_unsaid() {
    let mut b = bench(&[("dice", s("1d9")), ("show", Value::Bool(false))]);
    let mut said = |input: &str, param: &str| {
        b.1.log.clear();
        ask(&mut b, input, param);
        let lines =
            b.1.log
                .iter()
                .filter(|(category, _)| category == "Diceroll:");
        lines.map(|(_, line)| line.clone()).collect::<Vec<_>>()
    };
    // The result may be kept quiet, the roll may not.
    assert_eq!(said("Roll", ""), ["Rolled a D9"]);
    assert_eq!(said("Roll", "2d6 silent for luck"), ["Rolled 2D6 for luck"]);
    assert_eq!(said("Check", "35%"), ["Rolled a D20"]);
    assert_eq!(said("RandomNumber", "1,100"), ["Random number, 1 to 100"]);
    assert_eq!(said("Roll", "times 3").len(), 3);
    for shown in ["text", "view", "window", "window Board"] {
        let lines = said("Roll", &format!("2d6+3 {shown}"));
        assert!(
            lines.len() == 2 && lines[0] == "Rolled 2D6+3" && lines[1].starts_with("Result "),
            "{lines:?}"
        );
    }
    // Nothing rolled, nothing said.
    assert!(said("Odds", "4").is_empty() && said("GetResult", "").is_empty());
}
