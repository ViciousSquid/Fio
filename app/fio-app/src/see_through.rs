//! The brushes drawn by their own passes, seen through rather than
//! opaque: glass (`CLASS_GLASS`), water (`CLASS_WATER`) and fog volumes
//! (`CLASS_FOG`), with the
//! shader values Python's render table keeps for them
//! (`RenderTable._SPECIAL_COLUMNS`).
//!
//! Kept from the brush journal by a cursor of its own: only brushes it
//! names are looked at again, and [`SeeThrough::version`] moves only when a
//! glass, water or fog brush came, went or changed. GPU-free.

use std::collections::BTreeMap;

use fio_geometry::{brush, kinds};
use fio_json::{Map, Value};
use fio_physics::inputs::{Following, Moved};
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::store::brush_flags as bf;
use fio_world::{Handle, World};

/// A vertex: position and normal.
pub type Vertex = [f32; 6];

/// One glass, water or fog brush.
#[derive(Clone, Debug, PartialEq)]
pub struct Pane {
    pub handle: Handle,
    /// Its faces' triangles, every face (Python draws the whole box).
    pub tris: Vec<Vertex>,
    /// The AABB centre (`RenderTable.center`), for the back-to-front sort.
    pub centre: [f64; 3],
    /// The AABB's size (`RenderTable.half * 2`): water's unit box spans it.
    pub size: [f64; 3],
    /// A convex-geometry brush (`CLASS_HAS_GEOMETRY`), its mesh wound
    /// counter-clockwise outward; else a box, which Python draws from its
    /// unit cube, wound clockwise outward: culling GL_BACK there leaves the
    /// box's far faces, seen from inside.
    pub convex: bool,
    /// Glass: `glass_color`. Water: `water_tint`. Fog: `fog_color`.
    pub colour: [f32; 3],
    /// Glass (`glass_params`): opacity, distortion, refraction index,
    /// roughness, Fresnel. Water (`water_params`): opacity, Fresnel, wave
    /// height, waves on, distortion, refraction index, roughness. Fog
    /// (`fog_params`): density, the distance it is opaque at (0: by density).
    pub params: [f32; 7],
    /// Water only.
    pub water: Water,
    /// Fog only: the volumetric look (`fog_volume::STYLE_KEY`).
    pub volumetric: bool,
}

/// What else the water pass reads of a water brush.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Water {
    /// `water_plane`: the surface alone, no walls.
    pub plane: bool,
    /// `water_wave_spread` (0..1).
    pub spread: f32,
    /// `water_high_quality(brush)`: depth-based colour, foam, caustics and
    /// reflections of the scene.
    pub high_quality: bool,
    /// `water_flow_velocity(brush)`: world units a second, (x, z).
    pub flow: [f32; 2],
    /// An emissive water brush (`RenderTable.is_emissive`): it glows.
    pub emissive: bool,
    /// The dancing light it casts (`water_caustics`).
    pub caustic: crate::water_caustics::Caustic,
    /// Play has turned it: its faces are drawn, not its unit box.
    pub turned: bool,
}

/// `constants._flag`: an authored on/off value (strings like `"false"`
/// or `"0"` are off).
pub fn flag(v: Option<&Value>, default: bool) -> bool {
    match v {
        None => default,
        Some(Value::Str(s)) => !matches!(
            s.trim().to_lowercase().as_str(),
            "0" | "false" | "no" | "off" | ""
        ),
        Some(v) => v.truthy(),
    }
}

/// `water_flow_velocity(brush)`.
pub fn water_flow(rec: &Map) -> [f32; 2] {
    let dir = match rec
        .get("water_flow")
        .and_then(Value::as_str)
        .map(|s| s.trim().to_uppercase())
    {
        Some(d) if d == "N" => [0.0, 1.0],
        Some(d) if d == "S" => [0.0, -1.0],
        Some(d) if d == "E" => [1.0, 0.0],
        Some(d) if d == "W" => [-1.0, 0.0],
        _ => return [0.0, 0.0],
    };
    let speed = match rec.get("water_flow_speed") {
        None => 40.0,
        Some(v) => match v {
            Value::Str(s) => s.trim().parse::<f64>().ok(),
            Value::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            v => v.as_f64(),
        }
        .map_or(40.0, |x| {
            if x.is_nan() {
                40.0
            } else {
                x.clamp(1.0, 256.0)
            }
        }),
    };
    [(dir[0] * speed) as f32, (dir[1] * speed) as f32]
}

