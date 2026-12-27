//! Ports of the logic parts of tests/logic/test_trigger_filters.py,
//! test_once_triggers_and_dolly_zoom.py, test_logic_triggers.py,
//! test_trigger_poll_load.py (scheduler), test_logic_subsystems.py (timing,
//! hurt cadence) and test_light_fade_reentry.py.

mod common;

use std::f64::consts::PI;

use common::*;
use fio_json::{Map, Value};
use fio_logic::timing::FadeDuration;
use fio_logic::triggers::*;
use fio_logic::{register_all_input_handlers, EntityKind, EntityRef, IoManager, OutputConnection};

const TICK: f64 = 1.0 / 60.0;

fn t() -> Value {
    Value::Bool(true)
}
fn vec3(v: [f64; 3]) -> Value {
    Value::Array(v.iter().map(|x| Value::Float(*x)).collect())
}

fn another(id: u32, pos: [f64; 3]) -> PlayerView {
    PlayerView { id, ..player_at(pos, 0.0) }
}
fn player_at(pos: [f64; 3], angle: f64) -> PlayerView {
    PlayerView { id: 1, used: false, entity: None, pos, angle, flat_forward: None }
}

fn rebuild(io: &mut IoManager, host: &MockHost) {
    let brushes: Vec<(EntityRef, &Map)> = host
        .ents
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == EntityKind::Brush)
        .map(|(i, e)| (EntityRef(i as u32), &e.props))
        .collect();
    io.triggers.rebuild_trigger_index(brushes);
}

/// test_trigger_filters._logic: one 20-unit Multiple touch trigger (id 1)
/// at the origin, the player at `player_pos` facing +z.
fn filters_logic(player_pos: [f64; 3], props: &[[f64; 3]], monsters: &[[f64; 3]], extra: &[(&str, Value)]) -> (IoManager, MockHost, EntityRef) {
    let mut io = IoManager::new();
    let mut host = MockHost::new();
    for (i, p) in props.iter().enumerate() {
        let e = host.thing("prop_physics", &format!("prop{i}"), &[("disabled", Value::Bool(false))]);
        host.ents[e.0 as usize].pos = *p;
    }
    for (i, p) in monsters.iter().enumerate() {
        let e = host.thing("monster", &format!("monster{i}"), &[("disabled", Value::Bool(false))]);
        host.ents[e.0 as usize].pos = *p;
    }
    let mut fields = vec![
        ("pos", vec3([0.0; 3])),
        ("size", vec3([20.0; 3])),
        ("is_trigger", t()),
        ("trigger_type", s("Multiple")),
        ("trigger_activation", s("touch")),
        ("trigger_action", s("target")),
    ];
    fields.extend(extra.iter().cloned());
    let trig = host.brush("trig", &fields);
    host.set_prop(trig, "id", Value::Int(1));
    host.player = Some(player_at(player_pos, 0.0));
    rebuild(&mut io, &host);
    io.reset_trigger_state(&mut host);
    (io, host, trig)
}

fn key1() -> TriggerKey {
    TriggerKey::Int(1)
}

fn events(host: &MockHost) -> Vec<(String, &'static str)> {
    host.trigger_events.clone()
}

#[test]
fn default_filter_is_player_only_and_unchanged_contacts_are_silent() {
    let (mut io, mut host, _) = filters_logic([5.0; 3], &[[5.0; 3]], &[[5.0; 3]], &[]);
    io.poll_triggers(&mut host, false, None);
    io.poll_triggers(&mut host, false, None);
    assert_eq!(events(&host), [("enter".to_string(), "player")]);
    assert_eq!(io.triggers.player_in_triggers.iter().cloned().collect::<Vec<_>>(), [key1()]);
    // the target action fired its outputs, with the trigger as source
    assert_eq!(host.outputs_of("trig"), ["OnStartTouch", "OnTrigger"]);
}

#[test]
fn filters_select_props_and_monsters_without_player() {
    let filters = Value::Array(vec![s("props"), s("monsters")]);
    let (mut io, mut host, _) = filters_logic([5.0; 3], &[[5.0; 3]], &[[5.0; 3]], &[("trigger_filters", filters)]);
    io.poll_triggers(&mut host, false, None);
    let mut ev = events(&host);
    ev.sort();
    assert_eq!(ev, [("enter".to_string(), "monsters"), ("enter".to_string(), "props")]);
    assert!(io.triggers.player_in_triggers.is_empty());
    assert_eq!(io.triggers.nonplayer_contacts().len(), 1);
}

