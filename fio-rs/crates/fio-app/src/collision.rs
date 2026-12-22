//! Seeing and editing a model's collision: the property editor's Collision
//! rows (`property_editor._add_collision_preview_rows`,
//! `_refresh_collision_status`, `editor/collision_edit.describe`) and the
//! collision overlay's lines (`engine/overlay_geometry.collision_wireframes`,
//! drawn by the 3D view's collision pass and over the 2D views).
//!
//! GPU- and UI-free: the page and the views take what is computed here.

/// Collision wireframe colours (`overlay_geometry`): boxes yellow, meshes
/// cyan, a simplified mesh (`engine.collision_simplify`) green.
pub const AABB_COLOUR: [f32; 3] = [1.0, 1.0, 0.0];
pub const MESH_COLOUR: [f32; 3] = [0.0, 1.0, 1.0];
pub const SIMPLE_COLOUR: [f32; 3] = [0.2, 1.0, 0.3];

/// The Show box's tooltip (`_add_collision_preview_rows`).
pub const SHOW_TIP: &str = "Draw a selected model's collision in the 2D and 3D views, as Play would build it: green outlines \
     for Simplified pieces, the box for AABB, the triangles for Mesh. Changing the choice above redraws it.";

/// The Edit / Save / Discard buttons' tooltips, in that order.
pub const BUTTON_TIPS: [&str; 3] = [
    "Put this model's collision into the scene as clip brushes to edit like any brush (vertices, gizmo, undo); \
     Save writes the model's collision file",
    "Write the edited pieces to the model's collision file (every Prop showing this model uses it)",
    "Take the edited pieces out of the scene; nothing is written",
];

/// Where a model's simplified collision comes from
/// (`LogicCollision.simple_collision`'s source).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Source {
    /// Its collision file (`<model>.collision.json`).
    File,
    /// Generated (`collision_simplify.simplify`), usable.
    Generated,
    /// Generated, but it would bury a walkable surface.
    Unusable,
    /// No simpler shape, or no model to read.
    #[default]
    None,
}

impl Source {
    pub fn name(self) -> &'static str {
        match self {
            Source::File => "file",
            Source::Generated => "generated",
            Source::Unusable => "unusable",
            Source::None => "none",
        }
    }
}

/// `collision_edit.describe`: one line saying where a Simplified Prop's
/// collision comes from. `editing`: its pieces in the scene; `pieces`: the
/// candidate's piece count.
pub fn describe(editing: usize, source: Source, pieces: usize) -> String {
    if editing > 0 {
        return format!("Editing: {editing} piece(s) in the scene. Save or Discard when done.");
    }
    match source {
        Source::File => format!("From its collision file: {pieces} piece(s)."),
        Source::Generated => format!("Generated: {pieces} box(es)."),
        Source::Unusable => format!(
            "Generated {pieces} box(es), but they would bury a floor or step: it collides as its model's own shape until edited."
        ),
        Source::None => "No simpler shape: it collides as its model's own shape.".to_string(),
    }
}

/// What the Collision rows show for one Prop (`_refresh_collision_status`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Rows {
    /// `[Display] show_model_collision`.
    pub show: bool,
    /// The status line.
    pub status: String,
    /// It has a model (Edit is enabled).
    pub has_model: bool,
    /// Its pieces are in the scene (Edit reads "Select Pieces"; Save and
    /// Discard are enabled).
    pub editing: bool,
}

impl Rows {
    /// The rows for a Prop: `model` whether it shows a model
    /// (`model_path`), `shape` its `collision_shape` (default "mesh"),
    /// `editing` how many of its pieces are in the scene, `source` /
    /// `pieces` its simplified collision.
    pub fn of(show: bool, model: bool, shape: &str, editing: usize, source: Source, pieces: usize) -> Rows {
        let status = if !model {
            "No model: nothing to collide with.".to_string()
        } else if editing > 0 || shape.to_lowercase() == "simple" {
            describe(editing, source, pieces)
        } else {
            format!("Simplified would use: {}", describe(editing, source, pieces))
        };
        Rows { show, status, has_model: model, editing: model && editing > 0 }
    }

    /// The buttons: `(text, enabled)` of Edit (or "Select Pieces"), Save
    /// and Discard.
    pub fn buttons(&self) -> [(&'static str, bool); 3] {
        [
            (if self.editing { "Select Pieces" } else { "Edit" }, self.has_model),
            ("Save", self.editing),
            ("Discard", self.editing),
        ]
    }
}

/// What a Collision row asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// The Show box was ticked or cleared.
    Show(bool),
    /// Edit (or Select Pieces).
    Edit,
    Save,
    Discard,
}

