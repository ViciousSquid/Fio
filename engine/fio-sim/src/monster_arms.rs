//! Monsters with the player's weapons (Rust only; owner, 2026-12-22;
//! PARITY.md, "Monsters' inventories and weapons"): which one a monster
//! takes up for a shot, what it does in its hands, and what is left where
//! it dies.

use fio_ai::constants::MONSTER_PROJECTILE_MAX_DIST;
use fio_ai::constants::MONSTER_SHOOT_INTERVAL;
use fio_ai::host::{Flight, WeaponShot};
use fio_ai::props::truthy;
use fio_ai::supplies::Stock;
use fio_ai::{inventory, supplies};
use fio_json::{Map, Value};

use crate::items::{ItemRegistry, Mode, WeaponSpec, ITEM_IDS};

/// The pistol's damage: a monster's own Damage is what it does with one, and
/// every other weapon as much more as it is stronger.
const PISTOL_DAMAGE: f64 = 25.0;
/// The shotgun is at its best to here, and at a fifth of it from there on.
const CLOSE: f64 = 320.0;
const FAR: f64 = 1024.0;
/// A rocket can be stepped away from.
const DODGED: f64 = 0.5;
/// It keeps the weapon in its hand unless another is this much better.
const BOTHER: f64 = 1.2;

/// The share of a shot that lands on somebody `distance` away.
fn lands(slot: usize, w: &WeaponSpec, distance: f64) -> f64 {
    if w.mode != Mode::Hitscan || (slot != 1 && w.spread <= 0.0) {
        return 1.0;
    }
    1.0 - 0.8 * ((distance - CLOSE) / (FAR - CLOSE)).clamp(0.0, 1.0)
}

/// How good `w` (in `slot`) is at `distance`; `None`: not to be used there.
fn worth(slot: usize, w: &WeaponSpec, distance: f64) -> Option<f64> {
    if distance > w.range {
        return None;
    }
    let hit = (w.damage * w.pellets.max(1)) as f64;
    Some(match w.mode {
        Mode::None => return None,
        // Never where its own blast would reach it.
        Mode::Projectile if distance <= w.splash_radius => return None,
        Mode::Projectile => (hit + w.splash_damage as f64) * DODGED,
        Mode::Hitscan | Mode::Melee => hit * lands(slot, w, distance),
    })
}

/// The weapon a monster shoots with at `distance`, of those it carries and
/// has the shots for.
pub fn choose(stock: &Stock, items: &ItemRegistry, distance: f64) -> Option<WeaponShot> {
    let carried = stock.carried();
    let ammo = |rockets: bool| match (stock.limited(), rockets) {
        (false, _) => i64::MAX,
        (true, true) => carried.count(supplies::ROCKETS),
        (true, false) => stock.ammo(),
    };
    let mut best: Option<(f64, usize, &WeaponSpec)> = None;
    for (slot, id) in ITEM_IDS.iter().enumerate() {
        let Some(w) = items.by_slot(slot).and_then(|i| i.weapon.as_ref()) else {
            continue;
        };
        let blasts = w.splash_damage > 0 && w.splash_radius > 0.0;
        if w.ammo_per_shot > ammo(w.rockets)
            || carried.count(id) == 0
            || (blasts && stock.no_blast())
        {
            continue;
        }
        let Some(mut worth) = worth(slot, w, distance) else {
            continue;
        };
        if stock.in_hand() == *id {
            worth *= BOTHER;
        }
        if best.is_none_or(|b| worth > b.0) {
            best = Some((worth, slot, w));
        }
    }
    let (_, slot, w) = best?;
    Some(shot_of(stock, slot, w, distance))
}

/// A shot of the rocket launcher it carries, if it has a rocket for it.
pub fn launcher(stock: &Stock, items: &ItemRegistry) -> Option<WeaponShot> {
    let slot = ITEM_IDS.iter().position(|id| *id == supplies::LAUNCHER)?;
    let w = items.by_slot(slot)?.weapon.as_ref()?;
    let carried = stock.carried();
    let has = carried.count(supplies::LAUNCHER) > 0
        && (!stock.limited() || carried.count(supplies::ROCKETS) >= w.ammo_per_shot);
    (has && w.mode == Mode::Projectile).then(|| shot_of(stock, slot, w, 0.0))
}

fn shot_of(stock: &Stock, slot: usize, w: &WeaponSpec, distance: f64) -> WeaponShot {
    let own = stock.damage() as f64;
    let scaled = |damage: f64| own * damage / PISTOL_DAMAGE;
    let flight = (w.mode == Mode::Projectile).then(|| Flight {
        speed: w.projectile_speed,
        lifetime: w.range.min(MONSTER_PROJECTILE_MAX_DIST) / w.projectile_speed,
        blast: [
            scaled(w.splash_damage as f64) as f32,
            w.splash_radius as f32,
            w.splash_force as f32,
        ],
        light: (w.light_radius > 0.0).then_some((
            w.light_colour,
            w.light_intensity,
            w.light_radius,
        )),
    });
    WeaponShot {
        id: ITEM_IDS[slot],
        damage: scaled((w.damage * w.pellets.max(1)) as f64 * lands(slot, w, distance)).round()
            as i64,
        interval: w.cooldown.max(MONSTER_SHOOT_INTERVAL),
        ammo: w.ammo_per_shot,
        rockets: w.rockets,
        sound: w.sound.clone(),
        flight,
    }
}

/// What monster `p` leaves where it dies: the items a pickup can be made of
/// (weapons, keys, its shots), each with the pickup's properties. The rest
/// stays with the body.
pub(crate) fn droppable(p: &Map) -> Vec<(String, Map)> {
    let mut items = inventory::contents(p);
    let rockets = |name: &str| name == supplies::ROCKETS && supplies::limited(p);
    items.retain(|(name, _)| {
        rockets(name) || ITEM_IDS.contains(&name.as_str()) || name.ends_with("_key")
    });
    if supplies::limited(p) && truthy(p, "inventory_enabled") && supplies::ammo(p) > 0 {
        items.push((supplies::AMMO.into(), supplies::ammo(p)));
    }
    let kit = |(name, n): (String, i64)| {
        let mut kit = Map::new();
        let kind = match name.as_str() {
            supplies::AMMO => "ammo",
            supplies::ROCKETS => "rockets",
            id if ITEM_IDS.contains(&id) => "item",
            _ => "key",
        };
        kit.insert("name", Value::Str(format!("Dropped {name}").into()));
        kit.insert("render_mode", Value::Str("billboard".into()));
        kit.insert("physics_enabled", Value::Bool(false));
        kit.insert("collect_enabled", Value::Bool(true));
        kit.insert("collect_activation", Value::Str("walk_over".into()));
        kit.insert("collect_type", Value::Str(kind.into()));
        match kind {
            "ammo" | "rockets" => kit.insert("collect_value", Value::Int(n)),
            "item" => kit.insert("collect_item", Value::Str(name.as_str().into())),
            _ => kit.insert("collect_key_name", Value::Str(name.as_str().into())),
        };
        (name, kit)
    };
    items.into_iter().map(kit).collect()
}