#[test]
fn a_plain_prop_is_scenery() {
    let (mut io, mut host, _) = filters_logic([5.0; 3], &[[6.0, 5.0, 5.0]], &[], &[("trigger_filters", Value::Array(vec![s("props")]))]);
    let plain = host.thing("prop", "plain", &[]);
    host.ents[plain.0 as usize].pos = [5.0; 3];
    io.poll_triggers(&mut host, false, None);
    assert_eq!(events(&host), [("enter".to_string(), "props")]);
}

#[test]
fn older_spellings_of_the_physics_filter_are_read() {
    for v in [Value::Array(vec![s("prop_physics")]), Value::Array(vec![s("physics")]), s("Prop, monsters")] {
        assert_ne!(parse_actor_filters(Some(&v)) & 2, 0);
    }
    // test_logic_triggers: defaults and spellings
    assert_eq!(parse_actor_filters(None), 1);
    assert_eq!(parse_actor_filters(Some(&s("Player"))), 1);
    assert_eq!(parse_actor_filters(Some(&Value::Int(3))), 1);
    assert_eq!(parse_actor_filters(Some(&s("nobody"))), 0);
}

#[test]
fn enter_exit_reentry_is_tracked_per_entity() {
    let (mut io, mut host, _) = filters_logic([5.0; 3], &[[5.0; 3]], &[], &[("trigger_filters", Value::Array(vec![s("props")]))]);
    let prop = EntityRef(0);
    for p in [[5.0; 3], [50.0; 3], [5.0; 3]] {
        host.ents[prop.0 as usize].pos = p;
        io.poll_triggers(&mut host, false, None);
    }
    assert_eq!(
        events(&host),
        [("enter".to_string(), "props"), ("exit".to_string(), "props"), ("enter".to_string(), "props")]
    );
}

#[test]
fn scheduler_polls_each_trigger_at_its_own_rate() {
    for (interval, per_second) in [(Some(Value::Float(1.0)), 1), (Some(Value::Float(0.5)), 2), (Some(Value::Float(0.25)), 4), (None, 1), (Some(s("bogus")), 1), (Some(Value::Null), 1)] {
        let extra: Vec<(&str, Value)> = interval.clone().map(|v| vec![("trigger_poll_interval", v)]).unwrap_or_default();
        let (mut io, mut host, _) = filters_logic([5.0; 3], &[], &[], &extra);
        io.triggers.poll_history = Some(Vec::new());
        for _ in 0..60 {
            io.handle_triggers(&mut host, false, TICK);
        }
        assert_eq!(io.triggers.poll_history.as_ref().unwrap().len(), per_second, "{interval:?}");
        assert_eq!(io.triggers.player_in_triggers.len(), 1);
        assert_eq!(events(&host), [("enter".to_string(), "player")]);
    }
}

/// Each player enters, leaves and is hurt in their own right.
#[test]
fn either_player_sets_a_trigger_off() {
    let (mut io, mut host, _) = filters_logic([500.0; 3], &[], &[], &[("trigger_action", s("hurt")), ("hurt_amount", Value::Int(7))]);
    host.others = vec![another(2, [5.0; 3])];
    let run = |io: &mut IoManager, host: &mut MockHost, ticks: usize| (0..ticks).for_each(|_| io.handle_triggers(host, false, TICK));
    run(&mut io, &mut host, 60);
    assert_eq!(events(&host), [("enter".to_string(), "player")]);
    assert_eq!(io.triggers.contacts(&key1()), [Contact::player(2)], "the first is not in it");
    assert_eq!(host.acting, 0, "the first acts again");
    // Player 1 joins, Player 2 leaves, Player 1 stays in.
    host.player = Some(player_at([5.0; 3], 0.0));
    host.others = vec![another(2, [500.0; 3])];
    run(&mut io, &mut host, 60);
    assert_eq!(events(&host).len(), 3);
    assert_eq!(io.triggers.player_in_triggers.len(), 1);
}

/// Spikes hurt who is ticked in Detection Filters, Monsters as Players: at
/// once, then as long as they stay.
#[test]
fn a_hurt_trigger_hurts_the_monsters_it_is_told_to() {
    let hurt = |filters: &[&str]| {
        let filters = Value::Array(filters.iter().map(|f| s(f)).collect());
        let extra = [("trigger_action", s("hurt")), ("hurt_amount", Value::Int(7)), ("trigger_poll_interval", Value::Float(0.25)), ("trigger_filters", filters)];
        filters_logic([5.0; 3], &[], &[[5.0; 3], [500.0; 3]], &extra)
    };
    let (mut io, mut host, _) = hurt(&["player"]);
    (0..8).for_each(|_| io.poll_triggers(&mut host, false, None));
    assert_eq!((host.hurt.len(), host.struck.len()), (5, 0), "players alone, as ever");

    let (mut io, mut host, _) = hurt(&["player", "monsters"]);
    (0..4).for_each(|_| io.poll_triggers(&mut host, false, None));
    let who = *io.triggers.contacts(&key1()).iter().find(|c| c.entity.is_some()).unwrap();
    let in_it = who.entity.unwrap();
    assert_eq!(host.name(in_it), "monster0");
    assert_eq!(host.struck, [(in_it, 7); 3], "on entry, then twice a second");
    // A save keeps its time.
    let name = |e: EntityRef| format!("{}", e.0);
    let saved = io.triggers.to_saved(name);
    let mut again = IoManager::new();
    again.triggers.restore_saved(&saved, |_| Some(who));
    assert_eq!(again.triggers.to_saved(name), saved);
    // Out of it: no more.
    host.ents[in_it.0 as usize].pos = [500.0; 3];
    (0..8).for_each(|_| io.poll_triggers(&mut host, false, None));
    assert_eq!(host.struck.len(), 3);
}

