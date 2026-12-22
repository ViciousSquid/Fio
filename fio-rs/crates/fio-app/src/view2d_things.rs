//! What the 2D views show over their image (`View2D.draw_things`,
//! `draw_light_volumes`, `_draw_portal_gizmo`, the brushes' labels, marks
//! and tags, `draw_logic_connections`, `draw_patrol_paths`): the entities'
//! icons and names, their radii and headings, and the lines between
//! objects. (The models' wireframes are the model pass's.)
//!
//! All of it is laid out once and kept until the scene, the view or a
//! setting it goes by changes: an idle frame, or the mouse moving, only
//! adds the kept shapes again. What is off the view is left out.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::mpsc;

use egui::{pos2, vec2, Color32, Pos2, Rect, Shape, Stroke};
use fio_app::type_labels::DirMark;
use fio_editor::link::{Link, LinkKind};
use fio_editor::{marks, pick, ViewKind};
use fio_json::{Map, Value};
use fio_world::store::thing_flags;
use fio_world::{Handle, ObjectRef};

use crate::sheet2d::{head, lighter, rgb, rgba, Pen, Sheet};
use crate::App;

type Decoded = (Box<str>, Option<(egui::ColorImage, [f64; 2])>);

/// The icons the views draw, decoded on their own thread and shrunk to what
/// a view shows of them.
#[derive(Default)]
pub(crate) struct EntityIcons {
    tex: HashMap<Box<str>, Option<(egui::TextureHandle, [f64; 2])>>,
    jobs: Option<(mpsc::Sender<Box<str>>, mpsc::Receiver<Decoded>)>,
    waiting: usize,
    /// Bumped as one arrives.
    version: u64,
}

impl EntityIcons {
    /// An icon and its size; None until it is decoded, or without one.
    fn get(&mut self, ctx: &egui::Context, root: &std::path::Path, path: &str) -> Option<&(egui::TextureHandle, [f64; 2])> {
        if !self.tex.contains_key(path) {
            let (jobs, _) = self.jobs.get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel::<Box<str>>();
                let (done, got) = mpsc::channel();
                let (root, ctx) = (root.to_path_buf(), ctx.clone());
                std::thread::Builder::new()
                    .name("fio-icons".into())
                    .spawn(move || {
                        let mut assets = fio_sim::assets::Assets::new(&root);
                        while let Ok(path) = rx.recv() {
                            let img = assets.bytes(&path).and_then(|b| fio_app::asset_thumbs::decode_rgba(&b)).map(|p| {
                                let size = [p.w as f64, p.h as f64];
                                let p = fio_app::asset_thumbs::shrink(p, 64);
                                (egui::ColorImage::from_rgba_unmultiplied([p.w as usize, p.h as usize], &p.rgba), size)
                            });
                            if done.send((path, img)).is_err() {
                                return;
                            }
                            ctx.request_repaint();
                        }
                    })
                    .expect("spawn the icon loader");
                (tx, got)
            });
            if jobs.send(path.into()).is_ok() {
                self.waiting += 1;
            }
            self.tex.insert(path.into(), None);
        }
        self.tex[path].as_ref()
    }

    /// Take the icons that arrived (`wait`: every one asked for), telling
    /// the editor their sizes.
    fn poll(&mut self, ctx: &egui::Context, shapes: &mut marks::Shapes, wait: bool) {
        let Some((_, rx)) = &self.jobs else { return };
        while self.waiting > 0 {
            let Some((path, img)) = (if wait { rx.recv().ok() } else { rx.try_recv().ok() }) else { break };
            self.waiting -= 1;
            self.version += 1;
            let Some((img, size)) = img else { continue };
            shapes.icons.insert(path.clone(), size);
            let tex = ctx.load_texture(format!("icon:{path}"), img, egui::TextureOptions::LINEAR);
            self.tex.insert(path, Some((tex, size)));
        }
    }
}

/// A 2D view's kept shapes.
#[derive(Default)]
struct Layer {
    key: Option<(u64, u64)>,
    made: Option<std::time::Instant>,
    shapes: Vec<Shape>,
    /// The I/O lines on screen, for the arrows that travel along them.
    wires: Vec<([Pos2; 2], Color32)>,
}

