//! Seeing and editing a model's collision in the app: the Collision rows of
//! a Prop's page (`property_editor._add_collision_preview_rows`), what their
//! Show box and Edit / Save / Discard do (`_set_show_model_collision`,
//! `editor/collision_edit.py`), the collision overlay the views draw
//! (`QtGameView.selected_collision_lines`, `View2D.draw_model_collision`)
//! and the console's `showcollision` (`cmd_show_collision`).

use crate::App;
use egui::{pos2, Color32, Stroke};
use fio_app::collision::{Action, Lines, Record, Rows, VisMode, Wire};
use fio_app::model_collision::ModelCollision;
use fio_editor::collision_edit::{self, Note};
use fio_editor::{Command, ViewKind};
use fio_json::{Map, Value};
use fio_world::{Handle, ObjectRef};
use std::collections::{HashMap, HashSet};

/// Each solid curve's lines, by its revision.
type CurveWires = HashMap<Handle, (u32, Option<Lines>)>;

/// What the app keeps for collision.
#[derive(Default)]
pub(crate) struct CollisionState {
    /// The models read (made when first needed).
    models: Option<ModelCollision>,
    /// The console's overlay (`_collision_vis_mode`).
    pub vis: VisMode,
    /// The page's rows and what they were worked out from.
    rows: Option<(RowsKey, Rows)>,
    /// The Props being edited, as of an editor revision.
    edited: Option<(u64, HashSet<String>)>,
    /// What the overlay was last built from.
    overlay_key: Option<u64>,
    /// The curves' lines in the console's overlay.
    curves: CurveWires,
    /// Bumped when a collision file was written: what was read is stale.
    files: u64,
}

impl CollisionState {
    /// The console's overlay is to be made anew, or taken away.
    pub(crate) fn forget_overlay(&mut self) {
        self.overlay_key = None;
    }
}

#[derive(Clone, PartialEq)]
struct RowsKey {
    revision: u64,
    thing: Handle,
    model: String,
    shape: String,
    show: bool,
    files: u64,
}

fn text(p: &Map, key: &str, default: &str) -> String {
    match p.get(key) {
        None | Some(Value::Null) => default.to_string(),
        Some(v) => fio_logic::pystr::py_str(v),
    }
}

impl App {
    pub(crate) fn models(&mut self) -> &mut ModelCollision {
        let root = &self.root;
        self.collision
            .models
            .get_or_insert_with(|| ModelCollision::new(root))
    }

    /// `_refresh_collision_status` for the page's Prop `thing`, `p` its
    /// working copy: worked out again only when the editor changed, the
    /// copy's model or shape did, or a collision file was written.
    pub(crate) fn collision_rows(&mut self, thing: Handle, p: &Map) -> Rows {
        let model = p.get("model_path").is_some_and(Value::truthy);
        let key = RowsKey {
            revision: self.ed.revision,
            thing,
            model: if model {
                text(p, "model_path", "")
            } else {
                String::new()
            },
            shape: text(p, "collision_shape", "mesh"),
            show: self.ui.settings.show_model_collision,
            files: self.collision.files,
        };
        if let Some((k, rows)) = &self.collision.rows {
            if *k == key {
                return rows.clone();
            }
        }
        let editing = if model {
            self.ed.collision_pieces(thing).len()
        } else {
            0
        };
        let (source, pieces) = if model {
            self.models().status(&key.model)
        } else {
            Default::default()
        };
        let rows = Rows::of(key.show, model, &key.shape, editing, source, pieces);
        self.collision.rows = Some((key, rows.clone()));
        rows
    }