#[test]
fn a_hurt_trigger_hurts_each_player_in_it_on_their_own_time() {
    let (mut io, mut host, _) = once_logic(Some("Multiple"), &[("trigger_action", s("hurt")), ("hurt_amount", Value::Int(10))]);
    let at = |x: f64| [x, 0.0, 0.0];
    host.player = Some(player_at(at(OUT), 0.0));
    host.others = vec![another(2, at(IN)), another(3, at(OUT))];
    io.poll_triggers(&mut host, false, None);
    assert_eq!(host.hurt, [2, 2]);
    // The third comes in as the second stays: both are hurt; the first never.
    host.others[1].pos = at(IN);
    io.poll_triggers(&mut host, false, None);
    assert_eq!(host.hurt, [2, 2, 3, 2, 3]);
    // The second goes out of the session: the third's time goes on.
    host.others.remove(0);
    io.poll_triggers(&mut host, false, None);
    assert_eq!(host.hurt[5..], [3]);
    assert_eq!(io.triggers.hurt_timers.len(), 1);
    // It is all in a save, each with who it is of.
    let saved = io.triggers.to_saved(|_| String::new());
    let mut again = IoManager::new();
    again.triggers.restore_saved(&saved, |_| None);
    assert_eq!(again.triggers.hurt_timers, io.triggers.hurt_timers);
    assert_eq!(again.triggers.contacts(&TriggerKey::Str("trig".into())), io.triggers.contacts(&TriggerKey::Str("trig".into())));
}

#[test]
fn reset_clears_occupancy() {
    let (mut io, mut host, _) = filters_logic([5.0; 3], &[], &[], &[]);
    io.poll_triggers(&mut host, false, None);
    io.reset_trigger_state(&mut host);
    assert!(io.triggers.player_in_triggers.is_empty());
    assert!(io.triggers.contacts(&key1()).is_empty());
    io.poll_triggers(&mut host, false, None);
    assert_eq!(events(&host), [("enter".to_string(), "player"), ("enter".to_string(), "player")]);
}

#[test]
fn poll_intervals() {
    // test_logic_triggers_poll_interval_uses_authored_positive_value / _rejects_invalid_values
    let p = |v: Value| trigger_poll_interval(&obj(&[("trigger_poll_interval", v)]));
    assert_eq!(p(Value::Float(0.5)), 0.5);
    assert_eq!(p(Value::Float(0.3)), 0.25);
    assert_eq!(p(Value::Float(0.75)), 1.0); // a tie keeps the earlier candidate
    assert_eq!(p(Value::Float(7.0)), 1.0);
    assert_eq!(p(s("0.5")), 0.5);
    for bad in [Value::Float(0.0), Value::Float(-1.0), Value::Float(f64::NAN), Value::Float(f64::INFINITY), s("x"), Value::Null] {
        assert_eq!(p(bad), 1.0);
    }
    // use_trigger_contains: a strict sphere
    assert!(use_trigger_contains(99.0 * 99.0, 100.0));
    assert!(!use_trigger_contains(100.0 * 100.0, 100.0));
    assert!(!use_trigger_contains(3.0 * 100.0 * 100.0, 100.0));
    assert!(use_trigger_contains(3.0, 4.0) && !use_trigger_contains(9.0, 2.0));
    assert_eq!(HURT_INTERVAL, 0.5);
}

