//! The strip across the top of the 3D view: the tools for what is selected,
//! or for the tool in hand, in the main toolbar's group colours (the
//! owner's design; Python has the gizmo's buttons alone there).

use egui::{pos2, vec2, Color32, CornerRadius, Rect, Sense, Stroke, Ui};
use fio_editor::clip::Keep;
use fio_editor::component::ComponentMode;
use fio_editor::gizmo::GizmoMode;
use fio_editor::Command;
use fio_world::ObjectRef;

use crate::ui::toolbar::{ARRANGE, SHAPE, TOOLS, VIEW};
use crate::{qt, App};

/// Its height, and a group's and a button's in it.
pub(crate) const HEIGHT: f32 = 40.0;
const GROUP: f32 = 32.0;
const BUTTON: f32 = 25.0;
const ICON: f32 = 20.0;
const GROUND: Color32 = Color32::from_rgb(0x1b, 0x21, 0x2b);
const EDGE: Color32 = Color32::from_rgb(0x3a, 0x44, 0x56);
const LABEL: Color32 = Color32::from_rgb(0xF0, 0x80, 0x00);

#[derive(Clone, Copy, Debug, PartialEq)]
enum Act {
    Gizmo(GizmoMode),
    Part(ComponentMode),
    Room,
    Hollow,
    Keep(Keep),
    Cut,
    Again,
    Leave,
    /// A LogicSwap's targets are picked in the views, or no more.
    Pick(bool),
}

struct Button {
    text: &'static str,
    icon: Option<&'static str>,
    on: bool,
    tip: &'static str,
    act: Act,
}

struct Group {
    colour: Color32,
    lead: Option<&'static str>,
    buttons: Vec<Button>,
}

/// What the strip shows.
struct Shown {
    label: String,
    /// Said beside the label.
    say: Option<&'static str>,
    groups: Vec<Group>,
    leave: bool,
}

impl App {
    fn strip_shown(&self) -> Option<Shown> {
        if !self.gizmo_free() {
            return None;
        }
        if let Some(clip) = &self.ed.manip.clip {
            let say = match (clip.a, clip.b) {
                (None, _) => Some("Click two points in a 2D view"),
                (_, None) => Some("Click the second point"),
                _ => None,
            };
            let keeps = clip.keeps();
            let keep = |text, keep, tip| Button { text, icon: None, on: keeps == keep, tip, act: Act::Keep(keep) };
            let both = keeps == Keep::Both;
            let groups = vec![
                Group {
                    colour: SHAPE,
                    lead: Some("Keep"),
                    buttons: vec![
                        keep("This side", Keep::Side(false), "Keep this half: the one kept is marked green in the 2D view\n(moving the pointer there picks a side too)"),
                        keep("Other side", Keep::Side(true), "Keep the half on the other side of the cut"),
                        keep("Both", Keep::Both, "Cut in two and keep both halves (Shift+Enter)"),
                    ],
                },
                Group {
                    colour: VIEW,
                    lead: None,
                    buttons: vec![
                        Button { text: if both { "Split" } else { "Cut" }, icon: None, on: false, tip: "Cut the selected brushes (Enter)", act: Act::Cut },
                        Button { text: "Start again", icon: None, on: false, tip: "Take the two points away (Esc)", act: Act::Again },
                    ],
                },
            ];
            return Some(Shown { label: "Clip".into(), groups: if say.is_none() { groups } else { Vec::new() }, say, leave: true });
        }
        let mode = self.ed.manip.mode;
        let part = |icon, m, tip| Button { text: "", icon: Some(icon), on: mode == m, tip, act: Act::Part(m) };
        if self.terrain_has_parts() {
            let groups = vec![Group {
                colour: TOOLS,
                lead: None,
                buttons: vec![
                    part("assets/comp_vertex.png", ComponentMode::Vertex, "Vertex mode (3 or Shift+V)\nDrag a point of the terrain up or down. Its points are as far apart as the grid"),
                    part("assets/comp_edge.png", ComponentMode::Edge, "Edge mode (4 or Shift+E)\nDrag an edge of the terrain up or down"),
                    part("assets/comp_face.png", ComponentMode::Face, "Face mode (5 or Shift+F)\nDrag a square of the terrain up or down (with Blocks, straight up)"),
                ],
            }];
            return Some(Shown { label: "Terrain".into(), groups, say: None, leave: false });
        }
        let first = self.ed.selection.first()?;
        let brushes = self.ed.selection.iter().filter(|o| matches!(o, ObjectRef::Brush(_))).count();
        let n = self.ed.selection.len();
        let w = &self.ed.world;
        let curve = |o: &ObjectRef| matches!(o, ObjectRef::Brush(h) if w.brushes.record(*h).is_some_and(fio_geometry::brush::is_curve));
        let label = match first {
            ObjectRef::Brush(_) if n == 1 => if curve(first) { "Curve" } else { "Brush" }.to_string(),
            ObjectRef::Thing(h) if n == 1 => w.things.row(*h).map_or(String::new(), |r| kind_name(&w.things.kind[r])),
            _ if brushes == n => format!("{n} brushes"),
            _ => format!("{n} selected"),
        };
        let gizmo = |m: GizmoMode, tip| Button { text: m.name(), icon: None, on: mode == ComponentMode::Object && self.ed.gizmo_mode() == m, tip, act: Act::Gizmo(m) };
        let mut groups = vec![Group {
            colour: ARRANGE,
            lead: None,
            buttons: vec![
                gizmo(GizmoMode::Move, "Move it by the arrows in the 3D view (R goes round the three)"),
                gizmo(GizmoMode::Rotate, "Turn it by the rings in the 3D view (R goes round the three)"),
                gizmo(GizmoMode::Scale, "Stretch it by the handles in the 3D view (R goes round the three)"),
            ],
        }];
        if self.swap_selected().is_some() {
            let on = self.swap_picking().is_some();
            groups.push(Group {
                colour: SHAPE,
                lead: None,
                buttons: vec![Button { text: "Pick targets", icon: None, on, tip: "Click the things that this LogicSwap changes, here or in a 2D view:\neach is a target then, and at another click no more. Esc ends it", act: Act::Pick(!on) }],
            });
        }
        if brushes > 0 {
            groups.push(Group {
                colour: TOOLS,
                lead: None,
                buttons: vec![
                    part("assets/comp_vertex.png", ComponentMode::Vertex, "Vertex mode (3 or Shift+V)\nDrag a corner of the selected brush"),
                    part("assets/comp_edge.png", ComponentMode::Edge, "Edge mode (4 or Shift+E)\nDrag an edge of the selected brush"),
                    part("assets/comp_face.png", ComponentMode::Face, "Face mode (5 or Shift+F)\nDrag a face to move its plane; Ctrl-drag shears it"),
                ],
            });
        }
        if self.ed.primary().is_some_and(|o| matches!(o, ObjectRef::Brush(_)) && !curve(&o)) {
            groups.push(Group {
                colour: SHAPE,
                lead: None,
                buttons: vec![
                    Button { text: "Room", icon: Some("assets/room.png"), on: false, tip: "Room\nWalls round the inside of the brush, with lights", act: Act::Room },
                    Button { text: "Hollow", icon: Some("assets/hollow.png"), on: false, tip: "Hollow\nThe brush becomes walls of the thickness you give", act: Act::Hollow },
                ],
            });
        }
        Some(Shown { label, say: None, groups, leave: false })
    }

