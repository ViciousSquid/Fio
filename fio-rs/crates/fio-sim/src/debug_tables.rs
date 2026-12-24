//! Debug Tables: the dense tables as Python's instrument copies and exports
//! them (`fio-debug-tables-v1`).
//!
//! Python reference: `tools/debug_tables.py` (`DebugTablesWindow.refresh`,
//! `_copy_*`, `export_snapshot`, `_update_memory`, `_follow_chain`,
//! `_selection_dump`). A [`Snapshot`] is the instrument's copy, taken from
//! the published frame ([`Frame`]), the World and the Play session, only
//! when asked: nothing here runs on the tick or the frame.
//!
//! The export ([`export_zip`]) has Python's layout: `manifest.json`,
//! `pipeline.json` / `.txt`, `<Table>/<column>.npy`, `memory.json` /
//! `.txt`, `key_microscope.json` / `.txt`, `follow_selection.txt`, plus
//! `row_ids.json` (each table's authored id per live row, for matching rows
//! by object; the headless Python exporter adds the same file). Column
//! names, dtypes and trailing shapes are Python's wherever Rust has the
//! column with the same meaning; a table or column Rust does not have is
//! absent (Python's "absence is explicit"), and the mapping is
//! `fio-rs/diff/DEBUG_TABLES.md`.
//!
//! Deviations: the Render and Entity tables are exported at their live row
//! count (Rust keeps no spare capacity in them; Python exports the
//! allocated capacity, `memory.json`'s `count` / `live_shape` give the live
//! part on both sides); `visible_brush_slots` and the key microscope are
//! absent (Rust culls on the GPU by chunk and keeps no per-brush texture
//! ids).

use fio_format::npy::{Array, Dtype};
use fio_format::zip::{ZipWriter, DEFLATED};
use fio_json::{Map, Value};
use fio_world::{Handle, World};

use crate::publish::Frame;
use crate::session::PlaySession;

pub const FORMAT: &str = "fio-debug-tables-v1";

/// `monster_table.MODE_NAMES`.
pub use fio_ai::table::MODE_NAMES;

/// One copied table: Python's `FrozenTable` / `ColumnTable`.
#[derive(Clone, Debug, Default)]
pub struct Table {
    /// The export folder (`RenderTable`, `SomaRows`, ...).
    pub label: &'static str,
    /// Live rows (`count`).
    pub count: usize,
    /// The authored id of each live row (`slot_of_id` inverted).
    pub ids: Vec<Option<String>>,
    /// `(name, column)` in Python's field order.
    pub fields: Vec<(String, Array)>,
}

impl Table {
    pub fn field(&self, name: &str) -> Option<&Array> {
        self.fields.iter().find(|(n, _)| n == name).map(|(_, a)| a)
    }

    /// `_num_bytes`: every column's `nbytes`.
    pub fn dense_bytes(&self) -> usize {
        self.fields.iter().map(|(_, a)| a.nbytes()).sum()
    }

    /// `slot_of_id.get(id)`, a live row only.
    pub fn slot_of(&self, id: &str) -> Option<usize> {
        self.ids
            .iter()
            .position(|i| i.as_deref() == Some(id))
            .filter(|&r| r < self.count)
    }

    fn push(&mut self, name: &str, a: Array) {
        self.fields.push((name.to_string(), a));
    }
}

/// The MONSTER AI section's numbers (`MonsterTable`'s counters).
#[derive(Clone, Debug, Default)]
pub struct MonsterInfo {
    pub path: String,
    pub rows_read: usize,
    pub rays_cast: usize,
    pub python_rows: usize,
    pub team_names: Vec<String>,
}

/// The PORTALS section: every portal `(name, partner, active, open)` and
/// the open pairs.
#[derive(Clone, Debug, Default)]
pub struct PortalInfo {
    pub listing: Vec<(String, String, bool, bool)>,
    pub pairs: Vec<(String, String)>,
}

#[derive(Clone, Debug, Default)]
pub struct GravityInfo {
    pub names: Vec<String>,
    pub active: bool,
    pub version: u64,
    pub changed: usize,
}

#[derive(Clone, Debug, Default)]
pub struct SomaInfo {
    pub bodies: usize,
    pub awake: usize,
    pub steps: u64,
}

/// What the instrument shows and exports: Python's copies after a
/// `refresh()`.
#[derive(Clone, Debug)]
pub struct Snapshot {
    pub is_play_mode: bool,
    /// The session clock (`snapshot.timestamp`); 0 in Edit.
    pub timestamp: f64,
    pub tables: Vec<Table>,
    pub monster: Option<MonsterInfo>,
    pub portals: Option<PortalInfo>,
    pub gravity: Option<GravityInfo>,
    pub soma: Option<SomaInfo>,
    /// The primary selection's authored id; `Err` why there is none
    /// (`NO SELECTION`, `SELECTION HAS NO ID`).
    pub selected: Result<String, &'static str>,
}

/// What the app adds that the simulation does not know: the renderer, its
/// statistics, the measured timings and the app's own dashboard lines.
#[derive(Clone, Debug, Default)]
pub struct Extras {
    /// `renderer` (the registry name; `-` without a view).
    pub renderer: String,
    /// The last frame's, shadows and interface with it. `None`: not known.
    pub draw_calls: Option<u64>,
    pub visible_triangles: Option<u64>,
    /// `timings_ms` entries (`tick`, `paint`, ...), in order.
    pub timings: Vec<(String, f64)>,
    /// Rust's own PIPELINE lines (GPU pools, work counters), appended to
    /// `pipeline.txt`.
    pub pipeline_lines: Vec<String>,
}

fn ids_of(store_ids: &[Box<str>]) -> Vec<Option<String>> {
    store_ids
        .iter()
        .map(|s| (!s.is_empty()).then(|| s.to_string()))
        .collect()
}

fn thing_id(world: &World, h: Handle) -> Option<String> {
    let r = world.things.row(h)?;
    let s = &world.things.ids[r];
    (!s.is_empty()).then(|| s.to_string())
}