#[test]
fn triggers_with_one_interval_share_the_scheduler_ticks() {
    // test_trigger_poll_load.test_triggers_with_one_interval_share_the_scheduler_ticks
    for (interval, per_tick) in [(1.0, 2usize), (0.5, 4), (0.25, 8)] {
        let mut io = IoManager::new();
        let mut host = MockHost::new();
        host.player = Some(player_at([-1000.0, 0.0, 0.0], 0.0));
        for i in 0..8 {
            let b = host.brush(
                &format!("t{i}"),
                &[
                    ("pos", vec3([i as f64 * 100.0, 0.0, 0.0])),
                    ("size", vec3([20.0; 3])),
                    ("is_trigger", t()),
                    ("trigger_type", s("Multiple")),
                    ("trigger_poll_interval", Value::Float(interval)),
                ],
            );
            host.set_prop(b, "id", Value::Int(i + 1));
        }
        rebuild(&mut io, &host);
        io.reset_trigger_state(&mut host);
        io.triggers.poll_history = Some(Vec::new());
        for _ in 0..120 {
            io.handle_triggers(&mut host, false, TICK);
        }
        let log = io.triggers.poll_history.clone().unwrap();
        assert_eq!(log.iter().map(Vec::len).max(), Some(per_tick), "interval {interval}");
        for bid in 1..=8 {
            let n = log.iter().filter(|due| due.contains(&TriggerKey::Int(bid))).count();
            assert_eq!(n as f64, (2.0f64 / interval).round(), "bid {bid} interval {interval}");
        }
    }
}

// --- use triggers ---------------------------------------------------------------------------

fn use_logic(player_pos: [f64; 3], angle: f64, radius: f64, label: &str, extra: &[(&str, Value)]) -> (IoManager, MockHost, EntityRef) {
    let mut fields = vec![
        ("trigger_activation", s("use")),
        ("use_radius", Value::Float(radius)),
        ("use_label", s(label)),
    ];
    fields.extend(extra.iter().cloned());
    let (io, mut host, trig) = filters_logic(player_pos, &[], &[], &fields);
    host.player = Some(player_at(player_pos, angle));
    (io, host, trig)
}

fn prompt(io: &mut IoManager, host: &mut MockHost) -> String {
    host.prompts.clear();
    io.handle_triggers(host, false, TICK);
    host.prompts.last().map(|p| p.0.clone()).unwrap_or_default()
}

#[test]
fn use_prompts() {
    // test_use_trigger_prompt_still_wins_the_hud_line
    let (mut io, mut host, _) = use_logic([0.0, 0.0, 60.0], PI, 96.0, "Activate", &[]);
    assert_eq!(prompt(&mut io, &mut host), "[RMB] Activate");
    assert!(host.prompts.last().unwrap().1, "the default label is the how-to hint");
    // test_use_prompt_appears_and_clears_within_one_tick
    host.player.as_mut().unwrap().pos = [0.0, 0.0, 5000.0];
    assert_eq!(prompt(&mut io, &mut host), "");
    host.player.as_mut().unwrap().pos = [0.0, 0.0, 60.0];
    assert_eq!(prompt(&mut io, &mut host), "[RMB] Activate");
    // test_use_prompt_clears_when_the_player_turns_away
    host.player.as_mut().unwrap().angle = 0.0;
    assert_eq!(prompt(&mut io, &mut host), "");
    // a Use Label is the author's words
    let (mut io, mut host, trig) = use_logic([0.0, 0.0, 60.0], PI, 96.0, "", &[]);
    assert_eq!(prompt(&mut io, &mut host), "[RMB] Activate");
    host.set_prop(trig, "use_label", s("Call lift"));
    assert_eq!(prompt(&mut io, &mut host), "[RMB] Call lift");
    assert!(!host.prompts.last().unwrap().1);
}

#[test]
fn use_radius_is_a_sphere_not_a_box() {
    let (mut io, mut host, _) = use_logic([80.0, 0.0, 80.0], PI + PI / 4.0, 100.0, "Activate", &[]);
    assert_eq!(prompt(&mut io, &mut host), "");
    host.player.as_mut().unwrap().pos = [60.0, 0.0, 60.0];
    assert_eq!(prompt(&mut io, &mut host), "[RMB] Activate");
}

#[test]
fn spent_and_disabled_use_triggers_show_no_prompt() {
    let (mut io, mut host, _) = use_logic([0.0, 0.0, 60.0], PI, 96.0, "Activate", &[("trigger_type", s("once"))]);
    assert_eq!(prompt(&mut io, &mut host), "[RMB] Activate");
    io.triggers.fired_once.insert(key1());
    assert_eq!(prompt(&mut io, &mut host), "");
    let (mut io, mut host, trig) = use_logic([0.0, 0.0, 60.0], PI, 96.0, "Activate", &[]);
    host.set_prop(trig, "disabled", t());
    assert_eq!(prompt(&mut io, &mut host), "");
}

fn press_use(io: &mut IoManager, host: &mut MockHost) {
    for _ in 0..90 {
        io.handle_triggers(host, false, TICK);
    }
    io.handle_triggers(host, true, TICK);
    for _ in 0..90 {
        io.handle_triggers(host, false, TICK);
    }
}