#[derive(Default)]
pub(crate) struct ThingViews {
    pub icons: EntityIcons,
    layers: [Layer; 3],
    links: Vec<Link>,
    links_key: Option<u64>,
    shapes_seen: Option<u64>,
    /// What the 3D view's lines were made from.
    pub links3d: Option<(u64, u64, bool)>,
    /// The entity whose sight or blast radius shows (the Properties' eye).
    pub radius_of: Option<Handle>,
}

impl ThingViews {
    /// The map's lines, read again when a record changed (`records`).
    pub(crate) fn read_links(&mut self, world: &fio_world::World, records: u64) -> &[Link] {
        if self.links_key != Some(records) {
            self.links_key = Some(records);
            self.links = fio_editor::link::links(world);
        }
        &self.links
    }

    /// `draw_brush_color_tag`: a tag's dot in the corner of `r`.
    fn tag(&mut self, s: &mut Sheet<'_>, root: &std::path::Path, tag: &str, r: Rect) {
        if !fio_app::type_labels::TAGS.contains(&tag) || !s.rect.expand(18.0).contains(r.right_bottom()) {
            return;
        }
        if let Some((tex, _)) = self.icons.get(s.ctx, root, &format!("assets/circ_{tag}.png")) {
            let mut mesh = egui::Mesh::with_texture(tex.id());
            let at = Rect::from_min_size(r.right_bottom() - vec2(18.0, 18.0), vec2(18.0, 18.0));
            mesh.add_rect_with_uv(at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
            s.out.push(Shape::mesh(mesh));
        }
    }
}

fn text<'a>(p: &'a Map, k: &str) -> &'a str {
    p.get(k).and_then(Value::as_str).unwrap_or("")
}

fn num(p: &Map, k: &str, d: f64) -> f64 {
    match p.get(k) {
        Some(Value::Str(s)) => s.trim().parse().ok(),
        Some(v) => v.as_f64(),
        None => None,
    }
    .filter(|v: &f64| v.is_finite())
    .unwrap_or(d)
}

fn on(p: &Map, k: &str) -> bool {
    match p.get(k) {
        Some(Value::Str(s)) => s.trim().eq_ignore_ascii_case("true"),
        Some(v) => v.truthy(),
        None => false,
    }
}

/// A light's `colour`, 0-255 or (all at most 1) 0-1.
pub(crate) fn colour(p: &Map, d: [u8; 3]) -> [u8; 3] {
    match p.get("colour").and_then(Value::as_array) {
        Some(a) if a.len() >= 3 => {
            let c = [0, 1, 2].map(|i| a[i].as_f64().unwrap_or(255.0));
            let k = if c.iter().any(|v| *v > 1.0) { 1.0 } else { 255.0 };
            c.map(|v| (v * k).clamp(0.0, 255.0) as u8)
        }
        _ => d,
    }
}

impl App {
    /// The editor's hit tests know the models and icons decoded.
    pub(crate) fn sync_marks(&mut self, ctx: &egui::Context) {
        if self.owner.away() {
            return;
        }
        let v = &mut self.ui.things2d;
        v.icons.poll(ctx, &mut self.ed.shapes, self.opts.max_frames.is_some());
        let Some(cache) = self.scene.models.as_ref().map(|m| &m.cache) else { return };
        if v.shapes_seen != Some(cache.version) {
            v.shapes_seen = Some(cache.version);
            self.ed.shapes.models = cache.shapes().filter_map(|(p, s)| Some((p.into(), Some(s?.clone())))).collect();
        }
        // Another editor (a map opened) starts without the icons' sizes.
        if self.ed.shapes.icons.is_empty() && !v.icons.tex.is_empty() {
            self.ed.shapes.icons = v.icons.tex.iter().filter_map(|(p, t)| Some((p.clone(), t.as_ref()?.1))).collect();
            v.shapes_seen = None;
        }
    }

