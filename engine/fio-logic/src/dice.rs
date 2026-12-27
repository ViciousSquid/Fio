//! LogicDice: what a map's connections ask chance through (Rust only). An
//! input asks for a roll, a random number, the odds or an earlier result;
//! an output answers with it. The numbers are `fio_dice`'s.

use crate::manager::{
    authored_flag, set_authored_flag, EntityRef, IoHost, IoManager, NativeHandler,
};
use crate::pystr::py_str;
use crate::values::StateValue;
use fio_dice::{
    check_target, seed_of, Best, Dice, Look, Order, Random, Rolled, Source, Where, CHECK_DIE, KEPT,
    SAYS,
};
use fio_json::{Map, Value};

type R = Result<(), String>;

/// The type its connections go by.
pub const DICE: &str = "logic_dice";
/// Dice that can come to no more totals than these have an output for each.
const MOST_OUTPUTS: i64 = 20;
/// The largest number that can be asked for: each below it is told from the
/// next.
const MOST: f64 = 1e15;
/// Its last results, the oldest first (a save has them, as it has the record).
const RESULTS: &str = "_results";
/// Where its own random numbers are, if it has a seed: as text, for an `Int`
/// ends at half of them.
const OWN: &str = "_random";

pub(crate) const INPUTS: [(&str, NativeHandler); 11] = [
    ("roll", roll),
    ("check", check),
    ("randomnumber", random_number),
    ("odds", odds),
    ("getresult", get_result),
    ("clearresults", clear_results),
    ("setdice", set_dice),
    ("settarget", set_target),
    ("setseed", set_seed),
    ("enable", enable),
    ("disable", disable),
];

fn text(props: Option<&Map>, key: &str) -> String {
    let value = props.and_then(|p| p.get(key));
    let value = value.map(py_str).unwrap_or_default();
    value.trim().to_string()
}

fn output_of(total: i64) -> String {
    format!("OnRoll_{total}")
}

/// The totals `dice` has an output of its own for: every one, or none if
/// they are many.
fn own_totals(dice: &Dice) -> Option<std::ops::RangeInclusive<i64>> {
    let (low, high) = dice.range();
    (high - low < MOST_OUTPUTS).then_some(low..=high)
}

/// The outputs of a LogicDice beyond its type's: one for each total its own
/// dice can come to, if they are few.
pub fn outputs_of(props: &Map) -> Vec<String> {
    let kind = props.get("type").and_then(Value::as_str);
    if !kind.is_some_and(|t| t.eq_ignore_ascii_case(DICE)) {
        return Vec::new();
    }
    let dice = text(Some(props), "dice").parse::<Dice>().ok();
    let own = dice.as_ref().and_then(own_totals);
    own.map_or(Vec::new(), |totals| totals.map(output_of).collect())
}

fn complain(host: &mut dyn IoHost, e: EntityRef, input: &str, why: &str) -> R {
    let name = text(host.props(e), "name");
    host.log("Error", &format!("LogicDice '{name}' {input}: {why}"));
    Ok(())
}

fn is_off(host: &dyn IoHost, e: EntityRef) -> bool {
    authored_flag(host.props(e), "disabled", false)
}

fn set(host: &mut dyn IoHost, e: EntityRef, key: &str, value: Value) -> R {
    let props = host.props_mut(e);
    let props = props.ok_or_else(|| "entity has no properties".to_string())?;
    props.insert(key, value);
    Ok(())
}

/// Draw from its own seed if it has one, else from the map's.
fn draw<T>(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    how: impl FnOnce(&mut Random) -> T,
) -> Result<T, String> {
    let props = host.props(e);
    let began = text(props, OWN).parse().ok().map(Random::new);
    let own = began.or_else(|| seed_of(&text(props, "seed")).map(Random::new));
    let Some(mut own) = own else {
        return Ok(how(&mut io.random));
    };
    let drawn = how(&mut own);
    set(host, e, OWN, Value::Str(own.state().to_string()))?;
    Ok(drawn)
}

fn results(host: &dyn IoHost, e: EntityRef) -> &[Value] {
    let kept = host.props(e).and_then(|p| p.get(RESULTS));
    kept.and_then(Value::as_array).map_or(&[], Vec::as_slice)
}

fn remember(host: &mut dyn IoHost, e: EntityRef, result: Value) -> R {
    let mut kept = results(host, e).to_vec();
    kept.push(result);
    kept.drain(..kept.len().saturating_sub(KEPT));
    set(host, e, RESULTS, Value::Array(kept))
}

/// Where its rolls are to be seen if they do not say.
fn shown(props: Option<&Map>) -> Where {
    match authored_flag(props, "show", true) {
        true => Where::View,
        false => Where::Silent,
    }
}