/// The overlay's lines: GL_LINES vertex pairs, and runs of `(first vertex,
/// count, colour)` (`collision_wireframes`' `(vertices, runs)`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wire {
    pub lines: Vec<[f32; 3]>,
    pub runs: Vec<(u32, u32, [f32; 3])>,
}

impl Wire {
    pub fn is_empty(&self) -> bool {
        self.lines.is_empty()
    }

    /// The vertices of each segment with its colour.
    pub fn segments(&self) -> impl Iterator<Item = ([f32; 3], [f32; 3], [f32; 3])> + '_ {
        self.runs.iter().flat_map(move |&(first, count, colour)| {
            let run = &self.lines[first as usize..(first + count) as usize];
            run.chunks_exact(2).map(move |p| (p[0], p[1], colour))
        })
    }
}

/// What the views draw of collision: the selected models' while the
/// Properties' Show is on (`selected_collision_lines`: the 3D view and the
/// 2D views), and the console's overlay (`showcollision`: the 3D view).
/// `version` moves whenever either changed.
#[derive(Clone, Debug, Default)]
pub struct Overlay {
    pub show: Wire,
    pub vis: Wire,
    /// The editor's connection lines (`draw_connection_lines`), each two
    /// ends and a colour: the 3D view alone.
    links: Vec<[f32; 9]>,
    pub version: u64,
}

impl Overlay {
    /// Replace the lines; the version moves only if they changed.
    pub fn set(&mut self, show: Wire, vis: Wire) {
        if show != self.show || vis != self.vis {
            self.show = show;
            self.vis = vis;
            self.version += 1;
        }
    }

    pub fn set_links(&mut self, links: Vec<[f32; 9]>) {
        if links != self.links {
            self.links = links;
            self.version += 1;
        }
    }

    /// The 3D pass's instances: `a, b, colour` per segment.
    pub fn segments_3d(&self) -> Vec<[f32; 9]> {
        self.show
            .segments()
            .chain(self.vis.segments())
            .map(|(a, b, c)| [a[0], a[1], a[2], b[0], b[1], b[2], c[0], c[1], c[2]])
            .chain(self.links.iter().copied())
            .collect()
    }
}

/// `_BOX_EDGES`: a box's twelve edges as corner signs.
const BOX_EDGES: [[f64; 6]; 12] = [
    [-1., -1., -1., 1., -1., -1.],
    [1., -1., -1., 1., -1., 1.],
    [1., -1., 1., -1., -1., 1.],
    [-1., -1., 1., -1., -1., -1.],
    [-1., 1., -1., 1., 1., -1.],
    [1., 1., -1., 1., 1., 1.],
    [1., 1., 1., -1., 1., 1.],
    [-1., 1., 1., -1., 1., -1.],
    [-1., -1., -1., -1., 1., -1.],
    [1., -1., -1., 1., 1., -1.],
    [1., -1., 1., 1., 1., 1.],
    [-1., -1., 1., -1., 1., 1.],
];

/// A box's twelve edges (an AABB record's lines): `pos + sign * size / 2`
/// in double precision, rounded once to f32.
pub fn box_lines(pos: [f64; 3], size: [f64; 3]) -> Vec<[f32; 3]> {
    let half = size.map(|s| s / 2.0);
    let mut out = Vec::with_capacity(24);
    for e in BOX_EDGES {
        for k in 0..2 {
            out.push(std::array::from_fn(|i| (pos[i] + e[3 * k + i] * half[i]) as f32));
        }
    }
    out
}

/// Each triangle's three edges, 0-1, 1-2, 2-0 (a Mesh record's lines).
pub fn triangle_lines(corners: &[[[f32; 3]; 3]]) -> Vec<[f32; 3]> {
    let mut out = Vec::with_capacity(corners.len() * 6);
    for t in corners {
        out.extend([t[0], t[1], t[1], t[2], t[2], t[0]]);
    }
    out
}

/// One collision record the overlay draws (the collision runtime's
/// brush-shaped records, as far as `collision_wireframes` reads them).
#[derive(Clone, Debug, PartialEq)]
pub enum Record {
    /// `_collision_mode` 'aabb': a box.
    Aabb { pos: [f64; 3], size: [f64; 3] },
    /// 'mesh': triangles in world space, as f32 (`np.asarray(...,
    /// float32)`); `simple`: simplified pieces, drawn as their outlines.
    Mesh { corners: Vec<[[f32; 3]; 3]>, simple: bool },
}