#[test]
fn a_use_trigger_does_not_fire_from_a_box_corner() {
    let (mut io, mut host, _) = use_logic([80.0, 0.0, 80.0], PI + PI / 4.0, 100.0, "Activate", &[]);
    press_use(&mut io, &mut host);
    assert!(events(&host).is_empty(), "fired from outside the authored radius");
    host.player.as_mut().unwrap().pos = [60.0, 0.0, 60.0];
    press_use(&mut io, &mut host);
    assert!(events(&host).contains(&("enter".to_string(), "player")));
}

#[test]
fn the_prompt_and_the_firing_test_agree_at_the_boundary() {
    for (distance, expected) in [(85.0f64, true), (113.0, false)] {
        let off = distance / 2f64.sqrt();
        let (mut io, mut host, _) = use_logic([off, 0.0, off], PI + PI / 4.0, 100.0, "Activate", &[]);
        let prompted = prompt(&mut io, &mut host) == "[RMB] Activate";
        press_use(&mut io, &mut host);
        let fired = events(&host).contains(&("enter".to_string(), "player"));
        assert_eq!(prompted, expected);
        assert_eq!(fired, expected);
    }
}

// --- Once triggers (test_once_triggers_and_dolly_zoom.py) ------------------------------------

const IN: f64 = -700.0;
const OUT: f64 = -900.0;

fn once_logic(trigger_type: Option<&str>, extra: &[(&str, Value)]) -> (IoManager, MockHost, EntityRef) {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let mut host = MockHost::new();
    host.player = Some(player_at([-900.0, 0.0, 0.0], PI / 2.0));
    let mut fields = vec![
        ("pos", vec3([0.0, 50.0, 0.0])),
        ("size", vec3([1600.0, 100.0, 200.0])),
        ("is_trigger", t()),
        ("trigger_activation", s("touch")),
        ("trigger_action", s("target")),
    ];
    if let Some(tt) = trigger_type {
        fields.push(("trigger_type", s(tt)));
    }
    fields.extend(extra.iter().cloned());
    let trig = host.brush("trig", &fields);
    host.set_prop(trig, "id", s("trig"));
    let wall = host.brush("wall", &[("pos", vec3([1016.0, 50.0, 0.0])), ("size", vec3([32.0, 200.0, 400.0]))]);
    let _ = wall;
    rebuild(&mut io, &host);
    io.reset_trigger_state(&mut host);
    (io, host, trig)
}

fn walk(io: &mut IoManager, host: &mut MockHost, xs: &[f64]) {
    for &x in xs {
        host.player.as_mut().unwrap().pos = [x, 0.0, 0.0];
        io.poll_triggers(host, false, None);
    }
}

fn fired(host: &MockHost) -> Vec<String> {
    host.outputs_of("trig")
}

const PASS: [&str; 3] = ["OnStartTouch", "OnTrigger", "OnEndTouch"];

#[test]
fn once_and_multiple_triggers() {
    // test_a_once_trigger_fires_on_its_first_entry_and_never_again
    let (mut io, mut host, _) = once_logic(Some("Once"), &[]);
    walk(&mut io, &mut host, &[IN, OUT, IN, OUT, IN, OUT]);
    assert_eq!(fired(&host), PASS);
    // test_a_trigger_with_no_type_is_once_as_the_editor_shows_it
    let (mut io, mut host, _) = once_logic(None, &[]);
    walk(&mut io, &mut host, &[IN, OUT, IN, OUT]);
    assert_eq!(fired(&host), PASS);
    // test_a_multiple_trigger_fires_on_every_entry
    let (mut io, mut host, _) = once_logic(Some("Multiple"), &[]);
    walk(&mut io, &mut host, &[IN, OUT, IN, OUT]);
    assert_eq!(fired(&host), [PASS, PASS].concat());
}

#[test]
fn reset_rearms_once_triggers() {
    // test_reset_rearms_a_once_trigger_for_one_more_firing
    let (mut io, mut host, trig) = once_logic(Some("Once"), &[]);
    walk(&mut io, &mut host, &[IN, OUT, IN, OUT]);
    let props = host.props_of(trig).clone();
    io.triggers.rearm(trig, &props);
    walk(&mut io, &mut host, &[IN, OUT, IN, OUT]);
    assert_eq!(fired(&host), [PASS, PASS].concat());
    // test_reset_while_inside_waits_for_the_next_entry (through the Reset input)
    let (mut io, mut host, trig) = once_logic(Some("Once"), &[]);
    walk(&mut io, &mut host, &[IN]);
    send(&mut io, &mut host, trig, "Reset", "");
    walk(&mut io, &mut host, &[IN + 10.0]);
    assert_eq!(fired(&host), ["OnStartTouch", "OnTrigger"]);
    walk(&mut io, &mut host, &[OUT, IN]);
    assert_eq!(fired(&host).iter().filter(|o| *o == "OnTrigger").count(), 2);
    // test_a_multiple_trigger_ignores_reset
    let (mut io, mut host, trig) = once_logic(Some("Multiple"), &[]);
    walk(&mut io, &mut host, &[IN]);
    let props = host.props_of(trig).clone();
    io.triggers.rearm(trig, &props);
    walk(&mut io, &mut host, &[IN + 10.0, OUT]);
    assert_eq!(fired(&host), PASS);
}