#[derive(Default)]
pub struct SeeThrough {
    cursor: Option<Cursor>,
    pub glass: BTreeMap<u32, Pane>,
    pub water: BTreeMap<u32, Pane>,
    pub fog: BTreeMap<u32, Pane>,
    /// Moves when a pane came, went or changed, and each kind's own, by
    /// [`Kind`]: a glass door that moves is no news of the water.
    pub version: u64,
    pub versions: [u64; 3],
    /// The panes Play may move (a glass door, a water mover), as authored,
    /// with the centre their runtime transform carries them from.
    dynamic: BTreeMap<u32, (Kind, Pane, [f64; 3])>,
    /// The dynamic panes drawn away from where they were authored, and the
    /// transform each is drawn at.
    posed: BTreeMap<u32, fio_geometry::placement::Runtime>,
    /// Those of them made anew since the last [`SeeThrough::pose`], and how
    /// far that has followed what moves.
    due: Vec<u32>,
    moved: Following,
}

/// A runtime transform as Python's renderer applies it to a dynamic
/// brush's authored triangles (`model_matrices`: `centre + R (p - home)`,
/// normals turned by `R`).
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    home: [f64; 3],
    centre: [f64; 3],
    r: Option<fio_geometry::placement::Rot3>,
}

impl Pose {
    pub fn new(home: [f64; 3], rt: &fio_geometry::placement::Runtime) -> Self {
        let (_, mats) = fio_geometry::placement::rotation_matrices(&[[
            rt.axis[0], rt.axis[1], rt.axis[2], rt.angle,
        ]]);
        Pose {
            home,
            centre: rt.centre,
            r: mats.first().copied(),
        }
    }

    fn turn(&self, x: [f64; 3]) -> [f64; 3] {
        match &self.r {
            Some(m) => std::array::from_fn(|i| m[i][0] * x[0] + m[i][1] * x[1] + m[i][2] * x[2]),
            None => x,
        }
    }

    /// Its rows in the 3D view's tables.
    pub fn rows(&self) -> [crate::mesh_table::ObjectRow; crate::mesh_table::POSE_ROWS] {
        crate::mesh_table::pose_rows(self.home, self.centre, self.r)
    }

    /// Whether it turns anything.
    fn turns(&self) -> bool {
        let off = |m: &fio_geometry::placement::Rot3| {
            (0..3).any(|i| (0..3).any(|j| (m[i][j] - f64::from(u8::from(i == j))).abs() > 1.0e-6))
        };
        self.r.as_ref().is_some_and(off)
    }

    pub fn point64(&self, p: [f64; 3]) -> [f64; 3] {
        let d = self.turn([
            p[0] - self.home[0],
            p[1] - self.home[1],
            p[2] - self.home[2],
        ]);
        std::array::from_fn(|i| self.centre[i] + d[i])
    }

    /// A position (`v[0..3]`) and, when `normal`, a normal (`v[3..6]`).
    pub fn vertex(&self, v: &mut [f32], normal: bool) {
        let p = self.point64([v[0] as f64, v[1] as f64, v[2] as f64]);
        for i in 0..3 {
            v[i] = p[i] as f32;
        }
        if normal && self.r.is_some() {
            let n = self.turn([v[3] as f64, v[4] as f64, v[5] as f64]);
            for i in 0..3 {
                v[3 + i] = n[i] as f32;
            }
        }
    }
}

impl Pane {
    /// This pane (as authored) carried by `pose`.
    pub fn posed(&self, pose: &Pose) -> Pane {
        let mut p = self.clone();
        for v in &mut p.tris {
            pose.vertex(v, true);
        }
        p.centre = pose.point64(self.centre);
        p.water.turned = pose.turns();
        p
    }
}