    /// What a Collision row asked for, on the page's Prop `thing`.
    pub(crate) fn collision_action(&mut self, thing: Handle, action: Action) {
        let Some(r) = self.ed.world.things.row(thing) else {
            return;
        };
        let model_path = text(&self.ed.world.things.props[r], "model_path", "");
        let has_model = self.ed.world.things.props[r]
            .get("model_path")
            .is_some_and(Value::truthy);
        match action {
            // `_set_show_model_collision`: saved, the views redrawn.
            Action::Show(on) => {
                if let Err(e) = self.ui.settings.set_show_model_collision(on) {
                    self.log("Error", format!("Could not save settings.ini: {e}"));
                }
                self.collision.overlay_key = None;
            }
            Action::Edit => {
                // What Edit starts from (read only when there is something
                // to start: no model, or its pieces already in the scene,
                // and the editor says so or selects them).
                let pieces = if has_model && self.ed.collision_pieces(thing).is_empty() {
                    self.models().start_pieces(&model_path)
                } else {
                    Vec::new()
                };
                self.edit(Command::CollisionEdit { thing, pieces });
            }
            Action::Save => {
                let resolved = self.models().resolved_model_path(&model_path);
                let (rel, model_name) = collision_edit::collision_file_of(&resolved);
                self.edit(Command::CollisionSave {
                    thing,
                    root: self.root.clone(),
                    rel,
                    model_name,
                });
            }
            Action::Discard => self.edit(Command::CollisionDiscard { thing }),
        }
        self.request_redraw();
    }

    /// A collision Edit / Save / Discard's toast: the status line and the
    /// console. A file written makes what was read of it stale.
    pub(crate) fn collision_note(&mut self, saved: bool, note: &Note) {
        let category = match note {
            Note::Quiet => return,
            Note::Error(_) => "Error",
            Note::Success(_) | Note::Info(_) => "Info",
        };
        if saved && matches!(note, Note::Success(_)) {
            self.collision.files += 1;
            if let Some(m) = self.collision.models.as_mut() {
                m.forget_built();
            }
            self.collision.overlay_key = None;
        }
        self.ui.status = note.text().to_string();
        self.log(category, note.text());
    }

    /// The overlay's lines for this frame (`selected_collision_lines` while
    /// the Show box is on and not playing; the console's overlay, editing
    /// or playing), built again only when the world, the selection or a
    /// setting changed, and then only for the Props that did.
    pub(crate) fn sync_collision_overlay(&mut self) {
        let _stage = fio_prof::tally::within("collision overlay");
        let playing = self.playing();
        let show = !playing && self.ui.settings.show_model_collision;
        let mode = self.collision.vis;
        if !show && mode == VisMode::Off {
            if self.collision.overlay_key.is_some() {
                self.collision.overlay_key = None;
                self.scene.collision.set(Wire::default(), Wire::default());
            }
            return;
        }
        use std::hash::{Hash, Hasher};
        let w = &self.ed.world;
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (
            show,
            mode,
            playing,
            self.ed.revision,
            self.collision.files,
            &self.ed.selection,
        )
            .hash(&mut h);
        if mode != VisMode::Off {
            // The console's overlay follows every Prop, Play's moving ones too.
            fio_prof::tally::rows(w.things.len() + w.brushes.len());
            for r in 0..w.things.len() {
                (w.things.revision[r], w.things.handle(r).slot).hash(&mut h);
            }
            // And every curve, which Play hides, shows and moves.
            for (r, rec) in w.brushes.records.iter().enumerate() {
                if fio_geometry::patch::is_curve(rec) {
                    (w.brushes.revision[r], w.brushes.handle(r).slot).hash(&mut h);
                }
            }
        }
        let key = h.finish();
        if self.collision.overlay_key == Some(key) {
            return;
        }
        self.collision.overlay_key = Some(key);
        let revision = self.ed.revision;
        if !matches!(&self.collision.edited, Some((r, _)) if *r == revision) {
            self.collision.edited = Some((revision, collision_edit::edited_props(&self.ed.world)));
        }
        let edited = self
            .collision
            .edited
            .as_ref()
            .map(|(_, e)| e.clone())
            .unwrap_or_default();
        let selected: Vec<usize> = if show {
            self.ed
                .selection
                .iter()
                .filter_map(|o| match o {
                    ObjectRef::Thing(h) => self.ed.world.things.row(*h),
                    ObjectRef::Brush(_) => None,
                })
                .collect()
        } else {
            Vec::new()
        };
        let root = self.root.clone();
        let models = self
            .collision
            .models
            .get_or_insert_with(|| ModelCollision::new(&root));
        let w = &self.ed.world;
        let item = |r: usize| {
            let p = w.things.pos[r];
            let hd = w.things.handle(r);
            let key = (u64::from(hd.slot) << 32) | u64::from(hd.gen);
            let stamp = (u64::from(w.things.revision[r]) << 1)
                ^ p.x.to_bits()
                ^ p.y.to_bits().rotate_left(21)
                ^ p.z.to_bits().rotate_left(42);
            (
                key,
                stamp,
                &*w.things.kind[r],
                [p.x, p.y, p.z],
                &w.things.props[r],
            )
        };
        let show_wire = models.wire(selected.iter().map(|&r| item(r)), &edited, VisMode::All);
        let vis_wire = if mode != VisMode::Off {
            // Its own records, so the two never evict each other's.
            let mut wire = models.wire_all((0..w.things.len()).map(item), &edited, mode);
            if mode.draws_kind(false) {
                curve_wires(w, &mut self.collision.curves, &mut wire);
            }
            wire
        } else {
            Wire::default()
        };
        self.scene.collision.set(show_wire, vis_wire);
    }

