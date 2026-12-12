//! Native Fio: loads a shipped map through fio-world, renders its brushes
//! with winit + wgpu, and plays it first-person with the existing
//! fio-physics player on a fixed 60 Hz tick.
//!
//! Controls (Python `logic_player` keys): WASD move, mouse look (click to
//! grab, Esc to release), Space jump, C crouch, Shift sprint. Tab switches
//! between Play and a free-fly camera on the same live world.
//!
//! Flags: `--map PATH`, `--frames N` (exit after N frames, with a pixel
//! readback), `--walk` (hold W, for scripted runs), `--ticks N` (no window:
//! run N physics ticks and print the player's state).

mod gfx;

use fio_app::mapview;
use fio_geometry::{brush::Solve, placement::authored_box};
use fio_render::TransformTable;
use fio_sim::session::{Eye, Held, PlaySession, TICK_DT};
use fio_world::journal::{Cursor, Drained, ALL};
use fio_world::World;
use gfx::{Camera, Gfx};
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Instant;
use winit::application::ApplicationHandler;
use winit::event::{DeviceEvent, DeviceId, ElementState, MouseButton, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{KeyCode, PhysicalKey};
use winit::window::{CursorGrabMode, Window, WindowId};

/// Classic Play's vertical field of view and near plane
/// (`glm.perspective(radians(90), aspect, 0.1, far)`).
const PLAY_FOV: f32 = 90.0;
const PLAY_NEAR: f32 = 0.1;
const FLY_FOV: f32 = 60.0;
const FLY_NEAR: f32 = 1.0;

struct App {
    world: World,
    max_frames: Option<u32>,
    frames: u32,
    walk: bool,
    mesh: mapview::Mesh,
    transforms: TransformTable,
    brush_cursor: Cursor,
    brush_rows: usize,
    brush_epoch: u64,
    session: Option<PlaySession>,
    fly: Camera,
    fly_speed: f32,
    keys: HashSet<KeyCode>,
    grabbed: bool,
    last: Instant,
    window: Option<Arc<Window>>,
    gfx: Option<Gfx>,
}

fn camera_from_eye(e: &Eye) -> Camera {
    // Eye dir (sin a·cos p, sin p, cos a·cos p) == Camera dir
    // (cos y·cos p, sin p, sin y·cos p) for y = pi/2 - a.
    Camera {
        pos: [e.pos[0] as f32, e.pos[1] as f32, e.pos[2] as f32],
        yaw: (std::f64::consts::FRAC_PI_2 - e.angle) as f32,
        pitch: e.pitch as f32,
        fov_y: PLAY_FOV,
        near: PLAY_NEAR,
    }
}

impl App {
    fn grab(&mut self, on: bool) {
        if let Some(w) = &self.window {
            let ok = if on {
                w.set_cursor_grab(CursorGrabMode::Locked)
                    .or_else(|_| w.set_cursor_grab(CursorGrabMode::Confined))
                    .is_ok()
            } else {
                let _ = w.set_cursor_grab(CursorGrabMode::None);
                false
            };
            w.set_cursor_visible(!on);
            self.grabbed = on && ok;
            if on && !ok {
                // No grab on this platform: still look while focused.
                self.grabbed = true;
            }
        }
    }

    fn held(&self) -> Held {
        let k = |c| self.keys.contains(&c);
        Held {
            forward: k(KeyCode::KeyW) || self.walk,
            back: k(KeyCode::KeyS),
            left: k(KeyCode::KeyA),
            right: k(KeyCode::KeyD),
            jump: k(KeyCode::Space),
            crouch: k(KeyCode::KeyC),
            sprint: k(KeyCode::ShiftLeft) || k(KeyCode::ShiftRight),
        }
    }

    fn toggle_play(&mut self) {
        if let Some(s) = self.session.take() {
            let mut cam = camera_from_eye(&s.render_eye());
            cam.fov_y = FLY_FOV;
            cam.near = FLY_NEAR;
            self.fly = cam;
            s.stop(&mut self.world);
            // Stopping Play restores authored poses before the next draw.
            self.transforms.rebuild(&self.world);
            self.sync_world_render_data();
            println!("fio-app: Play stopped; free-fly camera");
        } else {
            self.session = PlaySession::start(&mut self.world);
            match &self.session {
                Some(s) => println!("fio-app: Play started at PlayerStart {:?}", s.start.pos),
                None => println!("fio-app: no PlayerStart; staying in free-fly"),
            }
        }
    }

    /// Drain the brush journal before drawing. Same-topology row edits
    /// refresh just that brush's CPU/GPU ranges; structural changes, overflow,
    /// or a vertex/index-count change use the safe full-rebuild path.
    fn sync_world_render_data(&mut self) {
        let structural = self.brush_rows != self.world.brushes.len()
            || self.brush_epoch != self.world.brush_epoch;
        let journal_changes = self.world.drain_brushes(self.brush_cursor);
        let changed = changed_brush_rows(&self.world, journal_changes);

        if !structural {
            if let Some(rows) = changed {
                if rows.is_empty() {
                    return;
                }
                if mapview::refresh_brush_rows(&mut self.mesh, &self.world, &rows) {
                    for &row in &rows {
                        let handle = self.world.brushes.handle(row);
                        let record = self.world.brushes.record(handle).expect("live brush row");
                        self.transforms
                            .refresh_authored(handle, authored_box(record, &Solve));
                    }
                    if let Some(gfx) = self.gfx.as_mut() {
                        gfx.replace_mesh_rows(&self.mesh, &rows);
                    }
                    return;
                }
            }
        }

        // Adds/removes, lost journal history and topology changes can shift
        // dense slots or ranges. Rebuild both projections as one transaction.
        self.transforms.rebuild(&self.world);
        self.mesh = mapview::build_mesh(&self.world);
        if let Some(gfx) = self.gfx.as_mut() {
            gfx.replace_mesh(&self.mesh);
        }
        self.brush_rows = self.world.brushes.len();
        self.brush_epoch = self.world.brush_epoch;
    }

    fn fly_step(&mut self, dt: f32) {
        let f = self.fly.forward();
        let right = [-f[2], 0.0, f[0]];
        let mut mv = [0.0f32; 3];
        let mut add = |d: [f32; 3], s: f32| (0..3).for_each(|i| mv[i] += d[i] * s);
        let k = |c| self.keys.contains(&c);
        if k(KeyCode::KeyW) {
            add(f, 1.0)
        }
        if k(KeyCode::KeyS) {
            add(f, -1.0)
        }
        if k(KeyCode::KeyD) {
            add(right, 1.0)
        }
        if k(KeyCode::KeyA) {
            add(right, -1.0)
        }
        if k(KeyCode::Space) {
            add([0.0, 1.0, 0.0], 1.0)
        }
        if k(KeyCode::KeyC) {
            add([0.0, 1.0, 0.0], -1.0)
        }
        for i in 0..3 {
            self.fly.pos[i] += mv[i] * self.fly_speed * dt;
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, el: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes().with_title("Fio");
        let window = Arc::new(el.create_window(attrs).expect("create window"));
        self.gfx = Some(Gfx::new(window.clone(), &self.mesh, &self.transforms));
        window.request_redraw();
        self.window = Some(window);
        self.last = Instant::now();
    }

    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, ev: DeviceEvent) {
        if let DeviceEvent::MouseMotion { delta: (dx, dy) } = ev {
            if !self.grabbed || self.window.as_ref().is_some_and(|w| !w.has_focus()) {
                return;
            }
            match self.session.as_mut() {
                Some(s) => s.add_mouse(dx, dy),
                None => {
                    self.fly.yaw += dx as f32 * 0.003;
                    self.fly.pitch = (self.fly.pitch - dy as f32 * 0.003).clamp(-1.5, 1.5);
                }
            }
        }
    }

    fn window_event(&mut self, el: &ActiveEventLoop, _id: WindowId, ev: WindowEvent) {
        match ev {
            WindowEvent::CloseRequested => el.exit(),
            WindowEvent::Resized(s) => {
                if let Some(g) = self.gfx.as_mut() {
                    g.resize(s.width, s.height);
                }
            }
            WindowEvent::Focused(false) => {
                self.keys.clear();
                self.grab(false);
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => self.grab(true),
            WindowEvent::KeyboardInput { event, .. } => {
                if let PhysicalKey::Code(k) = event.physical_key {
                    if event.state == ElementState::Pressed {
                        match k {
                            KeyCode::Escape => self.grab(false),
                            KeyCode::Tab if !event.repeat => self.toggle_play(),
                            _ => {}
                        }
                        self.keys.insert(k);
                    } else {
                        self.keys.remove(&k);
                    }
                }
            }
            WindowEvent::RedrawRequested => {
                let now = Instant::now();
                let elapsed = (now - self.last).as_secs_f64();
                self.last = now;
                let held = self.held();
                let cam = match self.session.as_mut() {
                    Some(s) => {
                        // --frames runs advance one tick per frame so the
                        // scripted result does not depend on the GPU's pace.
                        let dt = if self.max_frames.is_some() {
                            TICK_DT
                        } else {
                            elapsed
                        };
                        s.advance(&mut self.world, dt, held);
                        camera_from_eye(&s.render_eye())
                    }
                    None => {
                        self.fly_step(elapsed.min(0.1) as f32);
                        Camera { ..self.fly }
                    }
                };
                // A journal-triggered rebuild restores authored transforms;
                // publish the live mover poses again before the GPU upload.
                self.sync_world_render_data();
                if let Some(session) = self.session.as_ref() {
                    session.publish_render_table(&self.world, &mut self.transforms);
                }
                self.frames += 1;
                let last = self.max_frames.is_some_and(|n| self.frames >= n);
                let stats = self
                    .gfx
                    .as_mut()
                    .and_then(|g| g.render(&cam, &self.transforms, last));
                if last {
                    if let Some((colours, frac)) = stats {
                        println!("fio-app: readback: {colours} unique colours, {:.1}% pixels differ from corner pixel", frac * 100.0);
                    }
                    if let Some(s) = &self.session {
                        report(s, "final");
                    }
                    println!("fio-app: rendered {} frames, exiting", self.frames);
                    el.exit();
                } else if let Some(w) = &self.window {
                    w.request_redraw();
                }
            }
            _ => {}
        }
    }
}

fn report(s: &PlaySession, label: &str) {
    let p = &s.player;
    println!(
        "fio-app: player {label}: tick {} pos ({:.2}, {:.2}, {:.2}) feet {:.2} vel ({:.2}, {:.2}, {:.2}) on_ground {} ducked {} in_water {} penetration {:.4}",
        s.ticks, p.pos.x, p.pos.y, p.pos.z, s.feet(), p.velocity.x, p.velocity.y, p.velocity.z, p.on_ground, p.ducked, p.in_water, s.penetration()
    );
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut max_frames = None;
    let mut ticks = None;
    let mut walk = false;
    let mut map = "../maps/Simple_Map_Test.json".to_string();
    while let Some(a) = args.next() {
        match a.as_str() {
            "--frames" => {
                max_frames = Some(
                    args.next()
                        .and_then(|v| v.parse().ok())
                        .expect("--frames needs a number"),
                )
            }
            "--ticks" => {
                ticks = Some(
                    args.next()
                        .and_then(|v| v.parse::<u64>().ok())
                        .expect("--ticks needs a number"),
                )
            }
            "--map" => map = args.next().expect("--map needs a path"),
            "--walk" => walk = true,
            other => eprintln!("fio-app: ignoring unknown argument {other}"),
        }
    }
    let mut world = mapview::load_world(&map).unwrap_or_else(|e| {
        eprintln!("fio-app: {e}");
        std::process::exit(1)
    });
    let mesh = mapview::build_mesh(&world);
    let transforms = TransformTable::from_world(&world);
    let brush_cursor = world.subscribe_brushes(ALL);
    let brush_rows = world.brushes.len();
    let brush_epoch = world.brush_epoch;
    println!(
        "fio-app: map {map}: {} brushes ({} drawn), {} things, {} vertices, {} indices ({} triangles)",
        mesh.brushes_total,
        mesh.brushes_drawn,
        world.things.len(),
        mesh.vertices.len(),
        mesh.indices.len(),
        mesh.indices.len() / 3
    );
    let session = PlaySession::start(&mut world);
    match &session {
        Some(s) => {
            println!(
                "fio-app: Play at PlayerStart {:?} (angle {}), {} collision rows, kill height {}",
                s.start.pos,
                s.start.angle,
                s.grid.len(),
                s.kill_height
            );
            report(s, "spawn");
        }
        None => println!("fio-app: no PlayerStart; free-fly camera from map bounds"),
    }

    if let Some(n) = ticks {
        let Some(mut s) = session else {
            eprintln!("fio-app: --ticks needs a map with a PlayerStart");
            std::process::exit(1)
        };
        let held = Held {
            forward: walk,
            ..Default::default()
        };
        let mut worst = 0.0f64;
        for i in 0..n {
            s.tick(&mut world, held);
            worst = worst.max(s.penetration());
            if (i + 1) % 60 == 0 || i + 1 == n {
                report(&s, "tick");
            }
        }
        println!("fio-app: {n} ticks, worst penetration {worst:.4}");
        return;
    }

    let (lo, hi) = mesh.bounds;
    let centre: Vec<f64> = (0..3).map(|k| (lo[k] + hi[k]) * 0.5).collect();
    let ext = (0..3).map(|k| hi[k] - lo[k]).fold(1.0f64, f64::max);
    let fly = Camera {
        pos: [
            centre[0] as f32,
            (centre[1] + ext * 0.5) as f32,
            (centre[2] + ext) as f32,
        ],
        yaw: -std::f32::consts::FRAC_PI_2,
        pitch: 0.0,
        fov_y: FLY_FOV,
        near: FLY_NEAR,
    };
    let el = EventLoop::new().expect("event loop");
    el.set_control_flow(ControlFlow::Poll);
    let mut app = App {
        world,
        max_frames,
        frames: 0,
        walk,
        mesh,
        transforms,
        brush_cursor,
        brush_rows,
        brush_epoch,
        session,
        fly,
        fly_speed: (ext as f32 / 10.0).clamp(50.0, 2000.0),
        keys: HashSet::new(),
        grabbed: false,
        last: Instant::now(),
        window: None,
        gfx: None,
    };
    el.run_app(&mut app).expect("run");
}

fn changed_brush_rows(world: &World, changes: Drained) -> Option<Vec<usize>> {
    let Drained::Rows(changes) = changes else {
        return None;
    };
    let mut rows = Vec::with_capacity(changes.len());
    for (slot, _) in changes {
        rows.push(world.brushes.slot_row(slot)?);
    }
    rows.sort_unstable();
    rows.dedup();
    Some(rows)
}

#[cfg(test)]
mod tests {
    use super::changed_brush_rows;
    use fio_world::journal::{Drained, ALL};
    use fio_world::World;

    #[test]
    fn brush_journal_resolves_and_deduplicates_live_rows() {
        let level = fio_json::parse(
            r#"{"brushes":[
                {"id":"brush-a","pos":[0,0,0],"size":[8,8,8]},
                {"id":"brush-b","pos":[32,0,0],"size":[8,8,8]}
            ],"things":[]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&level).unwrap();
        let cursor = world.subscribe_brushes(ALL);
        let brush = world.brushes.handle(1);

        assert!(world.set_brush_field(
            brush,
            "pos",
            fio_json::Value::vec3([40.0, 0.0, 0.0]),
        ));
        assert!(world.set_brush_field(
            brush,
            "size",
            fio_json::Value::vec3([16.0, 8.0, 8.0]),
        ));
        let changes = world.drain_brushes(cursor);
        assert_eq!(changed_brush_rows(&world, changes), Some(vec![1]));
    }

    #[test]
    fn deleted_rows_and_journal_overflow_require_full_rebuild() {
        let level = fio_json::parse(
            r#"{"brushes":[{"id":"brush-a","pos":[0,0,0],"size":[8,8,8]}],"things":[]}"#,
        )
        .unwrap();
        let mut world = World::from_level(&level).unwrap();
        let cursor = world.subscribe_brushes(ALL);
        let brush = world.brushes.handle(0);
        assert!(world.remove_brush(brush).is_some());

        let changes = world.drain_brushes(cursor);
        assert_eq!(changed_brush_rows(&world, changes), None);
        assert_eq!(changed_brush_rows(&world, Drained::Overflow), None);
    }

    #[test]
    fn entity_only_changes_do_not_appear_in_brush_journal() {
        let level = fio_json::parse(r#"{"brushes":[],"things":[]}"#).unwrap();
        let mut world = World::from_level(&level).unwrap();
        let cursor = world.subscribe_brushes(ALL);
        let thing = fio_json::parse(
            r#"{"type":"light","pos":[0,0,0],"properties":{}}"#,
        )
        .unwrap();
        world.add_thing_record(thing.as_object().unwrap());

        let changes = world.drain_brushes(cursor);
        assert_eq!(changed_brush_rows(&world, changes), Some(vec![]));
    }
}