/// `normalize_color`: 0..255 components (any above 1) scaled to 0..1, each
/// on its own; `default` unless a list of three or more.
pub fn normalize_color(v: Option<&Value>, default: [f32; 3]) -> [f32; 3] {
    match v.and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => [0, 1, 2].map(|i| {
            let c = a[i].as_f64().unwrap_or(0.0);
            (if c > 1.0 { c / 255.0 } else { c }) as f32
        }),
        _ => default,
    }
}

/// `render_table._num`: an authored number as a finite float, else
/// `default` (a numeric string parses, as `float()` does).
pub fn num(v: Option<&Value>, default: f64) -> f64 {
    let x = match v {
        Some(Value::Str(s)) => s.trim().parse::<f64>().ok(),
        Some(Value::Bool(b)) => Some(if *b { 1.0 } else { 0.0 }),
        Some(v) => v.as_f64(),
        None => None,
    };
    x.filter(|x| x.is_finite()).unwrap_or(default)
}

/// What the brush is drawn as here, if either.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Kind {
    Glass,
    Water,
    Fog,
}

/// `_brush_class_bits`' order: a gravity volume or a section is neither, water before
/// fog, fog before glass.
pub fn kind(rec: &Map) -> Option<Kind> {
    if kinds::is_gravity_volume(rec) || kinds::is_section(rec) {
        None
    } else if kinds::is_water_brush(rec) {
        Some(Kind::Water)
    } else if kinds::is_fog(rec) {
        Some(Kind::Fog)
    } else if rec.get("shader").and_then(Value::as_str) == Some("Glass") {
        Some(Kind::Glass)
    } else {
        None
    }
}