    /// `cmd_show_collision(args)`.
    pub(crate) fn cmd_show_collision(&mut self, args: &str) {
        let Some(mode) = self.collision.vis.after(args) else {
            self.log(
                "Error",
                "Usage: showcollision [on|off|mesh|aabb|all|toggle]",
            );
            return;
        };
        self.collision.vis = mode;
        self.collision.overlay_key = None;
        self.log("Info", format!("Collision visualization: {}", mode.name()));
        self.ui.status = format!("Collision Vis: {}", mode.name());
        self.request_redraw();
    }
}

/// `View2D.draw_model_collision`: the selected models' collision lines,
/// flattened onto a 2D view in their colours, one pixel wide.
pub(crate) fn draw_2d(
    painter: &egui::Painter,
    wire: &Wire,
    kind: ViewKind,
    to_screen: impl Fn([f64; 2]) -> [f64; 2],
) {
    if wire.is_empty() {
        return;
    }
    let (a, b) = kind.axes();
    for (p, q, c) in wire.segments() {
        let s = to_screen([p[a] as f64, p[b] as f64]);
        let t = to_screen([q[a] as f64, q[b] as f64]);
        let colour = Color32::from_rgb(
            (c[0] * 255.0).round() as u8,
            (c[1] * 255.0).round() as u8,
            (c[2] * 255.0).round() as u8,
        );
        painter.line_segment(
            [
                pos2(s[0] as f32, s[1] as f32),
                pos2(t[0] as f32, t[1] as f32),
            ],
            Stroke::new(1.0, colour),
        );
    }
}

/// `SOLID_TOOL_TEXT`: a clip or nodraw brush's line on its page.
fn solid_tool_text(kind: &str) -> &'static str {
    if kind == "clip" {
        "Clip brush: solid to what it blocks, unseen in Play. Bullets, projectiles, sight and light pass through it. \
         Hide and Show are its only inputs (hidden, it is not solid)."
    } else {
        "Nodraw brush: solid to everything and blocks bullets, sight and light, unseen in Play. Hide and Show are its \
         only inputs (hidden, it is not solid)."
    }
}

/// The Blocks checkboxes' tooltips, in `ACTORS` order.
const BLOCKS_TIPS: [&str; 3] = [
    "The player cannot pass through it",
    "Physics props (prop_physics) cannot pass through it",
    "Monsters cannot pass through it",
];

/// What the solid-tool section asked for.
pub(crate) enum SolidAction {
    /// The Blocks filter: the brush's `clip_filters` list after the click.
    Blocks(Value),
    /// A piece's Save or Discard, on its Prop.
    Piece(Handle, Action),
    /// Select Model.
    SelectModel(Handle),
}