/// Roll what `order` says, from `from` or else its own numbers, and fire how
/// they fell.
fn throw(
    io: &mut IoManager,
    host: &mut dyn IoHost,
    e: EntityRef,
    order: &Order,
    from: Option<&mut Random>,
) -> R {
    let ask = &order.ask;
    let own = text(host.props(e), "label");
    let label = if order.label.is_empty() {
        own
    } else {
        order.label.clone()
    };
    host.log(SAYS, &ask.announced(&label));
    let roll = match from {
        Some(from) => ask.roll(from),
        None => draw(io, host, e, |from| ask.roll(from))?,
    };
    let dice = &ask.dice;
    remember(host, e, Value::Int(roll.total))?;
    let props = host.props(e);
    let row = |key: &str| text(props, key);
    let by = row("name");
    let look = Look {
        // (Its usual size is not said: the dice then fill a box of a size.)
        percent: order
            .look
            .percent
            .or_else(|| Look::percent_of(&row("box_scale")).filter(|p| *p != 100)),
        size: order.look.size.or_else(|| Look::size_of(&row("box_size"))),
        ..order.look
    };
    let to = order.to.clone().unwrap_or_else(|| shown(props));
    // (Among the console's lines the dice fall first.)
    if !matches!(to, Where::Silent | Where::Console) {
        host.log(SAYS, &roll.result());
    }
    io.rolls.keep(Rolled {
        by,
        label,
        to,
        look,
        ..roll.clone().into()
    });
    let total = roll.total.to_string();
    io.fire_output(host, e, "OnRoll", Some(&total), None);
    if own_totals(dice).is_some_and(|own| own.contains(&roll.total)) {
        io.fire_output(host, e, &output_of(roll.total), Some(&total), None);
    }
    match roll.success() {
        Some(true) => io.fire_output(host, e, "OnSuccess", Some(&total), None),
        Some(false) => io.fire_output(host, e, "OnFailure", Some(&total), None),
        None => {}
    }
    Ok(())
}

/// Its target: Err where that is no number.
fn target_of(host: &dyn IoHost, e: EntityRef) -> Result<Option<i64>, String> {
    let target = text(host.props(e), "target");
    if target.is_empty() {
        return Ok(None);
    }
    let whole = target.parse().map(Some);
    whole.map_err(|_| format!("its target '{target}' is no whole number"))
}

/// What `text` says, its own rows saying the rest.
fn asked(host: &dyn IoHost, e: EntityRef, order: &str) -> Result<Order, String> {
    let mut order = Order::read(order, &text(host.props(e), "dice"))?;
    let ask = &mut order.ask;
    if ask.twice.is_none() {
        ask.twice = match text(host.props(e), "twice").to_lowercase().as_str() {
            "advantage" => Some(Best::Advantage),
            "disadvantage" => Some(Best::Disadvantage),
            _ => None,
        };
    }
    Ok(order)
}

/// `Roll`: its own dice against its target, or as the parameter says: other
/// dice, another target (`1d20 14`), `advantage`, `times 3` and all else that
/// an [`Order`] has.
fn roll(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if is_off(host, e) {
        return Ok(());
    }
    let order = asked(host, e, p).and_then(|mut order| {
        if order.ask.target.is_none() {
            order.ask.target = target_of(host, e)?;
        }
        Ok(order)
    });
    let order = match order {
        Ok(order) => order,
        Err(why) => return complain(host, e, "Roll", &why),
    };
    let mut seeded = order.seed.map(Random::new);
    (0..order.times).try_for_each(|_| throw(io, host, e, &order, seeded.as_mut()))
}

/// `Check`: a d20 that a chance, 0 to 1 or as `35%`, decides the target of.
fn check(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if is_off(host, e) {
        return Ok(());
    }
    let chance = match p.trim().strip_suffix('%') {
        Some(percent) => percent.trim().parse::<f64>().map(|n| n / 100.0),
        None => p.trim().parse(),
    };
    match chance {
        Ok(chance) if chance.is_finite() => {
            let mut ask = asked(host, e, &format!("1d{CHECK_DIE}"))?;
            ask.ask.target = Some(check_target(chance, CHECK_DIE));
            throw(io, host, e, &ask, None)
        }
        _ => complain(host, e, "Check", &format!("'{p}' is no chance")),
    }
}

fn answer(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, value: &Value) -> R {
    let said = py_str(value);
    io.fire_output(host, e, "OnResult", Some(&said), None);
    Ok(())
}

/// `RandomNumber low,high`: a whole one if both are whole, else any.
fn random_number(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    if is_off(host, e) {
        return Ok(());
    }
    let number = |text: &str| {
        let n = text.trim().parse::<f64>().ok();
        n.filter(|n| n.abs() <= MOST)
    };
    let ends = p.split_once(',');
    let Some((Some(low), Some(high))) = ends.map(|(a, b)| (number(a), number(b))) else {
        return complain(host, e, "RandomNumber", &format!("'{p}' is not low,high"));
    };
    let whole = !p.contains(['.', 'e', 'E']);
    host.log(
        SAYS,
        &fio_dice::drawing(&low.to_string(), &high.to_string()),
    );
    let drawn = draw(io, host, e, |from| match whole {
        true => Value::Int(from.whole(low as i64, high as i64)),
        false => Value::Float(from.between(low, high)),
    })?;
    if shown(host.props(e)) != Where::Silent {
        host.log(SAYS, &format!("Result {}", py_str(&drawn)));
    }
    remember(host, e, drawn.clone())?;
    answer(io, host, e, &drawn)
}