/// One record's lines and colour (`collision_wireframes`' body); `None`
/// for a mesh with no triangles. `outline` gives a simplified mesh's
/// outline lines (`_outline_lines`).
pub fn record_lines(r: &Record, outline: impl Fn(&[[[f32; 3]; 3]]) -> Vec<[f32; 3]>) -> Option<Lines> {
    let (lines, colour) = match r {
        Record::Aabb { pos, size } => (box_lines(*pos, *size), AABB_COLOUR),
        Record::Mesh { corners, .. } if corners.is_empty() => return None,
        Record::Mesh { corners, simple: true } => (outline(corners), SIMPLE_COLOUR),
        Record::Mesh { corners, simple: false } => (triangle_lines(corners), MESH_COLOUR),
    };
    Some(Lines { aabb: matches!(r, Record::Aabb { .. }), lines, colour })
}

/// One record's lines, as the overlay keeps them per Prop.
#[derive(Clone, Debug, PartialEq)]
pub struct Lines {
    /// An AABB record (what `showcollision aabb` draws), else a mesh.
    pub aabb: bool,
    pub lines: Vec<[f32; 3]>,
    pub colour: [f32; 3],
}

impl Wire {
    /// Append one record's lines as a run.
    pub fn push(&mut self, l: &Lines) {
        let first = self.lines.len() as u32;
        self.runs.push((first, l.lines.len() as u32, l.colour));
        self.lines.extend_from_slice(&l.lines);
    }
}

/// `collision_wireframes(records)`: the records' lines, in order.
pub fn wireframes(records: &[Record], outline: impl Fn(&[[[f32; 3]; 3]]) -> Vec<[f32; 3]>) -> Wire {
    let mut wire = Wire::default();
    for l in records.iter().filter_map(|r| record_lines(r, &outline)) {
        wire.push(&l);
    }
    wire
}

/// `prop_id(thing)`: the Prop's `id` as text ("" when it has none).
pub fn id_text(p: &fio_json::Map) -> String {
    match p.get("id") {
        Some(fio_json::Value::Str(s)) => s.to_string(),
        Some(v) if v.truthy() => fio_json::dumps_compact(v),
        _ => String::new(),
    }
}

/// `_outline_lines(corners)`: the edges between triangles that are not in
/// one plane, and open edges (a box's twelve, not the diagonals across its
/// faces), the corners welded at three decimals as Python's `np.unique(
/// np.round(points, 3), axis=0)`.
pub fn outline_lines(corners: &[[[f32; 3]; 3]]) -> Vec<[f32; 3]> {
    use fio_physics::collision_simplify::SimpleMesh;
    // `np.round(x, 3)`: half to even on x * 1000; -0.0 meets 0.0.
    let round = |v: f32| ((v as f64) * 1000.0).round_ties_even() / 1000.0 + 0.0;
    let points: Vec<[f64; 3]> = corners.iter().flatten().map(|p| p.map(round)).collect();
    let mut order: Vec<usize> = (0..points.len()).collect();
    let cmp = |a: &[f64; 3], b: &[f64; 3]| {
        a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])).then(a[2].total_cmp(&b[2]))
    };
    order.sort_by(|&a, &b| cmp(&points[a], &points[b]));
    let mut keys: Vec<[f64; 3]> = Vec::new();
    let mut inverse = vec![0usize; points.len()];
    for &i in &order {
        if keys.last() != Some(&points[i]) {
            keys.push(points[i]);
        }
        inverse[i] = keys.len() - 1;
    }
    let mesh = SimpleMesh {
        vertices: keys,
        triangles: inverse.chunks_exact(3).map(|t| [t[0], t[1], t[2]]).collect(),
        ..Default::default()
    };
    mesh.feature_edges(0.999)
        .into_iter()
        .flat_map(|[a, b]| [mesh.vertices[a], mesh.vertices[b]])
        .map(|p| p.map(|v| v as f32))
        .collect()
}

/// The console's collision overlay (`showcollision`): which records it
/// draws (`_collision_vis_mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VisMode {
    #[default]
    Off,
    All,
    Mesh,
    Aabb,
}

