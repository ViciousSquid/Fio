//! What a player has in their hands goes with them to the next map (Rust
//! only; owner, 2026-12-26): the same Prop, by its UUID, as it is now.
//!
//! In the map come to it is there for that Play, as whatever Play adds: Stop
//! takes it out, and no map file has it. A map that has a Prop of that UUID
//! itself (the one it was taken from, or a copy) has it once: that one is in
//! the hands, and not where the map has it. A physics brush stays behind, for
//! Play adds no brushes.

use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef, World};

use crate::pickups::view_of;
use crate::savegame::{id_of, overlay_thing, session_key};
use crate::session::PlaySession;

/// A Prop on its way from one map to the next.
#[derive(Clone, Debug)]
pub struct InHand {
    record: Map,
    /// How far from the eye it is held.
    reach: f64,
    /// The player's yaw, which it is turned by.
    yaw: f64,
}

impl PlaySession {
    /// What each player holds.
    pub fn in_hands(&self, world: &World) -> Vec<Option<InHand>> {
        let holds = |p: &crate::players::PlayerSlot| {
            let row = world.things.row(p.hands.held_thing()?)?;
            let mut record = world.thing_record(row);
            let props = record.get_mut("properties")?.as_object_mut()?;
            props.retain(|k, _| !session_key(k));
            let (eye, _) = view_of(&p.body);
            let at = world.things.pos[row].to_array();
            let way: [f64; 3] = std::array::from_fn(|k| at[k] - eye[k]);
            Some(InHand {
                record,
                reach: way.iter().map(|v| v * v).sum::<f64>().sqrt(),
                yaw: p.body.angle,
            })
        };
        self.players.iter().map(holds).collect()
    }

    /// The player at `place` has `had` in their hands. `Err`: why not.
    pub fn puts_in_hand(
        &mut self,
        world: &mut World,
        place: usize,
        had: InHand,
    ) -> Result<Handle, String> {
        let mut record = had.record;
        let body = &self
            .players
            .iter()
            .nth(place)
            .ok_or("nobody is there")?
            .body;
        let (eye, forward) = view_of(body);
        let turned = (body.angle - had.yaw).to_degrees();
        // Before them, or, with a wall there, where they are.
        let mut at: [f64; 3] = std::array::from_fn(|k| eye[k] + forward[k] * had.reach);
        let point = |p: [f64; 3]| fio_math::DVec3::from_array(p).as_vec3();
        if !self.grid.has_line_of_sight(point(eye), point(at), true) {
            at = eye;
        }
        record.insert("pos", Value::vec3(at));
        let props = record.get_mut("properties").and_then(Value::as_object_mut);
        let props = props.ok_or("it is no Prop")?;
        if let Some(Value::Array(r)) = props.get_mut("rotation") {
            if let Some(yaw) = r.get(1).and_then(Value::as_f64) {
                r[1] = Value::Float(yaw + turned);
            }
        }
        let id = id_of(props);
        self.stays(world, &id);
        let h = match world.lookup_id(&id) {
            None if !self.gameplay.state.room_for_another() => {
                return Err(crate::io_host::NO_ROOM.into())
            }
            None => self.add_session_body(world, &record),
            Some(ObjectRef::Thing(h)) if self.pickups.props().contains(&h) => {
                self.write_log.flush(world);
                overlay_thing(world, &mut self.write_log, h, props);
                self.place_thing(world, h, at);
                // Its body with it, as that one was turned.
                self.props.remove_thing(h);
                self.embodies(world, h);
                h
            }
            Some(_) => return Err(format!("another object of this map has its id {id}")),
        };
        self.players.act_as(place);
        self.takes_in_hand(world, h);
        self.players.act_as(0);
        Ok(h)
    }
}