    /// The kept shapes of 2D view `idx`, laid out again if anything they go
    /// by changed; then the arrows travelling along the lines.
    pub(crate) fn things_2d(&mut self, ui: &egui::Ui, painter: &egui::Painter, idx: usize, rect: Rect, family: egui::FontFamily) {
        let ctx = ui.ctx();
        self.sync_marks(ctx);
        let v = self.ui.views[idx];
        let hash = |parts: &dyn Fn(&mut std::collections::hash_map::DefaultHasher)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            parts(&mut h);
            h.finish()
        };
        let (scene, things, settings) = (&self.scene, &self.ui.things2d, &self.ui.settings);
        let seen = (
            hash(&|h| {
                let bits = [v.center[0], v.center[1], v.zoom].map(f64::to_bits);
                (bits, [rect.min.x, rect.min.y, rect.max.x, rect.max.y].map(f32::to_bits), ctx.pixels_per_point().to_bits()).hash(h)
            }),
            hash(&|h| {
                (scene.generation, scene.filtered_version, things.icons.version, things.shapes_seen, things.radius_of).hash(h);
                (settings.show_connections, settings.animate_connections).hash(h);
                let ground = scene.terrain.ground.source().map(|g| std::sync::Arc::as_ptr(&g.set) as usize);
                (ground, scene.terrain.builds, scene.terrain.hidden).hash(h);
                (self.ui.terrain.selected, self.ui.terrain.active).hash(h)
            }),
        );
        let layer = &self.ui.things2d.layers[idx];
        let mut stale = layer.key != Some(seen);
        if stale && self.owner.away() {
            // Play's ticks have the World: ten times a second is often
            // enough to wait for it, unless the view itself moved.
            let moved = layer.key.is_none_or(|k| k.0 != seen.0);
            if moved || layer.made.is_none_or(|t| t.elapsed().as_secs_f64() >= 0.1) {
                self.sim_home();
            } else {
                stale = false;
            }
        }
        if stale {
            fio_prof::scope!("2d things");
            let mut s = Sheet { ctx, v, rect, out: Vec::new() };
            self.terrains_2d(&mut s);
            crate::ui::type_labels_2d(&mut s, self.scene.labels_2d(), idx, family);
            self.brush_marks(&mut s, idx);
            let wires = self.lay_things(&mut s);
            self.ui.things2d.layers[idx] = Layer { key: Some(seen), made: Some(std::time::Instant::now()), shapes: s.out, wires };
        }
        let layer = &self.ui.things2d.layers[idx];
        painter.extend(layer.shapes.iter().cloned());
        if self.ui.settings.animate_connections && !layer.wires.is_empty() {
            // `_draw_traveling_arrows`: 0.015 of the line every 16 ms, a
            // quarter of it apart.
            let t = ui.input(|i| i.time) * (0.015 / 0.016);
            let mut out = Vec::new();
            for &([a, b], c) in &layer.wires {
                let d = b - a;
                if d.length() < 20.0 {
                    continue;
                }
                let [r, g, b, _] = c.to_srgba_unmultiplied();
                for k in 0..4 {
                    let at = a + d * (t + f64::from(k) * 0.25).fract() as f32;
                    if rect.expand(8.0).contains(at) {
                        head(&mut out, at, d, 8.0, Color32::from_rgba_unmultiplied(r, g, b, 220));
                    }
                }
            }
            painter.extend(out);
            ctx.request_repaint_after(std::time::Duration::from_millis(16));
        }
    }

    /// The brushes' direction arrows, tags and runtime boxes.
    fn brush_marks(&mut self, s: &mut Sheet<'_>, idx: usize) {
        let (a1, a2) = ViewKind::ALL[idx].axes();
        let selected_aabb: Vec<Rect> = self
            .ed
            .selection
            .iter()
            .filter_map(|o| match o {
                ObjectRef::Brush(h) => self.ed.world.brushes.record(*h),
                ObjectRef::Thing(_) => None,
            })
            .filter(|r| r.get("is_trigger").is_some_and(Value::truthy) && r.get("show_aabb_bounds").is_some_and(Value::truthy))
            .map(|r| {
                let (lo, hi) = pick::brush_bounds(r);
                s.box_at([lo[a1], lo[a2]], [hi[a1], hi[a2]])
            })
            .collect();
        for l in self.scene.labels_2d() {
            if l.marks.is_empty() && l.tag.is_none() {
                continue;
            }
            let r = s.box_at([l.lo[a1], l.lo[a2]].map(f64::from), [l.hi[a1], l.hi[a2]].map(f64::from));
            if !r.intersects(s.rect) {
                continue;
            }
            for m in &l.marks {
                let [cr, cg, cb, ca] = m.colour;
                direction_mark(s, r, m.views[idx], Color32::from_rgba_unmultiplied(cr, cg, cb, ca));
            }
            if let Some(tag) = &l.tag {
                self.ui.things2d.tag(s, &self.root, tag, r);
            }
        }
        for r in selected_aabb {
            s.frame(r, Pen::Dash(1.0), rgb([255, 140, 0]));
        }
    }

    /// The entities, then the lines; the I/O lines on screen are returned.
    fn lay_things(&mut self, s: &mut Sheet<'_>) -> Vec<([Pos2; 2], Color32)> {
        let view = s.v.kind;
        let (a1, a2) = view.axes();
        let world = &self.ed.world;
        let things = &world.things;
        let selected: std::collections::HashSet<Handle> = self
            .ed
            .selection
            .iter()
            .filter_map(|o| match o {
                ObjectRef::Thing(h) => Some(*h),
                ObjectRef::Brush(_) => None,
            })
            .collect();
        let handles = self.ed.volume_handles();
        let near = s.rect.expand(40.0);
        let zoom = s.v.zoom;
        // The icons, by image: one mesh each.
        let mut meshes: HashMap<egui::TextureId, egui::Mesh> = HashMap::new();
        let mut order = Vec::new();
        let views = &mut self.ui.things2d;
        let mut over = Vec::new();
        let mut volumes = Vec::new();
        for r in 0..things.len() {
            if things.flags[r] & thing_flags::HIDDEN != 0 {
                continue;
            }
            let h = things.handle(r);
            let kind = &*things.kind[r];
            let p = things.pos[r];
            let at = s.at([p[a1], p[a2]]);
            let props = &things.props[r];
            let is_selected = selected.contains(&h);
            // What reaches further than an icon is looked at wherever it is.
            let wide = is_selected
                || matches!(kind, "portal" | "lightvolume")
                || views.radius_of == Some(h)
                || on(props, "show_radius")
                || (zoom > 0.25 && !text(props, "model_path").is_empty());
            if !wide && !near.contains(at) || self.ed.view_hidden.contains(&ObjectRef::Thing(h)) {
                continue;
            }
            if kind == "lightvolume" {
                volumes.push(r);
                continue;
            }
            if views.radius_of == Some(h) {
                if kind == "monster" || kind == "deathmatchbot" {
                    let sight = num(props, "sight", 300.0);
                    let px = (sight * zoom) as f32;
                    s.ring(at, px, rgba([255, 80, 40], 25), Pen::Dash(1.0), rgba([255, 100, 40], 200));
                    s.text(at + vec2(px + 4.0, 4.0), &format!("{sight} u"), 8.0, false, rgb([255, 140, 80]));
                } else if kind == "effect" || on(props, "explosive") {
                    let radius = num(props, "explosion_radius", BLAST_RADIUS);
                    let px = (radius * zoom) as f32;
                    s.ring(at, px, rgba([204, 85, 0], 40), Pen::Dash(1.0), rgba([204, 85, 0], 220));
                    s.text(at + vec2(px + 4.0, 4.0), &format!("{} u", radius as i64), 8.0, false, rgb([204, 85, 0]));
                }
            }
            let mut rect = None;
            if let Some((path, scale, rotation)) = marks::drawn_model(kind, props) {
                match self.ed.shapes.models.get(path).and_then(Option::as_ref) {
                    Some(shape) => {
                        if let Some((lo, hi)) = marks::model_rect(shape, scale, rotation, (a1, a2)) {
                            let r = s.box_at([p[a1] + lo[0], p[a2] + lo[1]], [p[a1] + hi[0], p[a2] + hi[1]]);
                            rect = Some(r);
                            if kind == "playerstart" && r.intersects(s.rect) {
                                sign(s, shape, scale, rotation, [p[a1], p[a2]], (a1, a2));
                            }
                        }
                    }
                    None => {
                        let r = Rect::from_center_size(at, vec2(20.0, 20.0));
                        s.frame(r, Pen::Solid(1.0), rgb([200; 3]));
                        rect = Some(r);
                    }
                }
            } else if kind == "portal" {
                over.push((r, at, is_selected, None));
                continue;
            } else {
                if on(props, "show_radius") {
                    match kind {
                        "light" | "speaker" | "reflectionprobe" => {
                            let d = match kind {
                                "speaker" => [255, 255, 0],
                                "reflectionprobe" => [120, 200, 255],
                                _ => [255; 3],
                            };
                            let c = colour(props, d);
                            let px = (num(props, "radius", 512.0) * zoom) as f32;
                            s.ring(at, px, rgba(c, 60), Pen::Solid(1.0), rgba(c.map(|v| (v as f32 / 1.2) as u8), 60));
                        }
                        "pathnode" | "deathmatchnode" => {
                            let radius = num(props, "radius", 256.0);
                            let px = (radius * zoom) as f32;
                            s.ring(at, px, rgba([38, 166, 154], 30), Pen::Dash(1.0), rgba([38, 166, 154], 220));
                            let affects = match (kind, text(props, "affects_type").trim().to_lowercase().as_str()) {
                                ("deathmatchnode", _) => "ground",
                                (_, "human") => "human",
                                (_, "flying") => "flying",
                                _ => "both",
                            };
                            s.text(at + vec2(px + 4.0, 4.0), &format!("{} u  [{affects}]", radius as i64), 8.0, false, rgb([77, 208, 196]));
                        }
                        _ => {}
                    }
                }
                if kind == "pathnode" {
                    s.square(at, 20.0, rgb([255, 128, 0]), Stroke::new(1.0, rgb([200, 80, 0])));
                    s.text(at + vec2(14.0, 4.0), text(props, "name"), 8.0, true, rgb([255, 180, 80]));
                    rect = Some(Rect::from_center_size(at, vec2(20.0, 20.0)));
                } else if let Some(path) = marks::icon_path(kind, props) {
                    if let Some((tex, _)) = views.icons.get(s.ctx, &self.root, &path) {
                        let half = marks::icon_half(&self.ed.shapes, Some(&path));
                        let r = Rect::from_center_size(at, vec2(half[0] as f32, half[1] as f32) * 2.0);
                        if r.intersects(s.rect) {
                            let mesh = meshes.entry(tex.id()).or_insert_with(|| {
                                order.push(tex.id());
                                egui::Mesh::with_texture(tex.id())
                            });
                            mesh.add_rect_with_uv(r, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                        }
                        rect = Some(r);
                    }
                }
            }
            over.push((r, at, is_selected, rect));
        }
        for id in order {
            s.out.push(Shape::mesh(meshes.remove(&id).expect("each once")));
        }
        // Names, headings, tags and the selection's outline over them all.
        for (r, at, is_selected, rect) in over {
            let (kind, props) = (&*things.kind[r], &things.props[r]);
            let rect = if kind == "portal" { Some(portal(s, world, r, at)) } else { rect };
            let (c, primary) = match kind {
                "playerstart" => ([0, 255, 255], props.get("primary") == Some(&Value::Bool(true))),
                _ => ([255, 100, 100], false),
            };
            if matches!(kind, "playerstart" | "monster" | "deathmatchbot") {
                let line = 15.0;
                let (x, y) = rect.map_or((at.x - 16.0, at.y + 16.0), |q| (q.left(), q.bottom()));
                let lines = [text(props, "name"), if primary { "Primary" } else { "" }];
                for (i, l) in lines.into_iter().filter(|l| !l.is_empty()).enumerate() {
                    s.text(pos2(x, y + line * (i as f32 + 1.0) + 2.0), l, 8.0, true, rgb(c));
                }
            }
            if kind != "portal" && props.get("angle").is_some() {
                let a = num(props, "angle", 0.0).to_radians() as f32;
                let d = vec2(a.cos(), if view == ViewKind::Top { -a.sin() } else { a.sin() });
                let c = if kind == "playerstart" { [0, 255, 255] } else { [255, 128, 0] };
                s.arrow(at, at + d * ((35.0 * zoom) as f32).max(15.0), Pen::Solid(2.0), rgb(c), 8.0);
            }
            if let Some(q) = rect {
                let tag = text(props, "color");
                if !tag.is_empty() {
                    views.tag(s, &self.root, tag, q);
                }
                if is_selected {
                    s.frame(q.expand(2.0), Pen::Dot(2.0), rgb([255, 255, 0]));
                }
            }
        }
        for r in volumes {
            light_volume(s, things.pos[r].into(), &things.props[r], handles == Some(things.handle(r)));
        }
        views.read_links(world, self.scene.records_version);
        let mut wires = Vec::new();
        for l in &views.links {
            if l.kind != LinkKind::Portal && !self.ui.settings.show_connections {
                continue;
            }
            let hidden = |o: ObjectRef| self.ed.view_hidden.contains(&o);
            let (Some(a), Some(b)) = (place(world, l.from), place(world, l.to)) else { continue };
            if hidden(l.from) || hidden(l.to) {
                continue;
            }
            let (a, b) = (s.at([a[a1], a[a2]]), s.at([b[a1], b[a2]]));
            lay_link(s, world, l, a, b, self.ui.settings.animate_connections, &mut wires);
        }
        wires
    }
}