fn thing_name(world: &World, h: Handle) -> String {
    world
        .things
        .row(h)
        .and_then(|r| match world.things.props[r].get("name") {
            Some(Value::Str(s)) => Some(s.clone()),
            _ => None,
        })
        .unwrap_or_else(|| "?".into())
}

/// `RenderTable`: the published brush columns Rust has.
fn render_table(world: &World, frame: &Frame) -> Table {
    let rows = frame.brushes.rows();
    let n = rows.len();
    let mut t = Table {
        label: "RenderTable",
        count: n,
        ..Default::default()
    };
    let mut ids = ids_of(&world.brushes.ids);
    ids.resize(n, None);
    t.ids = ids;
    t.push(
        "bounds",
        Array::from_rows(&rows.iter().map(|r| r.bounds).collect::<Vec<_>>(), &[6]),
    );
    t.push(
        "rot",
        Array::from_rows(&rows.iter().map(|r| r.rot).collect::<Vec<_>>(), &[4]),
    );
    t.push(
        "hidden",
        Array::from_slice(&rows.iter().map(|r| r.hidden).collect::<Vec<_>>()),
    );
    // `shown()`: the rows not hidden, as a mask and as slots.
    let mask: Vec<bool> = rows.iter().map(|r| !r.hidden).collect();
    let slots: Vec<i64> = (0..n as i64).filter(|&r| mask[r as usize]).collect();
    t.push("_shown_mask", Array::from_slice(&mask));
    t.push("_shown_slots", Array::from_slice(&slots));
    t
}

/// `EntityTable`: the published thing columns Rust has, in Python's
/// `_COLUMNS` order, then `all_slots`.
fn entity_table(world: &World, frame: &Frame) -> Table {
    let e = &frame.entities;
    let n = e.count();
    let mut t = Table {
        label: "EntityTable",
        count: n,
        ..Default::default()
    };
    let mut ids = ids_of(&world.things.ids);
    ids.resize(n, None);
    t.ids = ids;
    fn column<T>(n: usize, of: impl Fn(usize) -> T) -> Vec<T> {
        (0..n).map(of).collect()
    }
    t.push("pos", Array::from_rows(&column(n, |r| e.pos(r)), &[3]));
    t.push(
        "class_bits",
        Array::from_slice(&column(n, |r| e.class_bits(r))),
    );
    t.push("hidden", Array::from_slice(&column(n, |r| e.hidden(r))));
    t.push(
        "sprite_size",
        Array::from_rows(&column(n, |r| e.sprite_size(r)), &[2]),
    );
    t.push(
        "render_alpha",
        Array::from_slice(&column(n, |r| e.render_alpha(r))),
    );
    t.push(
        "sprite_fixed_yaw",
        Array::from_slice(&column(n, |r| e.sprite_fixed_yaw(r))),
    );
    t.push(
        "sprite_key_id",
        Array::from_slice(&column(n, |r| e.sprite_key(r))),
    );
    t.push(
        "monster_angle",
        Array::from_slice(&column(n, |r| e.monster_angle(r))),
    );
    t.push(
        "model_recipe_id",
        Array::from_slice(&column(n, |r| e.model_recipe_id(r))),
    );
    t.push(
        "model_base_matrix",
        Array::from_rows(&column(n, |r| e.model_base_matrix(r)), &[16]),
    );
    let all: Vec<i32> = (0..n as i32).collect();
    t.push("all_slots", Array::from_slice(&all));
    t
}

/// `MonsterTable` at its allocated capacity (Python's columns but `g_*`).
fn monster_table(world: &World, m: &fio_ai::table::MonsterTable) -> Table {
    let mut t = Table {
        label: "MonsterTable",
        count: m.count,
        ..Default::default()
    };
    t.ids = m
        .monsters
        .iter()
        .take(m.count)
        .map(|&h| thing_id(world, h))
        .collect();
    t.push("pos", Array::from_rows(&m.pos, &[3]));
    t.push("team", Array::from_slice(&m.team));
    t.push("hidden", Array::from_slice(&m.hidden));
    t.push("disabled", Array::from_slice(&m.disabled));
    t.push("dead", Array::from_slice(&m.dead));
    t.push("awake", Array::from_slice(&m.awake));
    t.push("triggered", Array::from_slice(&m.triggered));
    t.push("wake_on_sight", Array::from_slice(&m.wake_on_sight));
    t.push("can_hear", Array::from_slice(&m.can_hear));
    t.push("flying", Array::from_slice(&m.flying));
    t.push("sprite_height", Array::from_slice(&m.sprite_height));
    t.push("mass", Array::from_slice(&m.mass));
    t.push("shoot_timer", Array::from_slice(&m.shoot_timer));
    t.push("anim_timer", Array::from_slice(&m.anim_timer));
    t.push("in_sight", Array::from_slice(&m.in_sight));
    t.push("vel_y", Array::from_slice(&m.vel_y));
    t.push("target", Array::from_slice(&m.target));
    t.push("target_pos", Array::from_rows(&m.target_pos, &[3]));
    t.push("portal_via", Array::from_slice(&m.portal_via));
    t.push("dist_sq", Array::from_slice(&m.dist_sq));
    t.push("ground_y", Array::from_slice(&m.ground_y));
    t.push("mode", Array::from_slice(&m.mode));
    t.push("ray_cast", Array::from_slice(&m.ray_cast));
    t.push("fired", Array::from_slice(&m.fired));
    t
}

/// `SomaRows`: Soma's columns and each row's entity id (a brush body's
/// brush id).
fn soma_rows(world: &World, s: &PlaySession) -> Option<(Table, SomaInfo)> {
    let soma = &s.props.soma;
    let n = soma.len();
    if n == 0 {
        return None;
    }
    let mut t = Table {
        label: "SomaRows",
        count: n,
        ..Default::default()
    };
    t.ids = (0..n)
        .map(|r| {
            if let Some(Some(b)) = s.props.brushes.get(r) {
                let row = world.brushes.row(*b)?;
                let id = &world.brushes.ids[row];
                return (!id.is_empty()).then(|| id.to_string());
            }
            s.props.things.get(r).and_then(|&h| thing_id(world, h))
        })
        .collect();
    for (name, a) in soma.debug_columns() {
        t.push(name, a);
    }
    let info = SomaInfo {
        bodies: n,
        awake: soma.rows.awake.iter().take(n).filter(|a| **a).count(),
        steps: soma.physics_steps,
    };
    Some((t, info))
}