/// `Odds [dice,]target`: how likely its dice, or others, reach its target, or
/// another. Nothing is rolled.
fn odds(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let own = text(host.props(e), "dice");
    let (dice, target) = match p.rsplit_once(',') {
        Some((dice, target)) => (dice.trim(), target.trim()),
        None => (own.as_str(), p.trim()),
    };
    let target = match target {
        "" => match target_of(host, e) {
            Ok(Some(target)) => target,
            Ok(None) => return complain(host, e, "Odds", "there is no target"),
            Err(why) => return complain(host, e, "Odds", &why),
        },
        text => match text.parse() {
            Ok(target) => target,
            Err(_) => return complain(host, e, "Odds", &format!("'{text}' is no target")),
        },
    };
    let dice: Dice = match dice.parse() {
        Ok(dice) => dice,
        Err(why) => return complain(host, e, "Odds", &why.to_string()),
    };
    match dice.odds_of(target) {
        Some(chance) => answer(io, host, e, &Value::Float(chance)),
        None => complain(host, e, "Odds", "too many dice to work out"),
    }
}

/// Of the results `kept`: the last, one further back (`2`: the one before
/// it), or their `highest`, `lowest`, `sum`, `average` or `count`.
fn result_of(kept: &[Value], what: &str) -> Result<Option<Value>, String> {
    let number = |v: &Value| v.as_f64().unwrap_or(0.0);
    let by_size = |a: &&Value, b: &&Value| number(a).total_cmp(&number(b));
    let sum = || {
        let whole = kept.iter().map(|v| v.as_i64()).sum::<Option<i64>>();
        whole.map_or_else(|| Value::Float(kept.iter().map(number).sum()), Value::Int)
    };
    Ok(match what.trim().to_lowercase().as_str() {
        "count" => Some(Value::Int(kept.len() as i64)),
        "highest" => kept.iter().max_by(by_size).cloned(),
        "lowest" => kept.iter().min_by(by_size).cloned(),
        "sum" => (!kept.is_empty()).then(sum),
        "average" if kept.is_empty() => None,
        "average" => Some(Value::Float(number(&sum()) / kept.len() as f64)),
        "" | "last" => kept.last().cloned(),
        back => match back.parse::<usize>() {
            Ok(back @ 1..=KEPT) => kept.len().checked_sub(back).map(|i| kept[i].clone()),
            _ => {
                return Err(format!(
                    "'{what}' is not 1 to {KEPT}, highest, lowest, sum, average or count"
                ))
            }
        },
    })
}

/// A LogicState's `dice:NAME` or `dice:NAME:WHAT`: that LogicDice's answer
/// to `GetResult`. `None`: `key` is no such question, or there is no answer.
pub fn asked_by_name(host: &dyn IoHost, key: &str) -> Option<StateValue> {
    let rest = key.trim().strip_prefix(ASKS)?;
    let named = |name: &str| {
        host.find_by_name(name.trim())
            .filter(|e| IoManager::entity_type(host, *e) == DICE)
    };
    // (A name may have a colon of its own.)
    let (e, what) = match named(rest) {
        Some(e) => (e, ""),
        None => rest
            .rsplit_once(':')
            .and_then(|(name, what)| Some((named(name)?, what)))?,
    };
    let answer = result_of(results(host, e), what).ok()??;
    Some(crate::values::load_json_value(&answer))
}

/// What a question of [`asked_by_name`] begins with.
pub const ASKS: &str = "dice:";

fn get_result(io: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    match result_of(results(host, e), p) {
        Ok(Some(value)) => answer(io, host, e, &value),
        Ok(None) => {
            io.fire_output(host, e, "OnNoResult", None, None);
            Ok(())
        }
        Err(why) => complain(host, e, "GetResult", &why),
    }
}

fn clear_results(_: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _: &str) -> R {
    set(host, e, RESULTS, Value::Array(Vec::new()))
}

fn set_dice(_: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    match p.parse::<Dice>() {
        Ok(dice) => set(host, e, "dice", Value::Str(dice.to_string())),
        Err(why) => complain(host, e, "SetDice", &why.to_string()),
    }
}

/// None given: nothing to reach.
fn set_target(_: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    let p = p.trim();
    if !p.is_empty() && p.parse::<i64>().is_err() {
        return complain(host, e, "SetTarget", &format!("'{p}' is no target"));
    }
    set(host, e, "target", Value::Str(p.into()))
}

/// Its numbers begin again, at this seed; none: they are the map's again.
fn set_seed(_: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, p: &str) -> R {
    set(host, e, OWN, Value::Str(String::new()))?;
    set(host, e, "seed", Value::Str(p.trim().into()))
}

fn enable(_: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _: &str) -> R {
    set_authored_flag(host, e, "disabled", false);
    Ok(())
}

fn disable(_: &mut IoManager, host: &mut dyn IoHost, e: EntityRef, _: &str) -> R {
    set_authored_flag(host, e, "disabled", true);
    Ok(())
}