impl VisMode {
    pub fn name(self) -> &'static str {
        match self {
            VisMode::Off => "off",
            VisMode::All => "all",
            VisMode::Mesh => "mesh",
            VisMode::Aabb => "aabb",
        }
    }

    /// `cmd_show_collision(args)`: the mode after the command, or `None`
    /// for a usage error.
    pub fn after(self, args: &str) -> Option<VisMode> {
        let arg = args.trim().to_lowercase();
        Some(match if arg.is_empty() { "toggle" } else { arg.as_str() } {
            "on" | "all" => VisMode::All,
            "off" => VisMode::Off,
            "mesh" => VisMode::Mesh,
            "aabb" => VisMode::Aabb,
            "toggle" => match self {
                VisMode::Off => VisMode::All,
                VisMode::All => VisMode::Mesh,
                VisMode::Mesh => VisMode::Aabb,
                VisMode::Aabb => VisMode::Off,
            },
            _ => return None,
        })
    }

    /// Whether a record is drawn: `mode == 'all' or mode == b_mode`.
    pub fn draws(self, r: &Record) -> bool {
        self.draws_kind(matches!(r, Record::Aabb { .. }))
    }

    /// [`VisMode::draws`] by the record's kind (`aabb`: an AABB record).
    pub fn draws_kind(self, aabb: bool) -> bool {
        match self {
            VisMode::Off => false,
            VisMode::All => true,
            VisMode::Mesh => !aabb,
            VisMode::Aabb => aabb,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_line_and_buttons_follow_python() {
        // No model.
        let r = Rows::of(false, false, "simple", 0, Source::None, 0);
        assert_eq!(r.status, "No model: nothing to collide with.");
        assert_eq!(r.buttons(), [("Edit", false), ("Save", false), ("Discard", false)]);
        // Simplified, from its file.
        let r = Rows::of(true, true, "simple", 0, Source::File, 3);
        assert_eq!(r.status, "From its collision file: 3 piece(s).");
        assert_eq!(r.buttons(), [("Edit", true), ("Save", false), ("Discard", false)]);
        // Mesh: what Simplified would use.
        let r = Rows::of(true, true, "mesh", 0, Source::Generated, 5);
        assert_eq!(r.status, "Simplified would use: Generated: 5 box(es).");
        let r = Rows::of(true, true, "AABB", 0, Source::Unusable, 2);
        assert_eq!(
            r.status,
            "Simplified would use: Generated 2 box(es), but they would bury a floor or step: it collides as its \
             model's own shape until edited."
        );
        let r = Rows::of(true, true, "mesh", 0, Source::None, 0);
        assert_eq!(r.status, "Simplified would use: No simpler shape: it collides as its model's own shape.");
        // Editing (whatever the shape).
        let r = Rows::of(true, true, "aabb", 4, Source::File, 3);
        assert_eq!(r.status, "Editing: 4 piece(s) in the scene. Save or Discard when done.");
        assert_eq!(r.buttons(), [("Select Pieces", true), ("Save", true), ("Discard", true)]);
    }

    #[test]
    fn wireframes_runs_and_colours() {
        let tri = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]];
        let recs = [
            Record::Aabb { pos: [0.0, 10.0, 0.0], size: [2.0, 4.0, 6.0] },
            Record::Mesh { corners: vec![], simple: false },
            Record::Mesh { corners: vec![tri], simple: false },
            Record::Mesh { corners: vec![tri], simple: true },
        ];
        let w = wireframes(&recs, |c| triangle_lines(c)[..2].to_vec());
        assert_eq!(w.runs, vec![(0, 24, AABB_COLOUR), (24, 6, MESH_COLOUR), (30, 2, SIMPLE_COLOUR)]);
        assert_eq!(w.lines[0], [-1.0, 8.0, -3.0]);
        assert_eq!(w.lines[1], [1.0, 8.0, -3.0]);
        assert_eq!(w.segments().count(), 12 + 3 + 1);
    }

    #[test]
    fn a_simplified_box_is_drawn_as_its_twelve_edges() {
        // The twelve triangles of a box, as simplified pieces are.
        let c = |b: usize| [if b & 4 != 0 { 2.0 } else { 0.0 }, if b & 2 != 0 { 3.0 } else { 0.0 }, if b & 1 != 0 { 4.0 } else { 0.0 }];
        let tris: Vec<[[f32; 3]; 3]> = fio_physics::collision_simplify::BOX_TRIS.iter().map(|t| t.map(c)).collect();
        let lines = outline_lines(&tris);
        assert_eq!(lines.len(), 24);
        for pair in lines.chunks_exact(2) {
            let d: Vec<f32> = (0..3).map(|k| (pair[0][k] - pair[1][k]).abs()).collect();
            assert_eq!(d.iter().filter(|v| **v > 0.0).count(), 1, "an edge along one axis: {pair:?}");
        }
    }

    #[test]
    fn showcollision_modes() {
        assert_eq!(VisMode::Off.after(""), Some(VisMode::All));
        assert_eq!(VisMode::All.after("toggle"), Some(VisMode::Mesh));
        assert_eq!(VisMode::Mesh.after(" "), Some(VisMode::Aabb));
        assert_eq!(VisMode::Aabb.after(""), Some(VisMode::Off));
        assert_eq!(VisMode::Mesh.after("ON"), Some(VisMode::All));
        assert_eq!(VisMode::All.after("off"), Some(VisMode::Off));
        assert_eq!(VisMode::All.after("boxes"), None);
        let b = Record::Aabb { pos: [0.0; 3], size: [1.0; 3] };
        assert!(VisMode::Aabb.draws(&b) && !VisMode::Mesh.draws(&b) && VisMode::All.draws(&b));
    }
}
