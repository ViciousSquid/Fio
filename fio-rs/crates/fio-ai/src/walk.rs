//! A monster walked by somebody else than its own AI (Rust only): a game's
//! code, a tick at a time. It goes by the monster's own body, as the AI has
//! it walk, and the AI sits that monster's next pass out, so the two never
//! both move it. One whose AI is off (`disabled`) can be walked as well.

use fio_json::Value;
use fio_math::Vec3;
use fio_world::{Handle, World};

use crate::ai::{pos32, pos64, props, set_pos_v, set_render_flag, Cx, MonsterAi};
use crate::facing::face_direction;
use crate::host::MONSTER_KIND;
use crate::props::{monster_type, truthy};

/// The longest step it is walked in, and the most of them in a tick.
const LONGEST: f64 = 20.0;
const MOST_STEPS: i64 = 80;

impl MonsterAi {
    /// A living monster that is in the world. (`_kill`: the AI's next pass
    /// has it die.)
    pub fn may_walk(world: &World, monster: Handle) -> bool {
        world.things.row(monster).is_some_and(|at| {
            let p = &world.things.props[at];
            &*world.things.kind[at] == MONSTER_KIND
                && !world.things.hidden(at)
                && !["dead", "_kill"].iter().any(|k| truthy(p, k))
        })
    }

    /// Walk `monster` for `delta` seconds: toward `(x, z)` (of any length),
    /// `speed` units a second along the ground, facing that way; with no way
    /// or no speed it stands, and falls if it is in the air. False, and
    /// nothing done, for anything but a living monster that is in the world
    /// (and for a way that is no number).
    pub fn walk_by(
        &mut self,
        cx: &mut Cx,
        monster: Handle,
        x: f64,
        z: f64,
        speed: f64,
        delta: f64,
    ) -> bool {
        if !Self::may_walk(cx.world, monster) {
            return false;
        }
        let p = props(cx.world, monster);
        let length = fio_physics::num::py_hypot(x, z);
        if !length.is_finite() || !speed.is_finite() {
            return false;
        }
        let flying = monster_type(p) == "flying";
        if truthy(p, "is_shooting") {
            set_render_flag(cx.world, monster, "is_shooting", Value::Bool(false));
        }
        self.walked.insert(monster);
        self.state_for(cx.world, monster);
        self.chase_stuck_pop(monster);

        let row = self.gravity_row_of(monster);
        match row {
            Some(row) => self.gravity_stand(cx, row, delta),
            None if !flying => self.fall(cx, monster, delta),
            None => {}
        }
        if length > 1e-9 && speed > 0.0 {
            face_direction(cx.world, monster, x, z);
            let far = (speed * delta).min(LONGEST * MOST_STEPS as f64);
            let steps = ((far / LONGEST).ceil() as i64).clamp(1, MOST_STEPS);
            self.gravity.current = row;
            let way = self.flatten(Vec3::new((x / length) as f32, 0.0, (z / length) as f32));
            for _ in 0..steps {
                let Some(way) = way else { break };
                let here = pos32(cx.world, monster);
                let Some(moved) =
                    self.try_step(cx, monster, here, way * (far / steps as f64) as f32)
                else {
                    break;
                };
                let moved = self.landed(cx, monster, flying, here, moved);
                set_pos_v(cx.world, monster, moved);
            }
            self.gravity.current = None;
        }
        // The table the AI and the bodies read.
        if let Some(&row) = self
            .table
            .row_of
            .get(&monster)
            .filter(|&&r| r < self.table.count)
        {
            self.table.pos[row] = pos64(cx.world, monster);
        }
        true
    }
}