/// `TerrainTable`: the chunks of every terrain on, in the order they were
/// made. `terrain` (which of the map's) is Rust's own column; the height
/// grids themselves are left out.
pub fn terrain_table(ground: &crate::terrain::table::Ground) -> Option<Table> {
    use crate::terrain::table::LOD_RESOLUTIONS;
    let src = ground.source()?;
    let mut rows = Vec::new();
    for (i, (t, table)) in src.set.terrains.iter().zip(&ground.tables).enumerate() {
        rows.extend(
            table
                .chunks
                .iter()
                .map(|(&coord, c)| (i, c.waiting().0, coord, c, t)),
        );
    }
    if rows.is_empty() {
        return None;
    }
    rows.sort_by_key(|r| (r.0, r.1));
    let mut t = Table {
        label: "TerrainTable",
        count: rows.len(),
        ..Default::default()
    };
    t.ids = vec![None; rows.len()];
    macro_rules! column {
        ($name:literal, |$i:pat_param, $order:pat_param, $at:pat_param, $c:pat_param, $t:pat_param| $value:expr) => {
            let of = rows.iter().map(|&($i, $order, $at, $c, $t)| $value);
            t.push($name, Array::from_slice(&of.collect::<Vec<_>>()));
        };
    }
    let coords: Vec<[i64; 2]> = rows.iter().map(|r| [r.2 .0, r.2 .1]).collect();
    t.push("coord", Array::from_rows(&coords, &[2]));
    column!("key", |_, _, (x, z), _, _| (x << 32) + (z & 0xFFFF_FFFF));
    column!("live", |_, _, _, _, _| true);
    column!("order", |_, order, _, _, _| order as i64);
    let origins: Vec<[f64; 2]> = rows.iter().map(|r| r.4.chunk_origin(r.2)).collect();
    t.push("world", Array::from_rows(&origins, &[2]));
    column!("size", |_, _, _, _, t| t.chunk_size);
    column!("dirty", |_, _, _, c, _| c.dirty()[0]);
    column!("built", |_, _, _, c, _| c.is_built());
    column!("lod", |_, _, _, c, _| LOD_RESOLUTIONS
        .iter()
        .position(|r| *r == c.res)
        .unwrap_or(0) as i8);
    column!("target_res", |_, _, _, c, _| c.waiting().1 as i32);
    column!("stable", |_, _, _, c, _| c.waiting().2 as i32);
    column!("grid_res", |_, _, _, c, _| c.res as i32);
    column!("min_y", |_, _, _, c, _| c.low);
    column!("max_y", |_, _, _, c, _| c.high);
    column!("grass_dirty", |_, _, _, c, _| c.dirty()[1]);
    column!("terrain", |i, _, _, _, _| i as i32);
    Some(t)
}

/// `GravityVolumes`: one row per volume.
fn gravity_volumes(world: &World, s: &PlaySession) -> Option<(Table, GravityInfo)> {
    use fio_physics::gravity_volumes::Phase;
    let g = &s.gameplay.state.gravity;
    let v = &g.volumes;
    if v.is_empty() {
        return None;
    }
    let mut t = Table {
        label: "GravityVolumes",
        count: v.len(),
        ..Default::default()
    };
    t.ids = v
        .iter()
        .map(|vol| {
            let r = world.brushes.row(vol.brush)?;
            let id = &world.brushes.ids[r];
            (!id.is_empty()).then(|| id.to_string())
        })
        .collect();
    let f3 = |f: &dyn Fn(&fio_physics::gravity_volumes::Volume) -> [f64; 3]| {
        Array::from_rows(&v.iter().map(f).collect::<Vec<_>>(), &[3])
    };
    t.push("lo", f3(&|x| x.lo));
    t.push("hi", f3(&|x| x.hi));
    t.push("down", f3(&|x| x.down));
    t.push("target_down", f3(&|x| x.target_down()));
    t.push(
        "enabled",
        Array::from_slice(&v.iter().map(|x| x.enabled).collect::<Vec<_>>()),
    );
    t.push(
        "strength",
        Array::from_slice(&v.iter().map(|x| x.strength).collect::<Vec<_>>()),
    );
    t.push(
        "scale",
        Array::from_slice(&v.iter().map(|x| x.scale).collect::<Vec<_>>()),
    );
    t.push(
        "blend_time",
        Array::from_slice(&v.iter().map(|x| x.blend_time).collect::<Vec<_>>()),
    );
    t.push(
        "reorient",
        Array::from_slice(&v.iter().map(|x| x.reorient).collect::<Vec<_>>()),
    );
    t.push(
        "affects",
        Array::from_slice(&v.iter().map(|x| x.affects as i8).collect::<Vec<_>>()),
    );
    let phase = |x: &fio_physics::gravity_volumes::Volume| -> i8 {
        match x.phase() {
            None => 0,
            Some(Phase::Out) => 1,
            Some(Phase::In) => 2,
            Some(Phase::Ramp) => 3,
        }
    };
    t.push(
        "phase",
        Array::from_slice(&v.iter().map(phase).collect::<Vec<_>>()),
    );
    t.push(
        "size",
        Array::from_slice(&v.iter().map(|x| x.size).collect::<Vec<_>>()),
    );
    let info = GravityInfo {
        names: v.iter().map(|x| x.name.clone()).collect(),
        active: g.active,
        version: g.version,
        changed: g.changed.len(),
    };
    Some((t, info))
}