/// `EXPLOSIVE_DEFAULTS['explosion_radius']`.
const BLAST_RADIUS: f64 = 192.0;

/// Where an object is.
pub(crate) fn place(w: &fio_world::World, o: ObjectRef) -> Option<[f64; 3]> {
    match o {
        ObjectRef::Brush(h) => w.brushes.row(h).map(|r| w.brushes.pos[r].into()),
        ObjectRef::Thing(h) => w.things.row(h).map(|r| w.things.pos[r].into()),
    }
}

/// The colour of a line, and of an I/O line's.
pub(crate) fn link_colour(k: LinkKind) -> Color32 {
    match k {
        LinkKind::Wire { logic: true } => rgba([255, 255, 0], 200),
        LinkKind::Wire { logic: false } => rgba([0, 255, 255], 180),
        LinkKind::Next => rgba([128, 128, 0], 200),
        LinkKind::Nav => rgba([38, 166, 154], 230),
        LinkKind::Patrol => rgba([38, 166, 154], 120),
        LinkKind::Teleport => rgba([200, 100, 255], 200),
        LinkKind::Portal => rgba([0, 200, 255], 140),
    }
}

fn lay_link(s: &mut Sheet<'_>, w: &fio_world::World, l: &Link, a: Pos2, b: Pos2, animate: bool, wires: &mut Vec<([Pos2; 2], Color32)>) {
    let c = link_colour(l.kind);
    if crate::sheet2d::cut(a, b, s.rect.expand(8.0)).is_none() {
        return;
    }
    let mid = a + (b - a) / 2.0 + vec2(4.0, -4.0);
    match l.kind {
        LinkKind::Wire { .. } => {
            if animate {
                s.line(a, b, Pen::Dot(2.0), c);
                wires.push(([a, b], c));
            } else {
                s.arrow(a, b, Pen::Dot(2.0), c, 10.0);
            }
        }
        LinkKind::Next => {
            s.arrow(a, b, Pen::Dash(2.0), c, 10.0);
            s.text(mid, "next", 7.0, false, rgba([128, 128, 0], 80));
        }
        LinkKind::Nav => {
            s.arrow(a, b, Pen::Solid(2.0), c, 10.0);
            s.arrow(b, a, Pen::Solid(2.0), c, 10.0);
            s.text(mid, "nav", 7.0, false, rgba([38, 166, 154], 80));
        }
        LinkKind::Patrol => s.arrow(a, b, Pen::Dot(1.0), c, 10.0),
        LinkKind::Teleport => {
            s.arrow(a, b, Pen::Dash(2.0), c, 10.0);
            s.text(mid, "teleport", 7.0, false, rgb(lighter([200, 100, 255])));
        }
        LinkKind::Portal => {
            s.line(a, b, Pen::Dash(1.0), c);
            let name = |o: ObjectRef| match o {
                ObjectRef::Thing(h) => w.things.row(h).map_or("", |r| text(&w.things.props[r], "name")),
                ObjectRef::Brush(_) => "",
            };
            s.text(mid, &format!("{} ↔ {}", name(l.from), name(l.to)), 8.0, false, rgba([0, 200, 255], 100));
        }
    }
}