#[test]
fn touch_test_is_a_once_triggers_one_firing() {
    let (mut io, mut host, trig) = once_logic(Some("Once"), &[]);
    let props = host.props_of(trig).clone();
    assert!(io.triggers.claim_once(trig, &props));
    assert!(!io.triggers.claim_once(trig, &props));
    walk(&mut io, &mut host, &[IN, OUT]);
    assert!(fired(&host).is_empty());
    let (mut io2, host2, multiple) = once_logic(Some("Multiple"), &[]);
    let props = host2.props_of(multiple).clone();
    assert!(io2.triggers.claim_once(multiple, &props));
    assert!(io2.triggers.claim_once(multiple, &props));
    // The TouchTest input itself, with the host saying the player is inside.
    let (mut io, mut host, trig) = once_logic(Some("Once"), &[]);
    host.player_inside = Some(true);
    send(&mut io, &mut host, trig, "TouchTest", "");
    send(&mut io, &mut host, trig, "TouchTest", "");
    assert_eq!(fired(&host), ["OnTrigger"]);
}

/// A monster in it counts as the player does (Rust only), where the trigger
/// is for monsters: a lift goes with whoever stands in it.
#[test]
fn a_touch_test_feels_a_monster() {
    for (filters, fires) in [(["player", "monsters"], 1), (["player", "props"], 0)] {
        let filters = Value::Array(filters.map(s).to_vec());
        let more = [("trigger_filters", filters), ("trigger_type", s("Multiple"))];
        let (mut io, mut host, trig) = filters_logic([900.0, 0.0, 0.0], &[], &[[0.0, 0.0, 0.0]], &more);
        register_all_input_handlers(&mut io);
        io.poll_triggers(&mut host, false, None);
        let name = host.name(trig);
        let count = |host: &MockHost| host.outputs_of(&name).iter().filter(|o| *o == "OnTrigger").count();
        let before = count(&host);
        send(&mut io, &mut host, trig, "TouchTest", "");
        assert_eq!(count(&host) - before, fires);
    }
}

#[test]
fn hurt_triggers() {
    // test_a_once_hurt_trigger_hurts_once
    let (mut io, mut host, _) = once_logic(Some("Once"), &[("trigger_action", s("hurt")), ("hurt_amount", Value::Int(10))]);
    walk(&mut io, &mut host, &[IN]);
    assert!(io.triggers.hurt_timers.is_empty());
    assert_eq!(host.damage, [10]);
    let (mut io, mut host, _) = once_logic(Some("Multiple"), &[("trigger_action", s("hurt")), ("hurt_amount", Value::Int(10))]);
    walk(&mut io, &mut host, &[IN]);
    assert_eq!(io.triggers.hurt_timers, vec![((TriggerKey::Str("trig".into()), 1), 0.5)]);
    // Faithful to the Python: the poll that records the entry also runs the
    // cadence for the triggers it sampled, and a 1 s poll interval is more
    // than HURT_INTERVAL, so the entry poll hurts twice.
    assert_eq!(host.damage, [10, 10]);
    // Each poll the player is still inside takes its interval off the timer;
    // at zero it hurts again and re-arms.
    walk(&mut io, &mut host, &[IN]);
    assert_eq!(host.damage, [10, 10, 10]);
    // leaving clears it
    walk(&mut io, &mut host, &[OUT]);
    assert!(io.triggers.hurt_timers.is_empty());
    // damage reading
    assert_eq!(trigger_damage(&obj(&[("damage", s("7"))])), 7);
    assert_eq!(trigger_damage(&obj(&[("hurt_amount", Value::Int(-3))])), 0);
    assert_eq!(trigger_damage(&obj(&[("hurt_amount", s("lots"))])), 10);
    assert_eq!(trigger_damage(&obj(&[])), 10);
}

#[test]
fn fired_once_survives_a_save_by_key() {
    let (mut io, mut host, _) = once_logic(Some("Once"), &[]);
    walk(&mut io, &mut host, &[IN, OUT]);
    let saved: Vec<Value> = io.triggers.fired_once.iter().map(TriggerKey::to_json).collect();
    assert_eq!(saved, [s("trig")]);
    io.triggers.fired_once.clear();
    io.triggers.fired_once.insert(TriggerKey::Str("trig".into()));
    walk(&mut io, &mut host, &[IN, OUT]);
    assert_eq!(fired(&host).iter().filter(|o| *o == "OnTrigger").count(), 1);
}