/// `PortalSight`: the open pairs as monsters see through them, and how many
/// monsters aim through each.
fn portal_sight(
    world: &World,
    s: &PlaySession,
    monsters: Option<&Table>,
) -> Option<(Table, PortalInfo)> {
    let p = &s.portals;
    if p.rows.is_empty() {
        return None;
    }
    let pairs: Vec<_> = p.open_pairs().collect();
    let count = pairs.len();
    let mut via = vec![0i32; count];
    if let Some(col) = monsters.and_then(|m| m.field("portal_via").map(|a| (a, m.count))) {
        let (a, n) = col;
        for i in 0..n.min(a.len()) {
            let k = a.get_i64(i);
            if k >= 0 && (k as usize) < count {
                via[k as usize] += 1;
            }
        }
    }
    let mut t = Table {
        label: "PortalSight",
        count,
        ..Default::default()
    };
    t.ids = pairs
        .iter()
        .map(|(a, _)| thing_id(world, a.handle))
        .collect();
    if count > 0 {
        let basis = |b: &[[f64; 3]; 3]| -> [f64; 9] {
            [
                b[0][0], b[0][1], b[0][2], b[1][0], b[1][1], b[1][2], b[2][0], b[2][1], b[2][2],
            ]
        };
        t.push(
            "a_pos",
            Array::from_rows(&pairs.iter().map(|(a, _)| a.pos).collect::<Vec<_>>(), &[3]),
        );
        t.push(
            "b_pos",
            Array::from_rows(&pairs.iter().map(|(_, b)| b.pos).collect::<Vec<_>>(), &[3]),
        );
        t.push(
            "a_basis",
            Array::from_rows(
                &pairs
                    .iter()
                    .map(|(a, _)| basis(&a.basis))
                    .collect::<Vec<_>>(),
                &[3, 3],
            ),
        );
        t.push(
            "b_basis",
            Array::from_rows(
                &pairs
                    .iter()
                    .map(|(_, b)| basis(&b.basis))
                    .collect::<Vec<_>>(),
                &[3, 3],
            ),
        );
        t.push(
            "half_w",
            Array::from_slice(&pairs.iter().map(|(a, _)| a.width * 0.5).collect::<Vec<_>>()),
        );
        t.push(
            "half_h",
            Array::from_slice(
                &pairs
                    .iter()
                    .map(|(a, _)| a.height * 0.5)
                    .collect::<Vec<_>>(),
            ),
        );
    } else {
        t.push("a_pos", Array::zeros(Dtype::F64, vec![0, 3]));
    }
    t.push("monsters_via", Array::from_slice(&via));
    let listing = p
        .rows
        .iter()
        .map(|r| {
            let partner = r.target.map(|i| &p.rows[i as usize]);
            let open = r.active && partner.is_some_and(|q| q.active);
            (
                thing_name(world, r.handle),
                partner.map_or_else(|| "-".to_string(), |q| thing_name(world, q.handle)),
                r.active,
                open,
            )
        })
        .collect();
    let info = PortalInfo {
        listing,
        pairs: pairs
            .iter()
            .map(|(a, b)| (thing_name(world, a.handle), thing_name(world, b.handle)))
            .collect(),
    };
    Some((t, info))
}

/// Python's MonsterTable with no rows (Edit: the AI exists, nothing in it).
fn empty_monster_table(world: &World) -> Table {
    monster_table(world, &fio_ai::table::MonsterTable::new())
}

impl Snapshot {
    /// `refresh()`: copy the tables of the published `frame` (from `world`,
    /// the world the editor shows) and of the Play `session`, if any.
    pub fn capture(world: &World, session: Option<&PlaySession>, frame: &Frame) -> Snapshot {
        let mut snap = Snapshot {
            is_play_mode: session.is_some(),
            timestamp: session.map_or(0.0, |s| s.clock),
            selected: Err("NO SELECTION"),
            tables: Vec::new(),
            monster: None,
            portals: None,
            gravity: None,
            soma: None,
        };
        snap.tables.push(render_table(world, frame));
        snap.tables.push(entity_table(world, frame));
        let monsters = match session {
            Some(s) => {
                let m = &s.monsters.ai.table;
                snap.monster = Some(MonsterInfo {
                    path: m.path.clone(),
                    rows_read: m.rows_read,
                    rays_cast: m.rays_cast,
                    python_rows: m.python_rows,
                    team_names: m.team_names.clone(),
                });
                monster_table(world, m)
            }
            None => {
                snap.monster = Some(MonsterInfo {
                    path: "not run".into(),
                    ..Default::default()
                });
                empty_monster_table(world)
            }
        };
        snap.tables.push(monsters);
        if let Some(s) = session {
            if let Some((t, info)) = soma_rows(world, s) {
                snap.tables.push(t);
                snap.soma = Some(info);
            }
            if let Some((t, info)) = gravity_volumes(world, s) {
                snap.tables.push(t);
                snap.gravity = Some(info);
            }
            let m = snap
                .tables
                .iter()
                .find(|t| t.label == "MonsterTable")
                .cloned();
            if let Some((t, info)) = portal_sight(world, s, m.as_ref()) {
                snap.tables.push(t);
                snap.portals = Some(info);
            }
        }
        snap
    }

    /// Follow `selected`: its authored id, or why there is none.
    pub fn select(&mut self, selected: Result<String, &'static str>) {
        self.selected = selected;
    }

    pub fn table(&self, label: &str) -> Option<&Table> {
        self.tables.iter().find(|t| t.label == label)
    }

