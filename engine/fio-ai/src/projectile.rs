//! `engine/projectile_table.py`: structure-of-arrays storage for live
//! monster projectiles (`f32` columns, as NumPy stores them).
//!
//! Armed rows (rockets: `blast`, `light`) belong to the player's weapons and
//! are kept by the session (`fio_sim::combat::Armed`). The per-tick advance of the store
//! (`LogicCombat._update_monster_projectiles`) is
//! [`crate::MonsterAI::update_projectiles`].

use fio_world::Handle;

/// `PLAYER_PROJECTILE_OWNER`: the first player's.
pub const PLAYER_PROJECTILE_OWNER: i64 = 0;

/// The owner id the shots of player `id` carry (ids count from 1): the
/// first's is [`PLAYER_PROJECTILE_OWNER`], the others' go down from it.
pub fn player_key(id: u32) -> i64 {
    PLAYER_PROJECTILE_OWNER + 1 - i64::from(id)
}

/// The player an owner id names (the inverse of [`player_key`]).
pub fn owner_player(owner: i64) -> Option<u32> {
    (owner <= PLAYER_PROJECTILE_OWNER).then(|| (PLAYER_PROJECTILE_OWNER + 1 - owner) as u32)
}

/// The owner id a monster's projectiles carry (Python: `id(monster)`; any
/// nonzero integer unique per live monster).
pub fn owner_key(h: Handle) -> i64 {
    ((h.gen as i64) << 32) | (h.slot as i64 + 1)
}

/// The monster an owner id names (the inverse of [`owner_key`]).
pub fn owner_handle(owner: i64) -> Option<Handle> {
    if owner <= 0 {
        return None;
    }
    let slot = (owner & 0xffff_ffff) as u32;
    if slot == 0 {
        return None;
    }
    Some(Handle { slot: slot - 1, gen: (owner >> 32) as u32 })
}

/// Dense SoA store for monster projectiles.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ProjectileStore {
    pub pos: Vec<[f32; 3]>,
    pub vel: Vec<[f32; 3]>,
    pub lifetime: Vec<f32>,
    pub distance: Vec<f32>,
    pub owner_id: Vec<i64>,
    pub damage: Vec<f32>,
    /// The weapon's item name, or empty (Rust only).
    pub weapon: Vec<&'static str>,
}

impl ProjectileStore {
    pub fn len(&self) -> usize {
        self.pos.len()
    }
    pub fn is_empty(&self) -> bool {
        self.pos.is_empty()
    }

    /// `add(pos, vel, owner_id, damage, lifetime)`: one row (values rounded
    /// to `f32` as the NumPy columns store them). Returns its index.
    pub fn add(&mut self, pos: [f64; 3], vel: [f64; 3], owner_id: i64, damage: f64, lifetime: f64) -> usize {
        self.pos.push([pos[0] as f32, pos[1] as f32, pos[2] as f32]);
        self.vel.push([vel[0] as f32, vel[1] as f32, vel[2] as f32]);
        self.owner_id.push(owner_id);
        self.damage.push(damage as f32);
        self.lifetime.push(lifetime as f32);
        self.distance.push(0.0);
        self.weapon.push("");
        self.pos.len() - 1
    }

    pub fn clear(&mut self) {
        self.pos.clear();
        self.vel.clear();
        self.lifetime.clear();
        self.distance.clear();
        self.owner_id.clear();
        self.damage.clear();
        self.weapon.clear();
    }

    /// Keep only the rows in `keep` (ascending), in order.
    pub fn compact(&mut self, keep: &[usize]) {
        fn take<T: Copy>(v: &mut Vec<T>, keep: &[usize]) {
            let kept: Vec<T> = keep.iter().map(|&i| v[i]).collect();
            *v = kept;
        }
        take(&mut self.pos, keep);
        take(&mut self.vel, keep);
        take(&mut self.lifetime, keep);
        take(&mut self.distance, keep);
        take(&mut self.owner_id, keep);
        take(&mut self.damage, keep);
        take(&mut self.weapon, keep);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn owner_keys_round_trip_and_never_collide_with_the_player() {
        let h = Handle { slot: 0, gen: 0 };
        assert_ne!(owner_key(h), PLAYER_PROJECTILE_OWNER);
        assert_eq!(owner_handle(owner_key(h)), Some(h));
        let h = Handle { slot: 41, gen: 7 };
        assert_eq!(owner_handle(owner_key(h)), Some(h));
        assert_eq!(owner_handle(PLAYER_PROJECTILE_OWNER), None);
    }

    #[test]
    fn add_rounds_to_f32_and_compact_keeps_order() {
        let mut s = ProjectileStore::default();
        s.add([0.1, 0.2, 0.3], [1.0, 2.0, 3.0], 5, 20.0, 4.0);
        s.add([1.0, 1.0, 1.0], [0.0; 3], 6, 10.0, 4.0);
        s.add([2.0, 2.0, 2.0], [0.0; 3], 7, 10.0, 4.0);
        assert_eq!(s.pos[0][0], 0.1f32);
        s.compact(&[0, 2]);
        assert_eq!(s.owner_id, [5, 7]);
        assert_eq!(s.len(), 2);
    }
}