#[test]
fn checkpoint_triggers_queue_their_command() {
    let (mut io, mut host, _) = once_logic(Some("Once"), &[("trigger_save", s(" QuickSave "))]);
    walk(&mut io, &mut host, &[IN]);
    assert_eq!(host.console, ["quicksave"]);
    assert_eq!(trigger_save(&obj(&[("trigger_save", s("none"))])), None);
}

// --- Light fades (test_light_fade_reentry.py, test_logic_subsystems.py) ---------------------------

fn light(host: &mut MockHost, name: &str, intensity: f64) -> EntityRef {
    host.thing("light", name, &[("intensity", Value::Float(intensity))])
}

fn intensity(host: &MockHost, e: EntityRef) -> f64 {
    host.get(e, "intensity").and_then(Value::as_f64).unwrap()
}

#[test]
fn a_finished_fade_can_start_another_lights_fade() {
    let mut io = IoManager::new();
    let mut host = MockHost::new();
    let a = light(&mut host, "a", 1.0);
    let b = light(&mut host, "b", 0.0);
    io.register_custom("light", "startfade", move |io, host, e, _p| io.start_light_fade(host, e, 1.0, FadeDuration::Seconds(0.5), false));
    host.add_conn(a, OutputConnection::new("OnTurnedOff", "b", "StartFade"));
    io.start_light_fade(&mut host, a, 0.0, FadeDuration::Seconds(0.1), true).unwrap();
    for _ in 0..12 {
        io.update_light_fades(&mut host, TICK);
    }
    assert_eq!(host.fired, vec![("a".to_string(), "OnTurnedOff".to_string(), None)]);
    assert_eq!(host.get(a, "state"), Some(&s("off")));
    assert_eq!(intensity(&host, a), 0.0);
    assert!(io.timing.light_fade(b).is_some(), "the fade a's output started was lost");
    for _ in 0..40 {
        io.update_light_fades(&mut host, TICK);
    }
    assert_eq!(intensity(&host, b), 1.0);
    assert_eq!(io.timing.light_fade_count(), 0);
}

#[test]
fn a_light_that_restarts_its_own_fade_keeps_pulsing() {
    let mut io = IoManager::new();
    let mut host = MockHost::new();
    let a = light(&mut host, "a", 1.0);
    io.register_custom("light", "startfade", |io, host, e, _p| io.start_light_fade(host, e, 1.0, FadeDuration::Seconds(0.1), false));
    host.add_conn(a, OutputConnection::new("OnTurnedOff", "a", "StartFade"));
    io.start_light_fade(&mut host, a, 0.0, FadeDuration::Seconds(0.1), true).unwrap();
    for _ in 0..8 {
        io.update_light_fades(&mut host, TICK);
    }
    assert_eq!(host.fired.len(), 1);
    let state = io.timing.light_fade(a).expect("the self-loop's new fade was deleted with the old one");
    assert!(state.to == 1.0 && !state.end_off);
}

#[test]
fn outputs_fire_after_every_fade_has_advanced() {
    let mut io = IoManager::new();
    let mut host = MockHost::new();
    let a = light(&mut host, "a", 1.0);
    let b = light(&mut host, "b", 1.0);
    let seen: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>> = Default::default();
    let s2 = seen.clone();
    io.register_custom("brush", "look", move |_io, host, _e, _p| {
        let st = |x: EntityRef| host.props(x).unwrap().get("state").and_then(Value::as_str).unwrap_or("").to_string();
        s2.lock().unwrap().push((st(a), st(b)));
        Ok(())
    });
    host.brush("watcher", &[]);
    for l in [a, b] {
        host.add_conn(l, OutputConnection::new("OnTurnedOff", "watcher", "Look"));
    }
    io.start_light_fade(&mut host, a, 0.0, FadeDuration::Seconds(0.05), true).unwrap();
    io.start_light_fade(&mut host, b, 0.0, FadeDuration::Seconds(0.05), true).unwrap();
    for _ in 0..4 {
        io.update_light_fades(&mut host, TICK);
    }
    let off = || ("off".to_string(), "off".to_string());
    assert_eq!(*seen.lock().unwrap(), vec![off(), off()]);
    assert_eq!(io.timing.light_fade_count(), 0);
}