/// The spawn sign's wireframe (`_draw_model_wireframe`).
fn sign(s: &mut Sheet<'_>, shape: &marks::ModelShape, scale: [f64; 3], rotation: [f64; 3], at: [f64; 2], (u, v): (usize, usize)) {
    let m = fio_editor::gizmo::model_matrix(rotation);
    let q: Vec<Pos2> = shape
        .points
        .iter()
        .map(|p| {
            let p: [f64; 3] = std::array::from_fn(|k| f64::from(p[k]) * scale[k]);
            let on = |k: usize| m[k][0] * p[0] + m[k][1] * p[1] + m[k][2] * p[2];
            s.at([at[0] + on(u), at[1] + on(v)])
        })
        .collect();
    for e in &shape.edges {
        s.line(q[e[0] as usize], q[e[1] as usize], Pen::Solid(1.0), rgb([0, 120, 126]));
    }
}

/// `_draw_portal_gizmo`; the rectangle its selection is outlined by.
fn portal(s: &mut Sheet<'_>, w: &fio_world::World, r: usize, at: Pos2) -> Rect {
    let props = &w.things.props[r];
    let (name, target) = (text(props, "name"), text(props, "portal_target"));
    let linked = !target.is_empty()
        && w.things.kind.iter().zip(&w.things.props).enumerate().any(|(i, (k, p))| i != r && &**k == "portal" && text(p, "name") == target);
    // `portal_pair_colour`: an end of a pair orange, the other green; red
    // without a target.
    let c = match (linked, name <= target) {
        (false, _) => [220, 60, 60],
        (true, true) => [0xF0, 0x80, 0x00],
        (true, false) => [0x5C, 0xC8, 0xA0],
    };
    let active = match props.get("active") {
        None => true,
        Some(Value::Str(t)) => !["false", "0", "no"].contains(&t.to_lowercase().as_str()),
        Some(v) => v.truthy(),
    };
    let full = rgba(c, if active { 230 } else { 150 });
    let pen = |px: f32| if active { Pen::Solid(px) } else { Pen::Dash(px) };
    let (yaw, width, height) = marks::portal_size(props);
    let (sin, cos) = yaw.sin_cos();
    let zoom = s.v.zoom;
    let label = rgba(lighter(c), if active { 230 } else { 150 });
    let rect = if s.v.kind == ViewKind::Top {
        let half = vec2((cos * width / 2.0 * zoom) as f32, (-sin * width / 2.0 * zoom) as f32);
        let (left, right) = (at - half, at + half);
        let tip = at + vec2(sin as f32, cos as f32) * 24.0;
        s.line(left, right, pen(3.0), full);
        s.arrow(at, tip, Pen::Solid(2.0), full, 8.0);
        s.text(right + vec2(5.0, 4.0), name, 8.0, false, label);
        Rect::from_points(&[left, right, tip]).expand(6.0)
    } else {
        let half = (width / 2.0 * if s.v.kind.axes().0 == 0 { cos } else { sin }.abs()).max(4.0);
        let q = Rect::from_center_size(at, vec2((half * 2.0 * zoom) as f32, (height * zoom) as f32));
        s.fill(q, rgba(c, if active { 80 } else { 40 }));
        s.frame(q, pen(2.0), full);
        s.text(q.right_top() + vec2(4.0, 12.0), name, 8.0, false, label);
        q
    };
    if s.rect.expand(8.0).contains(at) {
        let q = [vec2(0.0, -6.0), vec2(6.0, 0.0), vec2(0.0, 6.0), vec2(-6.0, 0.0)].map(|d| at + d);
        s.out.push(Shape::convex_polygon(q.to_vec(), full, Stroke::new(1.5, Color32::from_white_alpha(230))));
        for d in [vec2(3.0, 0.0), vec2(0.0, 3.0)] {
            s.line(at - d, at + d, Pen::Solid(1.0), Color32::from_white_alpha(210));
        }
    }
    rect
}