impl App {
    /// `_add_solid_tool_section(layout, brush)`: for a clip or nodraw brush
    /// a line saying what it is, a clip brush's Blocks filter, and for a
    /// piece of a model's collision whose it is, with Save / Discard /
    /// Select Model. Nothing for any other brush.
    pub(crate) fn solid_tool_section(&self, ui: &mut egui::Ui, b: &Map) -> Option<SolidAction> {
        use fio_physics::collision_file::PIECE_KEY;
        let kind = fio_geometry::kinds::solid_tool_kind(b);
        let piece = b.get(PIECE_KEY).is_some_and(Value::truthy);
        if kind.is_none() && !piece {
            return None;
        }
        let title = match kind {
            Some("clip") => "Clip",
            Some(_) => "Nodraw",
            None => "Collision",
        };
        let mut out = None;
        // `_Style.group_box("#E53935", "#2a1a1a")`.
        crate::props_ui::group_in(ui, title, Color32::from_rgb(0xE5, 0x39, 0x35), |ui| {
            if let Some(k) = kind {
                ui.add(egui::Label::new(solid_tool_text(k)).wrap());
            }
            if kind == Some("clip") {
                ui.horizontal(|ui| {
                    ui.label("Blocks:");
                    let on = fio_app::forms::actors(
                        b,
                        fio_geometry::kinds::CLIP_FILTERS_KEY,
                        &fio_app::forms::ACTORS,
                    );
                    for (i, actor) in fio_app::forms::ACTORS.iter().enumerate() {
                        let ticked = on.contains(actor);
                        if crate::props_ui::check(ui, fio_app::forms::ACTOR_LABELS[i], ticked, true)
                            .on_hover_text(BLOCKS_TIPS[i])
                            .clicked()
                        {
                            // `actor_filters.ordered(actors)`.
                            let list = fio_app::forms::ACTORS
                                .iter()
                                .filter(|a| if *a == actor { !ticked } else { on.contains(a) })
                                .map(|a| Value::Str((*a).into()))
                                .collect();
                            out = Some(SolidAction::Blocks(Value::Array(list)));
                        }
                    }
                });
            }
            if piece {
                out = self.piece_row(ui, b).or(out.take());
            }
        });
        out
    }

    /// `_add_collision_piece_row(layout, brush)`.
    fn piece_row(&self, ui: &mut egui::Ui, b: &Map) -> Option<SolidAction> {
        let w = &self.ed.world;
        let Some(owner) = collision_edit::owner_of(w, b) else {
            ui.add(egui::Label::new("A piece of a model's collision whose model is gone.").wrap());
            return None;
        };
        let p = &w.things.props[w.things.row(owner)?];
        let label = match p.get("name") {
            Some(v) if v.truthy() => fio_logic::pystr::py_str(v),
            _ => {
                let path = text(p, "model_path", "");
                path.rsplit(['/', '\\']).next().unwrap_or("").to_string()
            }
        };
        ui.add(
            egui::Label::new(format!(
                "A piece of the collision of {label}: edit it like any brush, then Save it to the model's collision file."
            ))
            .wrap(),
        );
        let mut out = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            if ui.button("Save").on_hover_text("Write every piece to the model's collision file and take them out of the scene").clicked() {
                out = Some(SolidAction::Piece(owner, Action::Save));
            }
            if ui.button("Discard").on_hover_text("Take every piece out of the scene; nothing is written").clicked() {
                out = Some(SolidAction::Piece(owner, Action::Discard));
            }
            if ui.button("Select Model").on_hover_text("Select the model these pieces belong to").clicked() {
                out = Some(SolidAction::SelectModel(owner));
            }
        });
        out
    }
}

/// `build_curve_collision_brushes()`'s proxies as the overlay draws them: the
/// rough mesh of each solid curve, kept until the curve changes.
fn curve_wires(w: &fio_world::World, kept: &mut CurveWires, wire: &mut Wire) {
    use fio_geometry::patch;
    let mut now = CurveWires::with_capacity(kept.len());
    for (r, rec) in w.brushes.records.iter().enumerate() {
        let is = |k: &str| rec.get(k).is_some_and(fio_json::Value::truthy);
        let cut = rec.get("operation").and_then(fio_json::Value::as_str) == Some("subtract");
        if !patch::is_curve(rec)
            || !patch::collides(rec)
            || w.brushes.hidden(r)
            || is("authored_hidden")
            || cut
        {
            continue;
        }
        let (h, revision) = (w.brushes.handle(r), w.brushes.revision[r]);
        let lines = kept
            .remove(&h)
            .filter(|(v, _)| *v == revision)
            .map(|(_, l)| l)
            .unwrap_or_else(|| {
                let tris: Vec<[[f32; 3]; 3]> = patch::collision_triangles(rec)
                    .iter()
                    .map(|(t, _)| t.map(|p| p.to_array().map(|v| v as f32)))
                    .collect();
                fio_app::collision::record_lines(
                    &Record::Mesh {
                        corners: tris,
                        simple: false,
                    },
                    |_| Vec::new(),
                )
            });
        if let Some(l) = &lines {
            wire.push(l);
        }
        now.insert(h, (revision, lines));
    }
    *kept = now;
}