#[test]
fn light_inputs() {
    let mut io = IoManager::new();
    register_all_input_handlers(&mut io);
    let mut host = MockHost::new();
    let l = host.thing("light", "lamp", &[("intensity", Value::Float(2.0)), ("state", s("on"))]);
    send(&mut io, &mut host, l, "Toggle", "");
    assert_eq!(host.get(l, "state"), Some(&s("off")));
    send(&mut io, &mut host, l, "SetBrightness", "12");
    assert_eq!(intensity(&host, l), 10.0);
    send(&mut io, &mut host, l, "SetBrightness", "nan");
    assert_eq!(intensity(&host, l), 10.0);
    send(&mut io, &mut host, l, "SetBrightness", "");
    assert_eq!(intensity(&host, l), 1.0);
    send(&mut io, &mut host, l, "SetColor", "300 -5 7");
    assert_eq!(host.get(l, "colour"), Some(&fio_json::parse("[300, -5, 7]").unwrap()));
    send(&mut io, &mut host, l, "ToggleShadows", "");
    assert_eq!(host.get(l, "casts_shadows"), Some(&t()));
    host.set_prop(l, "casts_shadows", s(" Yes "));
    send(&mut io, &mut host, l, "ToggleShadows", "");
    assert_eq!(host.get(l, "casts_shadows"), Some(&Value::Bool(false)));
    // FadeOut remembers the nominal brightness; FadeIn returns to it from black.
    host.set_prop(l, "intensity", Value::Float(2.0));
    host.set_prop(l, "state", s("on"));
    send(&mut io, &mut host, l, "FadeOut", "0.5");
    for _ in 0..40 {
        io.update_light_fades(&mut host, TICK);
    }
    assert_eq!(host.get(l, "state"), Some(&s("off")));
    host.fired.clear();
    send(&mut io, &mut host, l, "FadeIn", "");
    assert_eq!(intensity(&host, l), 0.0);
    assert_eq!(host.outputs_of("lamp"), ["OnTurnedOn"]);
    for _ in 0..70 {
        io.update_light_fades(&mut host, TICK);
    }
    assert_eq!(intensity(&host, l), 2.0);
    // a zero-length (or NaN) fade applies at once
    send(&mut io, &mut host, l, "FadeOut", "nan");
    assert_eq!((intensity(&host, l), host.get(l, "state").cloned()), (0.0, Some(s("off"))));
}

#[test]
fn a_real_light_fade_advances() {
    // test_logic_timing_advances_a_real_light_fade
    let mut io = IoManager::new();
    let mut host = MockHost::new();
    let l = light(&mut host, "lamp", 0.0);
    io.start_light_fade(&mut host, l, 1.0, FadeDuration::Seconds(1.0), true).unwrap();
    io.update_light_fades(&mut host, 1.0);
    assert_eq!(intensity(&host, l), 1.0);
    assert_eq!(host.get(l, "state"), Some(&s("off")));
    assert_eq!(io.timing.light_fade_count(), 0);
}

/// The list is never walked: a step of the scheduler looks at the triggers
/// that are due in it and at no other, and a change moves only the trigger
/// that the journal names.
#[test]
#[cfg(debug_assertions)]
fn a_step_looks_only_at_what_is_due() {
    let looked = |io: &mut IoManager, host: &mut MockHost, ticks: usize| -> u64 {
        fio_prof::tally::begin();
        for _ in 0..ticks {
            io.handle_triggers(host, false, TICK);
        }
        fio_prof::tally::take().iter().map(|(_, l)| l.rows).sum()
    };
    let mut io = IoManager::new();
    let mut host = MockHost::new();
    host.written = Some(Vec::new());
    host.player = Some(player_at([-1000.0, 0.0, 0.0], 0.0));
    let interval = |i: usize| [1.0, 0.5, 0.25][i % 3];
    let mut all = Vec::new();
    for i in 0..300 {
        let b = host.brush(
            &format!("t{i}"),
            &[
                ("pos", vec3([i as f64 * 100.0, 0.0, 0.0])),
                ("size", vec3([20.0; 3])),
                ("is_trigger", t()),
                ("trigger_type", s("Multiple")),
                ("trigger_poll_interval", Value::Float(interval(i))),
            ],
        );
        host.set_prop(b, "id", Value::Int(i as i64 + 1));
        all.push(b);
    }
    rebuild(&mut io, &host);
    io.reset_trigger_state(&mut host);
    looked(&mut io, &mut host, 60);
    // A second: a hundred once, a hundred twice and a hundred four times.
    assert_eq!(looked(&mut io, &mut host, 60), 100 + 200 + 400);
    // Between two steps: none.
    looked(&mut io, &mut host, 1);
    assert_eq!(looked(&mut io, &mut host, 10), 0);
    looked(&mut io, &mut host, 4);
    // One goes from a second to a quarter: three more looks, of it alone.
    host.set_prop(all[0], "trigger_poll_interval", Value::Float(0.25));
    looked(&mut io, &mut host, 60);
    assert_eq!(looked(&mut io, &mut host, 60), 700 + 3);
}