/// `draw_light_volumes` for one: its box in its light's colour, and its
/// source; with its handles when it is the one selected.
fn light_volume(s: &mut Sheet<'_>, pos: [f64; 3], props: &Map, selected: bool) {
    let (a1, a2) = s.v.kind.axes();
    let c = colour(props, [255; 3]);
    let (lo, hi) = pick::light_volume_box(pos, props);
    let src = pick::light_volume_source(pos, props);
    let (lo, hi) = ([lo[a1], lo[a2]], [hi[a1], hi[a2]]);
    let r = s.box_at(lo, hi);
    let at = s.at([src[a1], src[a2]]);
    if !selected {
        s.frame(r, Pen::Dash(1.0), rgb(c));
        s.disc(at, 4.5, rgba(c, 90), Stroke::new(1.0, rgb(c)));
        return;
    }
    s.frame(r, Pen::Solid(1.5), rgb(c));
    resize_handles(s, lo, hi, 8.0, Color32::WHITE, Color32::WHITE, false);
    s.line(r.center(), at, Pen::Dot(1.0), rgb([255, 220, 0]));
    s.disc(at, 6.0, rgb([255, 220, 0]), Stroke::new(1.0, Color32::BLACK));
    for d in [vec2(6.0, 0.0), vec2(0.0, 6.0)] {
        s.line(at - d, at + d, Pen::Solid(1.0), Color32::BLACK);
    }
}