    /// Where the strip is in the 3D view `view`, while it has anything to show.
    pub(crate) fn strip_rect(&self, view: Rect) -> Option<Rect> {
        let high = if self.nav_on() {
            crate::nav_bar::HEIGHT
        } else if self.generator_on() {
            self.ui.procedural.high
        } else {
            self.strip_shown()?;
            HEIGHT
        };
        Some(Rect::from_min_size(view.min, vec2(view.width(), high.min(view.height()))))
    }

    /// The strip along `r`, and what is clicked on it.
    pub(crate) fn view_strip(&mut self, ui: &mut Ui, r: Rect) {
        let Some(shown) = self.strip_shown() else { return };
        let ctx = ui.ctx().clone();
        // Its own ground: a press on it is not the view's.
        ui.interact(r, id("ground"), Sense::click_and_drag());
        let p = ui.painter_at(r);
        p.rect_filled(r, 0.0, GROUND);
        p.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1.0, EDGE));
        let (font, bold) = (qt::font(ui), qt::bold(ui));
        let icons: Vec<Vec<Option<egui::TextureId>>> = (shown.groups.iter())
            .map(|g| g.buttons.iter().map(|b| b.icon.and_then(|i| self.ui.icons.get(&ctx, &self.root, i)).map(|t| t.id())).collect())
            .collect();
        let right = r.right() - if shown.leave { 40.0 } else { 6.0 };
        let mut x = r.left() + 10.0;
        x = p.text(pos2(x, r.center().y), egui::Align2::LEFT_CENTER, &shown.label, bold, LABEL).right() + 8.0;
        if let Some(say) = shown.say {
            p.text(pos2(x, r.center().y), egui::Align2::LEFT_CENTER, say, font.clone(), qt::p().text);
        }
        // A button beside an icon loses its word where there is no room.
        let width = |b: &Button, words: bool| match (b.icon, b.text) {
            (Some(_), t) if words && !t.is_empty() => ICON + qt::text_width(ui, t, &font) + 14.0,
            (Some(_), _) => ICON + 8.0,
            (None, t) => qt::text_width(ui, t, &font) + 16.0,
        };
        let group = |g: &Group, words: bool| {
            let lead = g.lead.map_or(0.0, |t| qt::text_width(ui, t, &font) + 9.0);
            lead + g.buttons.iter().map(|b| width(b, words) + 3.0).sum::<f32>() + 7.0
        };
        const BETWEEN: f32 = 9.0;
        let all: f32 = shown.groups.iter().map(|g| group(g, true) + BETWEEN).sum::<f32>() - BETWEEN;
        let words = x + all <= right;
        let mut clicked = None;
        for (i, g) in shown.groups.iter().enumerate() {
            let w = group(g, words);
            if x + w > right {
                break;
            }
            if i > 0 {
                p.vline(x - BETWEEN * 0.5, r.center().y - 10.0..=r.center().y + 10.0, Stroke::new(1.0, crate::ui::toolbar::SEPARATOR_LINE));
            }
            let back = Rect::from_min_size(pos2(x, r.center().y - GROUP * 0.5), vec2(w, GROUP));
            p.rect_filled(back, 3.0, g.colour.gamma_multiply(0.18));
            p.rect_filled(Rect::from_min_max(pos2(back.left(), back.bottom() - 3.0), back.max), CornerRadius { sw: 3, se: 3, ..CornerRadius::ZERO }, g.colour);
            let mut at = x + 5.0;
            let y = back.top() + (GROUP - 3.0 - BUTTON) * 0.5;
            if let Some(t) = g.lead {
                at = p.text(pos2(at, y + BUTTON * 0.5), egui::Align2::LEFT_CENTER, t, font.clone(), qt::p().text).right() + 9.0;
            }
            for (k, b) in g.buttons.iter().enumerate() {
                let br = Rect::from_min_size(pos2(at, y), vec2(width(b, words), BUTTON));
                at = br.right() + 3.0;
                let resp = ui.interact(br, id((shown.leave, i, k)), Sense::click()).on_hover_text(b.tip);
                let fill = if b.on {
                    qt::p().accent
                } else if resp.hovered() {
                    qt::p().field_hover
                } else {
                    qt::p().field
                };
                p.rect_filled(br, 2.0, fill);
                let mut tx = br.left() + 8.0;
                if b.icon.is_some() {
                    let ir = Rect::from_min_size(pos2(br.left() + 4.0, br.center().y - ICON * 0.5), vec2(ICON, ICON));
                    if let Some(tex) = icons[i][k] {
                        p.image(tex, ir, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    tx = ir.right() + 4.0;
                }
                if !b.text.is_empty() && (words || b.icon.is_none()) {
                    let ink = if b.on { Color32::WHITE } else { qt::p().text };
                    p.text(pos2(tx, br.center().y), egui::Align2::LEFT_CENTER, b.text, font.clone(), ink);
                }
                if resp.clicked() {
                    clicked = Some(b.act);
                }
            }
            x += w + BETWEEN;
        }
        if shown.leave {
            let c = Rect::from_center_size(pos2(r.right() - 20.0, r.center().y), vec2(BUTTON, BUTTON));
            let resp = ui.interact(c, id("leave"), Sense::click()).on_hover_text("Put the Clip tool away (X)");
            p.rect_filled(c, 2.0, if resp.hovered() { qt::p().field_hover } else { qt::p().field });
            crate::tool_icons::cross(&p, c, qt::p().text);
            if resp.clicked() {
                clicked = Some(Act::Leave);
            }
        }
        if let Some(act) = clicked {
            self.strip_act(act);
        }
    }

    fn strip_act(&mut self, act: Act) {
        match act {
            Act::Gizmo(m) => {
                if self.ed.manip.mode != ComponentMode::Object {
                    self.set_component_mode(ComponentMode::Object);
                }
                self.edit(Command::SetGizmoMode(m));
            }
            // The lit one goes back to the whole brush.
            Act::Part(m) => self.set_component_mode(if self.ed.manip.mode == m { ComponentMode::Object } else { m }),
            Act::Room => self.ask_walls(true),
            Act::Hollow => self.ask_walls(false),
            Act::Keep(k) => self.edit(Command::KeepClip(k)),
            Act::Cut => self.edit(Command::ApplyClip { split: false }),
            Act::Again => self.edit(Command::ClearClip),
            Act::Pick(on) => self.swap_pick(on),
            Act::Leave => self.edit(Command::SetClipMode(false)),
        }
    }
}

fn id(salt: impl std::hash::Hash + std::fmt::Debug) -> egui::Id {
    egui::Id::NULL.with(egui::IdSalt::new(("view-strip", salt)))
}

/// An entity's class as a label: "player_start" is "Player start".
fn kind_name(kind: &str) -> String {
    if kind == "playerstart" {
        return "Player start".into();
    }
    let mut out = fio_app::props::shown_kind(kind).replace('_', " ");
    if let Some(c) = out.get_mut(..1) {
        c.make_ascii_uppercase();
    }
    out
}