    /// `_followed_rows`: `{label: row}` of the selection's id.
    pub fn followed_rows(&self) -> Result<(String, Vec<(&'static str, usize)>), &'static str> {
        let id = self.selected.clone()?;
        let rows = self
            .tables
            .iter()
            .filter_map(|t| t.slot_of(&id).map(|r| (t.label, r)))
            .collect();
        Ok((id, rows))
    }

    /// `_follow_chain` (without the key / run links: Rust has no key
    /// microscope).
    pub fn follow_chain(&self) -> String {
        let (id, rows) = match self.followed_rows() {
            Ok(v) => v,
            Err(why) => return why.to_string(),
        };
        let get = |l: &str| rows.iter().find(|(n, _)| *n == l).map(|(_, r)| *r);
        let (r, e, m) = (get("RenderTable"), get("EntityTable"), get("MonsterTable"));
        let mut chain = vec![format!("FOLLOW id={id}")];
        if r.is_none() && e.is_none() && m.is_none() {
            chain.push("ID NOT PRESENT IN RENDERTABLE, ENTITYTABLE OR MONSTERTABLE".into());
            return chain.join(" -> ");
        }
        if let Some(r) = r {
            chain.push(format!("render-row={r}"));
        }
        if let Some(e) = e {
            chain.push(format!("entity-row={e}"));
            if let Some(k) = self
                .table("EntityTable")
                .and_then(|t| t.field("sprite_key_id"))
            {
                let key = k.get_i64(e);
                if key >= 0 {
                    chain.push(format!("sprite-key={key}"));
                }
            }
        }
        if let (Some(m), Some(t)) = (m, self.table("MonsterTable")) {
            if let Some(mode) = t.field("mode") {
                let mode = mode.get_i64(m) as usize;
                let name = MODE_NAMES
                    .get(mode)
                    .map_or_else(|| mode.to_string(), |s| s.to_string());
                chain.push(format!("monster-row={m} mode={name}"));
            }
            if let Some(target) = t.field("target") {
                let target = target.get_i64(m);
                if target == fio_ai::table::TARGET_PLAYER as i64 {
                    chain.push("target=player".into());
                } else if target >= 0 {
                    chain.push(format!("target=monster-row {target}"));
                }
            }
        }
        chain.join(" -> ")
    }

    /// `_selection_dump`: the followed object's every column.
    pub fn selection_dump(&self) -> String {
        let (id, rows) = match self.followed_rows() {
            Ok(v) => v,
            Err(why) => return format!("SELECTION\n\n{why}"),
        };
        let mut lines = vec![format!("SELECTION  id={id}"), String::new()];
        if rows.is_empty() {
            lines.push("ID NOT PRESENT IN ANY COPIED TABLE".into());
        }
        for (label, row) in rows {
            lines.push(format!("{label}  row {row}"));
            if let Some(t) = self.table(label) {
                for (name, a) in &t.fields {
                    if a.shape.is_empty() || row >= a.rows() {
                        continue;
                    }
                    let w = a.row_len();
                    let cells: Vec<String> =
                        (row * w..row * w + w).map(|i| fmt_cell(a, i)).collect();
                    lines.push(format!("  {name:<28} {}", cells.join(" ")));
                }
            }
            lines.push(String::new());
        }
        lines.join("\n")
    }

    /// `_update_memory`'s text.
    pub fn memory_text(&self) -> String {
        let mut lines = vec![
            "DENSE MEMORY MAP".to_string(),
            String::new(),
            "TABLE / FIELD                         SHAPE                 DTYPE       BYTES"
                .to_string(),
        ];
        for t in &self.tables {
            lines.push(String::new());
            lines.push(t.label.to_string());
            for (name, a) in &t.fields {
                let shown = py_shape(&live_shape(a, t.count));
                lines.push(format!(
                    "  {name:<30} {shown:<20} {:<10} {:>10}",
                    a.dtype.name(),
                    commas(a.nbytes() as u64)
                ));
            }
        }
        lines.join("\n")
    }

    /// The PIPELINE dashboard's text (Python's sections, with Rust's own
    /// lines after them).
    pub fn pipeline_text(&self, extras: &Extras) -> String {
        let mut s = String::from("PIPELINE / PUBLISHED STATE\n\n");
        let mut total = 0;
        for label in ["RenderTable", "EntityTable"] {
            if let Some(t) = self.table(label) {
                let b = t.dense_bytes();
                total += b;
                s += &format!(
                    "{label:<13} rows={}  capacity={}  dense bytes={}\n",
                    commas(t.count as u64),
                    commas(capacity(t) as u64),
                    commas(b as u64)
                );
            }
        }
        s += &format!(
            "TOTAL NUMERICAL STORAGE (columns)  {} bytes ({:.2} MiB)\n\n",
            commas(total as u64),
            total as f64 / 1024.0 / 1024.0
        );
        s += "TIMINGS (measured, CPU)\n";
        s += &format!("  renderer                     {}\n", extras.renderer);
        for (k, v) in &extras.timings {
            s += &format!("  {k:<28} {v:8.3} ms\n");
        }
        s += &format!(
            "  draw calls {}   visible triangles {}\n\n",
            extras.draw_calls.map_or("-".into(), commas),
            extras.visible_triangles.map_or("-".into(), commas)
        );
        s += &self.monster_lines();
        s += &self.portal_lines();
        s += &self.gravity_lines();
        s += &self.soma_lines();
        s += &self.terrain_lines();
        if !extras.pipeline_lines.is_empty() {
            s += "RUST (GPU pools, work counters)\n";
            for l in &extras.pipeline_lines {
                s += &format!("  {l}\n");
            }
        }
        s
    }

    fn monster_lines(&self) -> String {
        let (Some(m), Some(t)) = (&self.monster, self.table("MonsterTable")) else {
            return "MONSTER AI\n  (no MonsterTable)\n\n".into();
        };
        if !self.is_play_mode {
            return "MONSTER AI\n  (no MonsterTable — not in play mode)\n\n".into();
        }
        let n = t.count;
        let mut lines = vec![
            "MONSTER AI (MonsterTable)".to_string(),
            format!(
                "  pass                 {}",
                if m.path.is_empty() {
                    "not run"
                } else {
                    &m.path
                }
            ),
            format!(
                "  rows={}  capacity={}  dense bytes={}  rows read last tick={}",
                commas(n as u64),
                commas(capacity(t) as u64),
                commas(t.dense_bytes() as u64),
                commas(m.rows_read as u64)
            ),
        ];
        if n > 0 {
            if let Some(mode) = t.field("mode") {
                let mut counts = [0usize; 7];
                for i in 0..n {
                    let k = mode.get_i64(i) as usize;
                    if k < counts.len() {
                        counts[k] += 1;
                    }
                }
                let parts: Vec<String> = MODE_NAMES
                    .iter()
                    .zip(counts)
                    .filter(|(_, c)| *c > 0)
                    .map(|(name, c)| format!("{name} {}", commas(c as u64)))
                    .collect();
                lines.push(format!("  modes  {}", parts.join("  ")));
            }
            let fired = t
                .field("fired")
                .map_or(0, |a| (0..n).filter(|&i| a.get_i64(i) != 0).count());
            let teams = if m.team_names.is_empty() {
                "(none)".to_string()
            } else {
                m.team_names.join(", ")
            };
            lines.push(format!(
                "  line-of-sight rays {}   shots fired {}   rows through Python {}   teams {teams}",
                commas(m.rays_cast as u64),
                commas(fired as u64),
                commas(m.python_rows as u64)
            ));
        }
        lines.join("\n") + "\n\n"
    }

    fn portal_lines(&self) -> String {
        let Some(info) = &self.portals else {
            return "PORTALS\n  (no portals on this map)\n\n".into();
        };
        let state: Vec<String> = info
            .listing
            .iter()
            .map(|(a, b, act, open)| {
                format!(
                    "{a}->{b} {}",
                    if *open {
                        "OPEN"
                    } else if *act {
                        "on"
                    } else {
                        "off"
                    }
                )
            })
            .collect();
        let mut lines = vec![
            "PORTALS (PortalSight)".to_string(),
            format!(
                "  portals     {}   {}",
                commas(info.listing.len() as u64),
                state.join("  ")
            ),
            format!(
                "  sight table {} open pair(s) monsters can see, shoot and walk through{}",
                commas(info.pairs.len() as u64),
                if info.pairs.is_empty() {
                    "   (none open: monsters see straight only)"
                } else {
                    ""
                }
            ),
        ];
        lines.push(String::new());
        lines.join("\n") + "\n"
    }

    fn gravity_lines(&self) -> String {
        let (Some(info), Some(t)) = (&self.gravity, self.table("GravityVolumes")) else {
            return "GRAVITY VOLUMES\n  (none on this map — no cost)\n\n".into();
        };
        let n = t.count;
        let count = |name: &str, f: &dyn Fn(usize) -> bool| {
            t.field(name)
                .map_or(0, |_| (0..n).filter(|&i| f(i)).count())
        };
        let en = t.field("enabled").cloned();
        let st = t.field("strength").cloned();
        let ph = t.field("phase").cloned();
        let enabled = count("enabled", &|i| {
            en.as_ref().is_some_and(|a| a.get_i64(i) != 0)
        });
        let zero = count("strength", &|i| {
            en.as_ref().is_some_and(|a| a.get_i64(i) != 0)
                && st.as_ref().is_some_and(|a| a.get_f64(i) == 0.0)
        });
        let blending = count("phase", &|i| ph.as_ref().is_some_and(|a| a.get_i64(i) > 0));
        format!(
            "GRAVITY VOLUMES\n  volumes     {}   enabled {}   zero-g {}   blending {}   version {}   changed this tick {}   active {}\n\n",
            commas(n as u64),
            commas(enabled as u64),
            commas(zero as u64),
            commas(blending as u64),
            commas(info.version),
            commas(info.changed as u64),
            info.active
        )
    }

    /// `_terrain_lines`, of what the copy holds.
    fn terrain_lines(&self) -> String {
        let Some(t) = self.table("TerrainTable") else {
            return "TERRAIN\n  (no terrain on this map \u{2014} terrain_table is None)\n\n".into();
        };
        let count = |name: &str| {
            t.field(name)
                .map_or(0, |a| a.data.iter().filter(|b| **b != 0).count())
        };
        let mut lod = String::new();
        for (res, n) in terrain_details(t) {
            let sep = if lod.is_empty() { "" } else { ", " };
            lod += &format!("{sep}{res}x{res}: {}", commas(n as u64));
        }
        format!(
            "TERRAIN (TerrainTable)\n  residency   resident {}   built {}   dirty {}   grass due {}\n  \
             LOD grids   {}\n  memory      CPU table {} bytes\n\n",
            commas(t.count as u64),
            commas(count("built") as u64),
            commas(count("dirty") as u64),
            commas(count("grass_dirty") as u64),
            if lod.is_empty() { "none built" } else { &lod },
            commas(t.dense_bytes() as u64),
        )
    }

    fn soma_lines(&self) -> String {
        let Some(info) = &self.soma else {
            return "SOMA (physics)\n  (no physics bodies)\n\n".into();
        };
        format!(
            "SOMA (physics rows)\n  bodies {}   awake {}   physics steps {}\n\n",
            commas(info.bodies as u64),
            commas(info.awake as u64),
            commas(info.steps)
        )
    }
}

/// How many chunks are built at each detail.
fn terrain_details(t: &Table) -> std::collections::BTreeMap<i32, usize> {
    let mut out = std::collections::BTreeMap::new();
    if let Some(a) = t.field("grid_res") {
        for b in a.data.chunks_exact(4) {
            let res = i32::from_le_bytes([b[0], b[1], b[2], b[3]]);
            if res > 0 {
                *out.entry(res).or_insert(0) += 1;
            }
        }
    }
    out
}

/// The allocated rows of a table (its columns' first dimension).
fn capacity(t: &Table) -> usize {
    t.fields.first().map_or(t.count, |(_, a)| a.rows())
}

/// `value[:count].shape`.
fn live_shape(a: &Array, count: usize) -> Vec<usize> {
    let mut s = a.shape.clone();
    if let Some(first) = s.first_mut() {
        *first = (*first).min(count);
    }
    s
}

/// `str(tuple)`.
fn py_shape(s: &[usize]) -> String {
    match s.len() {
        0 => "()".into(),
        1 => format!("({},)", s[0]),
        _ => format!(
            "({})",
            s.iter()
                .map(|d| d.to_string())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

/// `f"{n:,}"`.
pub fn commas(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// `_fmt`: an integer as is, a float as `{:.5g}`, a bool as 0/1.
pub fn fmt_cell(a: &Array, i: usize) -> String {
    if a.dtype.is_float() {
        g5(a.get_f64(i))
    } else if a.dtype == Dtype::Bool {
        (a.get_i64(i) != 0).then_some("1").unwrap_or("0").into()
    } else {
        a.get_i64(i).to_string()
    }
}

/// `f"{x:.5g}"`.
pub fn g5(x: f64) -> String {
    if x.is_nan() {
        return "nan".into();
    }
    if x.is_infinite() {
        return if x > 0.0 { "inf" } else { "-inf" }.into();
    }
    if x == 0.0 {
        return if x.is_sign_negative() { "-0" } else { "0" }.into();
    }
    let e = format!("{x:.4e}");
    let (mant, exp) = e.split_once('e').unwrap();
    let exp: i32 = exp.parse().unwrap();
    let strip = |s: &str| -> String {
        if s.contains('.') {
            s.trim_end_matches('0').trim_end_matches('.').to_string()
        } else {
            s.to_string()
        }
    };
    if (-4..5).contains(&exp) {
        let decimals = (4 - exp).max(0) as usize;
        strip(&format!("{x:.decimals$}"))
    } else {
        format!(
            "{}e{}{:02}",
            strip(mant),
            if exp < 0 { '-' } else { '+' },
            exp.abs()
        )
    }
}

fn obj(entries: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in entries {
        m.insert(k, v);
    }
    Value::Object(m)
}

fn int(n: usize) -> Value {
    Value::Int(n as i64)
}

fn strs(v: &[String]) -> Value {
    Value::Array(v.iter().map(|s| Value::Str(s.clone())).collect())
}

fn json(v: &Value) -> String {
    fio_json::dumps(
        v,
        &fio_json::DumpOptions {
            indent: Some(2),
            sort_keys: true,
            ..Default::default()
        },
    )
}

/// A figure of the renderer's: null while it is not known.
fn known(figure: Option<u64>) -> Value {
    figure.map_or(Value::Null, |n| Value::Int(n as i64))
}

/// `pipeline.json`.
pub fn pipeline_json(snap: &Snapshot, extras: &Extras) -> Value {
    let unix = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64());
    let r = snap.table("RenderTable");
    let e = snap.table("EntityTable");
    let mut timings = Map::new();
    for (k, v) in &extras.timings {
        timings.insert(k.as_str(), Value::Float(*v));
    }
    timings.insert("render_rows_read", int(0));
    timings.insert("entity_rows_read", int(0));
    let mut entries = vec![
        ("format", Value::Str(FORMAT.into())),
        ("producer", Value::Str("fio-rs".into())),
        ("export_time_unix", Value::Float(unix)),
        ("snapshot_timestamp", Value::Float(snap.timestamp)),
        ("frame_age_ms", Value::Float(0.0)),
        ("timings_ms", Value::Object(timings)),
        ("is_play_mode", Value::Bool(snap.is_play_mode)),
        ("renderer", Value::Str(extras.renderer.clone())),
        ("render_rows", int(r.map_or(0, |t| t.count))),
        ("render_capacity", int(r.map_or(0, capacity))),
        ("entity_rows", int(e.map_or(0, |t| t.count))),
        ("entity_capacity", int(e.map_or(0, capacity))),
        ("render_draw_calls", known(extras.draw_calls)),
        ("batched_draws", int(0)),
        // (Among the draw calls.)
        ("shadow_draw_calls", Value::Null),
        ("visible_triangles", known(extras.visible_triangles)),
        ("render_dense_bytes", int(r.map_or(0, Table::dense_bytes))),
        ("entity_dense_bytes", int(e.map_or(0, Table::dense_bytes))),
    ];
    match snap.table("TerrainTable") {
        Some(t) => {
            let triangles: usize = terrain_details(t)
                .iter()
                .map(|(r, n)| 2 * (r * r) as usize * n)
                .sum();
            entries.extend([
                ("terrain_resident", int(t.count)),
                ("terrain_rows_allocated", int(t.count)),
                ("terrain_capacity", int(capacity(t))),
                ("terrain_built_triangles", int(triangles)),
                ("terrain_dense_bytes", int(t.dense_bytes())),
            ]);
        }
        None => entries.push(("terrain_table", Value::Null)),
    }
    if let (Some(m), Some(t)) = (&snap.monster, snap.table("MonsterTable")) {
        entries.extend([
            ("monster_pass", Value::Str(m.path.clone())),
            ("monster_rows", int(t.count)),
            ("monster_capacity", int(capacity(t))),
            ("monster_mode_names", strs(&MODE_NAMES.map(String::from))),
            ("monster_rays_cast", int(m.rays_cast)),
            ("monster_python_rows", int(m.python_rows)),
            ("monster_phase_ms", Value::Object(Map::new())),
            ("monster_team_names", strs(&m.team_names)),
            ("monster_dense_bytes", int(t.dense_bytes())),
        ]);
    }
    obj(entries)
}

/// `memory.json`.
pub fn memory_json(snap: &Snapshot) -> Value {
    let mut tables = Map::new();
    for t in &snap.tables {
        let mut fields = Map::new();
        for (name, a) in &t.fields {
            let dims = |s: &[usize]| Value::Array(s.iter().map(|&d| int(d)).collect());
            fields.insert(
                name.as_str(),
                obj(vec![
                    ("shape", dims(&a.shape)),
                    ("live_shape", dims(&live_shape(a, t.count))),
                    ("dtype", Value::Str(a.dtype.name().into())),
                    ("bytes", int(a.nbytes())),
                ]),
            );
        }
        tables.insert(
            t.label,
            obj(vec![
                ("count", int(t.count)),
                ("fields", Value::Object(fields)),
            ]),
        );
    }
    obj(vec![("tables", Value::Object(tables))])
}

/// `row_ids.json`: `{label: [id or null per live row]}`.
pub fn row_ids_json(snap: &Snapshot) -> Value {
    let mut m = Map::new();
    for t in &snap.tables {
        let ids = (0..t.count)
            .map(|r| {
                t.ids
                    .get(r)
                    .cloned()
                    .flatten()
                    .map_or(Value::Null, Value::Str)
            })
            .collect();
        m.insert(t.label, Value::Array(ids));
    }
    Value::Object(m)
}

/// The manifest's `contents` (Python's list).
const CONTENTS: [&str; 16] = [
    "pipeline.json",
    "pipeline.txt",
    "RenderTable/*.npy",
    "EntityTable/*.npy",
    "MonsterTable/*.npy (play mode)",
    "TerrainTable/*.npy (maps with terrain)",
    "SomaRows/*.npy (physics bodies)",
    "GravityVolumes/*.npy (maps with gravity volumes)",
    "PortalSight/*.npy (open portal pairs)",
    "visible_brush_slots.npy",
    "KeyMicroscope/*.npy",
    "key_microscope.json",
    "key_microscope.txt",
    "memory.json",
    "memory.txt",
    "follow_selection.txt",
];

/// `export_snapshot`'s archive, in memory.
pub fn export_zip(snap: &Snapshot, extras: &Extras) -> Result<Vec<u8>, String> {
    let mut contents = strs(&CONTENTS.map(String::from));
    if let Value::Array(a) = &mut contents {
        a.push(Value::Str("row_ids.json".into()));
    }
    let manifest = obj(vec![
        ("format", Value::Str(FORMAT.into())),
        ("producer", Value::Str("fio-rs".into())),
        ("contents", contents),
        (
            "note",
            Value::Str(
                "Rust exports the Render and Entity tables at their live row count (no spare \
                 capacity); other tables at their allocated capacity. live_shape/count in \
                 memory.json identify the populated portion. Tables and columns Rust does not \
                 have are absent; see fio-rs/diff/DEBUG_TABLES.md."
                    .into(),
            ),
        ),
    ]);
    let key_manifest = obj(vec![
        (
            "logical_layout",
            Value::Array(vec![
                obj(vec![
                    ("name", Value::Str("texture".into())),
                    ("bits", Value::Int(32)),
                ]),
                obj(vec![
                    ("name", Value::Str("face".into())),
                    ("bits", Value::Int(3)),
                ]),
            ]),
        ),
        (
            "key_meaning",
            Value::Str(
                "Absent in Rust: brush draws are batched per texture on the GPU; no per-brush \
                 texture-name ids or logical keys are kept."
                    .into(),
            ),
        ),
        ("arrays", Value::Array(Vec::new())),
    ]);
    let mut w = ZipWriter::new(Vec::new());
    let e = |e: fio_format::zip::ZipError| format!("{e:?}");
    w.add("manifest.json", json(&manifest).as_bytes(), DEFLATED)
        .map_err(e)?;
    w.add(
        "pipeline.json",
        json(&pipeline_json(snap, extras)).as_bytes(),
        DEFLATED,
    )
    .map_err(e)?;
    w.add(
        "pipeline.txt",
        snap.pipeline_text(extras).as_bytes(),
        DEFLATED,
    )
    .map_err(e)?;
    w.add("memory.json", json(&memory_json(snap)).as_bytes(), DEFLATED)
        .map_err(e)?;
    w.add("memory.txt", snap.memory_text().as_bytes(), DEFLATED)
        .map_err(e)?;
    w.add(
        "key_microscope.json",
        json(&key_manifest).as_bytes(),
        DEFLATED,
    )
    .map_err(e)?;
    w.add(
        "key_microscope.txt",
        b"NO VISIBLE RENDERTABLE SLOTS (not kept by Rust)",
        DEFLATED,
    )
    .map_err(e)?;
    w.add(
        "follow_selection.txt",
        format!("FOLLOW SELECTION\n\n{}", snap.follow_chain()).as_bytes(),
        DEFLATED,
    )
    .map_err(e)?;
    w.add(
        "row_ids.json",
        json(&row_ids_json(snap)).as_bytes(),
        DEFLATED,
    )
    .map_err(e)?;
    for t in &snap.tables {
        for (name, a) in &t.fields {
            w.add(&format!("{}/{name}.npy", t.label), &a.to_npy(), DEFLATED)
                .map_err(e)?;
        }
    }
    w.finish().map_err(e)
}

/// A headless run: `world` as loaded, Play entered when `ticks > 0` and run
/// for `ticks` ticks of `tools/trace_play.py`'s scripted input (the order of
/// `tests/helpers/session.py::step`: the tick, the publication, the monster
/// AI every other tick), then the snapshot of the frame published last.
/// `Stop` is not run: the snapshot is of the session as it stands.
pub fn scripted(world: &mut World, ticks: u64) -> (Snapshot, Option<PlaySession>) {
    let mut frame = Frame::default();
    if ticks == 0 {
        let edit = crate::streaming::edit_view(world);
        let shown = edit.as_ref().unwrap_or(world);
        PlaySession::publish(shown, None, &mut frame);
        return (Snapshot::capture(shown, None, &frame), None);
    }
    {
        let edit = crate::streaming::edit_view(world);
        PlaySession::publish(edit.as_ref().unwrap_or(world), None, &mut frame);
    }
    let Some(mut s) = PlaySession::start(world) else {
        PlaySession::publish(world, None, &mut frame);
        return (Snapshot::capture(world, None, &frame), None);
    };
    for t in 1..=ticks {
        s.step(world, &crate::input::TickInput::trace_play(t));
        PlaySession::publish(world, Some(&s), &mut frame);
        s.step_monster_ai(world);
    }
    let snap = Snapshot::capture(world, Some(&s), &frame);
    (snap, Some(s))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_number_formats() {
        assert_eq!(commas(1234567), "1,234,567");
        assert_eq!(commas(12), "12");
        assert_eq!(g5(1.0), "1");
        assert_eq!(g5(0.1), "0.1");
        assert_eq!(g5(123456.0), "1.2346e+05");
        assert_eq!(g5(-3.14159265), "-3.1416");
        assert_eq!(g5(0.0001234567), "0.00012346");
        assert_eq!(g5(1e-5), "1e-05");
    }
}