/// `draw_resize_handles`: a box's eight.
pub(crate) fn resize_handles(s: &mut Sheet<'_>, lo: [f64; 2], hi: [f64; 2], size: f32, fill: Color32, pen: Color32, round: bool) {
    for i in 0..8 {
        let at = s.at(fio_editor::handles::handle_point(fio_editor::handles::handle_sides(i, s.v.kind.y_up()), lo, hi));
        if round {
            s.disc(at, size / 2.0, fill, Stroke::new(1.0, pen));
        } else {
            s.square(at, size, fill, Stroke::new(1.0, pen));
        }
    }
}

/// `_draw_direction_marks`: two arrows across a brush, or crosses or dots
/// for a way through the view.
fn direction_mark(s: &mut Sheet<'_>, r: Rect, mark: DirMark, c: Color32) {
    let (w, h) = (r.width(), r.height());
    let least = w.min(h);
    if least < 12.0 {
        return;
    }
    let o = r.center();
    match mark {
        DirMark::Arrow([dx, dy]) => {
            let d = vec2(dx, dy);
            let across = vec2(-dy, dx);
            let len = (least * 0.35).clamp(8.0, 48.0);
            let spread = across.x.abs() * w * 0.25 + across.y.abs() * h * 0.25;
            for side in [-1.0, 1.0] {
                let m = o + across * spread * side;
                let tip = m + d * len / 2.0;
                s.line(m - d * len / 2.0, tip, Pen::Solid(2.0), c);
                let n = (len * 0.4).min(10.0);
                s.out.push(Shape::convex_polygon(vec![tip, tip - d * n + across * n * 0.5, tip - d * n - across * n * 0.5], c, Stroke::new(1.0, c)));
            }
        }
        _ => {
            let radius = (least * 0.12).clamp(4.0, 12.0);
            for side in [-1.0, 1.0] {
                let m = o + if w >= h { vec2(w * 0.25 * side, 0.0) } else { vec2(0.0, h * 0.25 * side) };
                s.disc(m, radius, Color32::TRANSPARENT, Stroke::new(2.0, c));
                if mark == DirMark::Dot {
                    s.disc(m, radius * 0.3, c, Stroke::NONE);
                } else {
                    let q = radius * 0.7;
                    s.line(m - vec2(q, q), m + vec2(q, q), Pen::Solid(2.0), c);
                    s.line(m - vec2(q, -q), m + vec2(q, -q), Pen::Solid(2.0), c);
                }
            }
        }
    }
}
