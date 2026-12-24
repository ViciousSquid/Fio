//! What the editor does over a large map at each edit, mouse move and frame,
//! timed (not a comparison with Python). Ignored by default: run with
//! `cargo test --release -p fio-app --bin fio-app editor_cost -- --ignored --nocapture --test-threads=1`.
//! `FIO_MAP`: another map than Office_1970s; `FIO_SPANS=1`: each frame's
//! stages as the profiler names them.

use crate::{headless_app, App};
use egui::{pos2, vec2, Event, Rect};
use fio_editor::{Command, Editor, ViewKind};
use fio_json::Value;
use fio_math::DVec3;
use fio_world::ObjectRef;
use std::collections::BTreeMap;
use std::time::Instant;

struct Bench {
    app: App,
    ctx: egui::Context,
    time: f64,
    /// Each frame's scene sync, UI and edits, in ms.
    took: Vec<[f64; 3]>,
}

impl Bench {
    fn new() -> Bench {
        let name = std::env::var("FIO_MAP").unwrap_or("Office_1970s".into());
        let root = fio_sim::assets::default_project_root();
        let ed = Editor::open(
            &root.join(format!("maps/{name}.json")),
            fio_editor::default_registry(Some(&root)),
            fio_entities::EntityContext::deterministic(),
        )
        .unwrap();
        println!(
            "{name}: {} brushes, {} things",
            ed.world.brushes.len(),
            ed.world.things.len()
        );
        let dir = std::env::temp_dir().join(format!("fio-editor-cost-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = egui::Context::default();
        crate::qt::install_fonts(&ctx, &root, 9.0);
        let mut b = Bench {
            app: headless_app(ed, dir),
            ctx,
            time: 0.0,
            took: Vec::new(),
        };
        b.app.egui_ctx = b.ctx.clone();
        for _ in 0..20 {
            b.frame(vec![]);
        }
        b
    }

    fn frame(&mut self, events: Vec<Event>) {
        self.time += 0.02;
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1920.0, 1200.0));
        let input = egui::RawInput {
            screen_rect: Some(screen),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let mut at = Instant::now();
        let mut lap = || {
            let ms = at.elapsed().as_secs_f64() * 1e3;
            at = Instant::now();
            ms
        };
        self.app.sync_scene();
        let sync = lap();
        let app = &mut self.app;
        self.ctx
            .run_ui(input, |ui| app.draw_ui(ui))
            .textures_delta
            .clear();
        let ui = lap();
        self.app.sim_home();
        let edits = lap();
        self.took.push([sync, ui, edits]);
    }

    /// `n` frames, each after what `f` does.
    fn run(&mut self, what: &str, n: usize, mut f: impl FnMut(&mut Bench, usize) -> Vec<Event>) {
        for i in 0..4 {
            let events = f(self, i);
            self.frame(events);
        }
        self.took.clear();
        let spans = std::env::var_os("FIO_SPANS").is_some();
        let _ = fio_prof::take();
        fio_prof::set_enabled(spans);
        for i in 0..n {
            let events = f(self, i + 4);
            self.frame(events);
        }
        fio_prof::set_enabled(false);
        let mid = |g: &dyn Fn(&[f64; 3]) -> f64| {
            let mut v: Vec<f64> = self.took.iter().map(g).collect();
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        println!(
            "{what:44} sync {:7.3}  ui {:7.3}  edits {:7.3}  all {:7.3} ms",
            mid(&|t| t[0]),
            mid(&|t| t[1]),
            mid(&|t| t[2]),
            mid(&|t| t.iter().sum())
        );
        let mut by: BTreeMap<(u32, &str), f64> = BTreeMap::new();
        for t in fio_prof::take() {
            for s in t.spans {
                *by.entry((t.order, s.name)).or_default() +=
                    (s.end_ns - s.start_ns) as f64 / 1e6 / n as f64;
            }
        }
        let mut by: Vec<_> = by.into_iter().filter(|(_, ms)| *ms > 0.05).collect();
        by.sort_by(|a, b| b.1.total_cmp(&a.1));
        for ((thread, name), ms) in by.into_iter().take(24) {
            println!("        {thread:3} {name:36} {ms:7.3}");
        }
    }

    fn brush(&self, i: usize) -> fio_world::Handle {
        self.app.ed.world.brushes.handle(i)
    }
}

/// The middle of `n` timings of `f`, in ms.
fn each(what: &str, n: usize, mut f: impl FnMut(usize)) {
    let mut v: Vec<f64> = (0..n)
        .map(|i| {
            let at = Instant::now();
            f(i);
            at.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    v.sort_by(f64::total_cmp);
    println!(
        "{what:44} {:9.4} ms (worst {:.4})",
        v[v.len() / 2],
        v[v.len() - 1]
    );
}

#[test]
#[ignore = "a measurement"]
fn editor_cost_frames() {
    let mut b = Bench::new();
    let still = |_: &mut Bench, _: usize| vec![];
    let ed = &b.app.ed;
    let free = |r: &usize| !ed.is_locked(ObjectRef::Brush(ed.world.brushes.handle(*r)));
    let row = (0..ed.world.brushes.len()).rev().find(free).unwrap();
    let h = b.brush(row);
    // A property nothing in the lists shows, then a name.
    let note = |b: &mut Bench, i: usize| {
        b.app.edit(Command::SetBrushField {
            brush: h,
            key: "note".into(),
            value: Value::Int(i as i64),
        });
        vec![]
    };
    let name = |b: &mut Bench, i: usize| {
        b.app.edit(Command::SetBrushField {
            brush: h,
            key: "name".into(),
            value: Value::Str(format!("wall {i}")),
        });
        vec![]
    };
    let fly = |b: &mut Bench, i: usize| {
        b.app.cam.pos[0] += 20.0;
        b.app.cam.yaw += 0.01 * (i % 7) as f32;
        vec![]
    };
    b.app.ui.console_tab = false;
    b.run("at rest", 120, still);
    b.run("flying", 120, fly);
    b.run("a property an edit", 60, note);
    b.run("a name an edit", 60, name);
    b.app.ui.outline.sort = fio_app::hierarchy::Sort::Alphabetical;
    b.run("a property an edit, A to Z", 60, note);
    b.run("a name an edit, A to Z", 60, name);
    b.app.ui.outline.sort = fio_app::hierarchy::Sort::Default;
    b.app.ui.filter = "light".into();
    b.run("a property an edit, a search typed", 60, note);
    b.run("a letter of a search a frame", 60, |b, i| {
        b.app.ui.filter = ["l", "li", "lig", "ligh"][i % 4].into();
        vec![]
    });
    b.app.ui.filter.clear();
    b.app.ui.console_tab = true;
    b.run("the console, at rest", 60, still);
    b.run("the console, a property an edit", 60, note);
    b.app.ui.console_tab = false;
    b.run("another object selected a frame", 60, |b, i| {
        let w = &b.app.ed.world;
        let o = if i % 2 == 0 {
            ObjectRef::Brush(w.brushes.handle(i * 31))
        } else {
            ObjectRef::Thing(w.things.handle(i * 31))
        };
        b.app.edit(Command::Select(vec![o]));
        vec![]
    });
    b.app.edit(Command::Select(vec![ObjectRef::Brush(h)]));
    b.run("a property an edit, of the one selected", 60, note);
    b.run("one selected, at rest", 60, still);
    b.run("one selected, flying", 60, fly);
    // (As the pointer drags it in the Top view.)
    let at = b.app.ed.world.brushes.pos[row];
    assert!(b
        .app
        .ed
        .drag_begin(ViewKind::Top, ObjectRef::Brush(h), [at.x, at.z]));
    b.run("dragging a brush", 60, |b, i| {
        b.app.ed.drag_to([at.x + 16.0 * i as f64, at.z]);
        vec![]
    });
    b.app.ed.drag_end();
    let things: Vec<ObjectRef> = (0..b.app.ed.world.things.len())
        .step_by(7)
        .map(|r| ObjectRef::Thing(b.app.ed.world.things.handle(r)))
        .filter(|o| !b.app.ed.is_locked(*o))
        .take(200)
        .collect();
    let ObjectRef::Thing(first) = things[0] else {
        unreachable!()
    };
    let p = b.app.ed.world.things.pos[b.app.ed.world.things.row(first).unwrap()];
    b.app.edit(Command::Select(things.clone()));
    b.frame(vec![]);
    assert!(b.app.ed.drag_begin(ViewKind::Top, things[0], [p.x, p.z]));
    {
        b.run("dragging 200 things", 60, |b, i| {
            b.app.ed.drag_to([p.x + 16.0 * i as f64, p.z]);
            vec![]
        });
        b.app.ed.drag_end();
    }
    b.app.edit(Command::Select(vec![]));
    b.run("the pointer over the window", 200, |_, i| {
        vec![Event::PointerMoved(pos2(
            300.0 + 7.0 * i as f32,
            200.0 + 4.0 * i as f32,
        ))]
    });
    b.app.collision.vis = fio_app::collision::VisMode::All;
    b.run("every collision shape shown, at rest", 30, still);
    b.run("every collision shape shown, an edit", 30, note);
}

#[test]
#[ignore = "a measurement"]
fn editor_cost_calls() {
    let mut b = Bench::new();
    let (lo, hi) =
        (b.app.ed.world.brushes.pos.iter()).fold(([f64::MAX; 3], [f64::MIN; 3]), |(lo, hi), p| {
            let p = p.to_array();
            (
                std::array::from_fn(|k| lo[k].min(p[k])),
                std::array::from_fn(|k| hi[k].max(p[k])),
            )
        });
    let at = |i: usize, s: usize| {
        DVec3::from_array(std::array::from_fn(|k| {
            lo[k] + (hi[k] - lo[k]) * ((i * [37, 11, 53][k] + s * 29) % 97) as f64 / 97.0
        }))
    };
    let ray = |i: usize| {
        (
            at(i, 1),
            (at(i, 2) - at(i, 1)) / (at(i, 2) - at(i, 1)).length(),
        )
    };
    each("the surface under the pointer", 60, |i| {
        let (o, d) = ray(i);
        std::hint::black_box(b.app.surface_at(o, d));
    });
    each("  its brushes alone", 60, |i| {
        let (o, d) = ray(i);
        std::hint::black_box(fio_editor::decal_edit::brush_surface(
            &b.app.ed.world,
            o,
            d,
            |_| false,
        ));
    });
    each("  the nearest object of a ray", 60, |i| {
        let (o, d) = ray(i);
        std::hint::black_box(fio_editor::pick::pick_ray_indexed(
            &b.app.ed.world,
            &b.app.ed.bounds,
            o,
            d,
            |_| false,
        ));
    });
    each("what a 2D click may take", 60, |i| {
        let p = at(i, 3);
        let ed = &mut b.app.ed;
        std::hint::black_box(fio_editor::pick::candidates_2d_indexed(
            &ed.world,
            &ed.shapes,
            &mut ed.bounds,
            ViewKind::Top,
            [p.x, p.z],
            12.0,
            |_| false,
        ));
    });
    each("the wires of an object", 20, |i| {
        std::hint::black_box(fio_app::view_links::wires_of(
            &b.app.ed.world,
            ObjectRef::Brush(b.brush(i)),
        ));
    });
    for n in [1, 100, 1000, 4000] {
        let ed = &mut b.app.ed;
        let all: Vec<ObjectRef> = (0..ed.world.brushes.len())
            .step_by(2)
            .map(|r| ObjectRef::Brush(ed.world.brushes.handle(r)))
            .take(n)
            .collect();
        let things: Vec<ObjectRef> = (0..ed.world.things.len())
            .step_by(2)
            .map(|r| ObjectRef::Thing(ed.world.things.handle(r)))
            .filter(|o| !ed.is_locked(*o))
            .take(n)
            .collect();
        for (what, all) in [("brushes", all), ("things", things)] {
            println!("{} {what}:", all.len());
            ed.set_selection(all);
            each("  deleted", 1, |_| assert!(ed.delete_selection() > 0));
            each("  undone", 1, |_| assert!(ed.undo()));
            each("  redone", 1, |_| assert!(ed.redo()));
            assert!(ed.undo());
        }
    }
}
