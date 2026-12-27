//! What a map has in more than one way, told by a die as Play starts (Rust
//! only). An object may keep `variations`:
//!
//! - `{"dice": "Bunting", "sides": [{...}, {...}, {...}]}`: a die of so many
//!   sides, and what of the object is otherwise on each (an empty side: as it
//!   was made). All objects that name a die go by one throw of it. A side's
//!   `gui_phosphor` is the colour of the object's terminal screens, and
//!   `repaint` (`{"red.webp": "green.webp"}`) changes the textures of a
//!   brush's faces.
//! - `{"dice": "Mail", "deal": ["gui_faces"]}`: the objects that name it hand
//!   these of their properties round among themselves; none is lost and none
//!   there twice.
//! - or a list of such.
//!
//! It is done once, before anything is made of the map, so what is not
//! chosen costs nothing. Stop puts it all back. Without a roll
//! ([`World::play_roll`]) the map is as it was made.

use std::collections::BTreeMap;

use fio_json::{Map, Value};
use fio_world::{ObjectRef, World};

use crate::writes::WriteLog;

pub const KEY: &str = "variations";

/// The throw of the die called `name`: 0 to `sides` - 1.
pub fn throw(roll: u64, name: &str, sides: usize) -> usize {
    let mut x = name.bytes().fold(roll ^ 0xcbf2_9ce4_8422_2325, |h, b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    });
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    ((x ^ (x >> 31)) % sides.max(1) as u64) as usize
}

fn each(v: &Value) -> Vec<&Map> {
    match v {
        Value::Object(m) => vec![m],
        Value::Array(a) => a.iter().filter_map(Value::as_object).collect(),
        _ => Vec::new(),
    }
}

/// The faces of a brush in other textures: from what to what.
fn repaint(shape: &mut Map, to: &Value) {
    let Some(Value::Array(planes)) = shape.get_mut("planes") else {
        return;
    };
    for face in planes.iter_mut() {
        let Value::Object(face) = face else { continue };
        let new = face.get("texture").and_then(Value::as_str);
        if let Some(new) = new.and_then(|now| to.get(now)).cloned() {
            face.insert("texture", new);
        }
    }
}

fn screens_in(faces: &mut Value, colour: &Value) {
    let mut paint = |v: &mut Value| {
        if let Value::Object(m) = v {
            m.insert("phosphor", colour.clone());
        }
    };
    match faces {
        Value::Array(a) => a.iter_mut().for_each(paint),
        Value::Object(m) => {
            let faces: Vec<_> = m.keys().cloned().collect();
            faces
                .iter()
                .filter_map(|k| m.get_mut(k.as_str()).map(&mut paint))
                .count();
        }
        _ => {}
    }
}

/// Throw the dice and make the map so.
pub fn start(world: &mut World, log: &mut WriteLog) {
    let Some(roll) = world.play_roll else { return };
    let (mut sides, mut hands) = (Vec::new(), BTreeMap::<String, Vec<_>>::new());
    let mut look = |o: ObjectRef, rec: &Map| {
        for v in rec.get(KEY).map(each).unwrap_or_default() {
            let Some(name) = v.get("dice").and_then(Value::as_str) else {
                continue;
            };
            if let Some(Value::Array(all)) = v.get("sides") {
                let side = all.get(throw(roll, name, all.len()));
                if let Some(Value::Object(side)) = side.filter(|_| !all.is_empty()) {
                    sides.push((o, side.clone()));
                }
            }
            if let Some(Value::Array(keys)) = v.get("deal") {
                let keys = keys.iter().filter_map(Value::as_str).map(String::from);
                let keys: Vec<String> = keys.collect();
                let of: Vec<_> = keys.iter().map(|k| rec.get(k.as_str()).cloned()).collect();
                hands.entry(name.into()).or_default().push((o, keys, of));
            }
        }
    };
    for (r, rec) in world.brushes.records.iter().enumerate() {
        look(ObjectRef::Brush(world.brushes.handle(r)), rec);
    }
    for (r, rec) in world.things.props.iter().enumerate() {
        look(ObjectRef::Thing(world.things.handle(r)), rec);
    }
    for (name, hand) in hands {
        // (Fisher and Yates.)
        let mut order: Vec<usize> = (0..hand.len()).collect();
        for k in (1..order.len()).rev() {
            order.swap(k, throw(roll, &format!("{name} {k}"), k + 1));
        }
        for ((o, keys, _), from) in hand.iter().zip(order) {
            let keys: Vec<&str> = keys.iter().map(String::as_str).collect();
            log.write_keys(world, *o, &keys, false, |rec| {
                for (k, v) in keys.iter().zip(&hand[from].2) {
                    if let Some(v) = v {
                        rec.insert(*k, v.clone());
                    }
                }
            });
        }
    }
    for (o, side) in sides {
        let mut keys: Vec<&str> = side.keys().map(|k| k.as_str()).collect();
        for k in &mut keys {
            match *k {
                "gui_phosphor" => *k = "gui_faces",
                "repaint" => *k = "geometry",
                _ => {}
            }
        }
        log.write_keys(world, o, &keys, false, |rec| {
            for (k, v) in side.iter() {
                if k.as_str() == "gui_phosphor" {
                    if let Some(faces) = rec.get_mut("gui_faces") {
                        screens_in(faces, v);
                    }
                } else if k.as_str() == "repaint" {
                    if let Some(Value::Object(shape)) = rec.get_mut("geometry") {
                        repaint(shape, v);
                    }
                } else {
                    rec.insert(k.clone(), v.clone());
                }
            }
        });
    }
}