/// The pane `rec` draws, if it is glass, water or fog and shown.
pub fn pane(rec: &Map, flags: u16, handle: Handle) -> Option<(Kind, Pane)> {
    // (What is not there first: its record need not be read to know.)
    if flags & (bf::HIDDEN | bf::DISABLED) != 0 {
        return None;
    }
    let kind = kind(rec)?;
    let mut tris = Vec::new();
    let (mut lo, mut hi) = ([f64::MAX; 3], [f64::MIN; 3]);
    // Curved glass (Rust only): the curve's own surface with the normals it
    // is drawn with, so what is seen through it bends as the glass turns. A
    // curve is one sheet: it is given both its sides, and the pass's culling
    // shows the one towards the eye. Water and fog are volumes; a curve is
    // neither.
    let curve = brush::is_curve(rec);
    if curve && kind != Kind::Glass {
        return None;
    }
    let sheet = match curve {
        true => Some(fio_geometry::patch_mesh::mesh_of(rec)?),
        false => None,
    };
    if let Some(m) = &sheet {
        let at = fio_geometry::py::pos_of(rec);
        let corner = |i: u32, side: f64| {
            let (p, n) = (m.positions[i as usize] + at, m.normals[i as usize] * side);
            [p.x, p.y, p.z, n.x, n.y, n.z].map(|v| v as f32)
        };
        for [a, b, c] in m.triangles() {
            tris.extend([corner(a, 1.0), corner(b, 1.0), corner(c, 1.0)]);
            tris.extend([corner(c, -1.0), corner(b, -1.0), corner(a, -1.0)]);
        }
        for p in &m.positions {
            for (a, c) in (*p + at).to_array().into_iter().enumerate() {
                lo[a] = lo[a].min(c);
                hi[a] = hi[a].max(c);
            }
        }
    }
    let shape = match curve {
        true => None,
        false => Some(brush::get_shape(rec, &brush::Solve).filter(|s| s.is_valid())?),
    };
    for face in shape.iter().flat_map(|s| s.faces()) {
        let shape = shape.as_ref().expect("a face of it");
        if face.indices.len() < 3 {
            continue;
        }
        let n = [
            face.normal.x as f32,
            face.normal.y as f32,
            face.normal.z as f32,
        ];
        let p = |k: usize| {
            let v = shape.mesh.verts[face.indices[k] as usize];
            [v.x as f32, v.y as f32, v.z as f32, n[0], n[1], n[2]]
        };
        for t in 1..face.indices.len() - 1 {
            tris.extend([p(0), p(t), p(t + 1)]);
        }
    }
    for v in shape.iter().flat_map(|s| &s.mesh.verts) {
        for (a, c) in [v.x, v.y, v.z].into_iter().enumerate() {
            lo[a] = lo[a].min(c);
            hi[a] = hi[a].max(c);
        }
    }
    if tris.is_empty() {
        return None;
    }
    let centre = [0, 1, 2].map(|a| (lo[a] + hi[a]) * 0.5);
    let f = |k: &str, d: f64| num(rec.get(k), d) as f32;
    let (colour, params) = match kind {
        Kind::Glass => (
            normalize_color(rec.get("glass_color"), [0.7, 0.85, 0.95]),
            [
                f("glass_opacity", 0.3),
                f("glass_distortion", 0.5),
                f("glass_refraction", 1.5),
                f("glass_roughness", 0.0),
                f("glass_fresnel", 0.5),
                0.0,
                0.0,
            ],
        ),
        Kind::Water => (
            normalize_color(rec.get("water_tint"), [0.0, 0.4, 0.6]),
            [
                f("water_opacity", 0.5),
                num(
                    rec.get("water_fresnel").or(rec.get("water_reflectivity")),
                    0.65,
                ) as f32,
                f("water_wave_height", 0.5),
                if rec.get("water_wave_enabled").is_none_or(Value::truthy) {
                    1.0
                } else {
                    0.0
                },
                f("water_distortion", 0.5),
                f("water_refraction", 1.333),
                f("water_roughness", 0.0),
            ],
        ),
        Kind::Fog => (
            normalize_color(rec.get("fog_color"), [0.5, 0.6, 0.7]),
            [
                f("fog_density", 0.01),
                f(crate::fog_volume::DISTANCE_KEY, 0.0),
                0.0,
                0.0,
                0.0,
                0.0,
                0.0,
            ],
        ),
    };
    let convex = brush::brush_has_geometry(rec);
    let size = [0, 1, 2].map(|a| hi[a] - lo[a]);
    let water = match kind {
        Kind::Glass | Kind::Fog => Water::default(),
        Kind::Water => Water {
            plane: rec.get("water_plane").is_some_and(Value::truthy),
            spread: num(rec.get("water_wave_spread"), 1.0).clamp(0.0, 1.0) as f32,
            high_quality: flag(rec.get("water_high_quality"), true),
            flow: water_flow(rec),
            // `_emissive_light`: a light it gives (a positive intensity and
            // radius).
            emissive: rec.get("emissive").is_some_and(Value::truthy)
                && num(rec.get("emissive_intensity"), 1.0) > 0.0
                && num(rec.get("emissive_radius"), 256.0) > 0.0,
            caustic: crate::water_caustics::caustic_of(rec),
            turned: false,
        },
    };
    Some((
        kind,
        Pane {
            handle,
            tris,
            centre,
            size,
            convex,
            colour,
            params,
            water,
            volumetric: kind == Kind::Fog
                && rec
                    .get(crate::fog_volume::STYLE_KEY)
                    .and_then(Value::as_str)
                    == Some(crate::fog_volume::VOLUMETRIC),
        },
    ))
}

impl SeeThrough {
    /// Take the brushes the journal names since the last call (all of them
    /// the first time, or after the journal overflowed).
    pub fn sync(&mut self, world: &mut World) -> bool {
        let slots: Vec<u32> = match self.cursor {
            None => {
                self.cursor = Some(world.subscribe_brushes(ALL));
                self.glass.clear();
                self.water.clear();
                self.fog.clear();
                self.dynamic.clear();
                self.posed.clear();
                (0..world.brushes.len())
                    .map(|r| world.brushes.handle(r).slot)
                    .collect()
            }
            Some(c) => match world.drain_brushes(c) {
                Drained::Overflow => {
                    self.glass.clear();
                    self.water.clear();
                    self.fog.clear();
                    self.dynamic.clear();
                    self.posed.clear();
                    self.version += 1;
                    self.versions = self.versions.map(|v| v + 1);
                    (0..world.brushes.len())
                        .map(|r| world.brushes.handle(r).slot)
                        .collect()
                }
                Drained::Rows(rows) => rows.into_iter().map(|(s, _)| s).collect(),
            },
        };
        let mut changed = false;
        fio_prof::tally::rows(slots.len());
        for s in slots {
            let now = world.brushes.slot_row(s).and_then(|row| {
                pane(
                    &world.brushes.records[row],
                    world.brushes.flags[row],
                    world.brushes.handle(row),
                )
            });
            // A pane Play may move keeps its authored copy; it is drawn as
            // authored until the next `pose`.
            self.posed.remove(&s);
            let dynamic = world
                .brushes
                .slot_row(s)
                .filter(|&row| fio_geometry::placement::is_dynamic(&world.brushes.records[row]));
            match (dynamic, &now) {
                (Some(row), Some((k, p))) => {
                    let b = fio_geometry::placement::authored_box(
                        &world.brushes.records[row],
                        &brush::Solve,
                    );
                    self.dynamic.insert(s, (*k, p.clone(), [b[0], b[1], b[2]]));
                    self.due.push(s);
                }
                _ => {
                    self.dynamic.remove(&s);
                }
            }
            let of = |k: Kind| now.as_ref().filter(|n| n.0 == k).map(|n| n.1.clone());
            let (glass, water, fog) = (of(Kind::Glass), of(Kind::Water), of(Kind::Fog));
            for (kind, map, p) in [
                (Kind::Glass, &mut self.glass, glass),
                (Kind::Water, &mut self.water, water),
                (Kind::Fog, &mut self.fog, fog),
            ] {
                if map.get(&s) != p.as_ref() {
                    changed = true;
                    self.versions[kind as usize] += 1;
                    match p {
                        Some(p) => map.insert(s, p),
                        None => map.remove(&s),
                    };
                }
            }
        }
        if changed {
            self.version += 1;
        }
        changed
    }

    /// Draw the glass, water and fog Play moves where they are now (`runtime`:
    /// `None` while editing, which puts every pane back as authored), as
    /// [`crate::scene::Scene::sync_brush_poses`] does the opaque brushes.
    /// Returns whether a pane changed.
    pub fn pose(&mut self, world: &World, runtime: Option<&dyn fio_physics::MoverRuntime>) -> bool {
        let mut changed = false;
        let mut slots = std::mem::take(&mut self.due);
        match self.moved.look(runtime) {
            Moved::These(moved) => slots.extend(moved.iter().map(|h| h.slot)),
            Moved::Any => slots.extend(self.dynamic.keys()),
        }
        for slot in slots {
            let Some((kind, authored, home)) = self.dynamic.get(&slot) else {
                continue;
            };
            let h = authored.handle;
            let rt = runtime
                .filter(|_| world.brushes.row(h).is_some())
                .and_then(|r| r.runtime(h));
            let now = match rt {
                // At rest: as it was drawn last.
                Some(rt) if self.posed.get(&slot) == Some(&rt) => continue,
                Some(rt) => {
                    self.posed.insert(slot, rt);
                    authored.posed(&Pose::new(*home, &rt))
                }
                None => {
                    if self.posed.remove(&slot).is_none() {
                        continue;
                    }
                    authored.clone()
                }
            };
            let map = match kind {
                Kind::Glass => &mut self.glass,
                Kind::Water => &mut self.water,
                Kind::Fog => &mut self.fog,
            };
            if map.get(&slot) != Some(&now) {
                map.insert(slot, now);
                self.versions[*kind as usize] += 1;
                changed = true;
            }
        }
        if changed {
            self.version += 1;
        }
        changed
    }
}

/// `_sort_slots_by_distance`: `panes` back to front by their centres'
/// distance from `cam` across the ground (x, z), ties in slot order.
pub fn back_to_front<'a>(panes: impl Iterator<Item = &'a Pane>, cam: [f64; 3]) -> Vec<&'a Pane> {
    let mut v: Vec<(&Pane, f64)> = panes
        .map(|p| {
            let (dx, dz) = (p.centre[0] - cam[0], p.centre[2] - cam[2]);
            (p, dx * dx + dz * dz)
        })
        .collect();
    v.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    v.into_iter().map(|(p, _)| p).collect()
}
