//! The journal-driven scene must always draw exactly what a from-scratch
//! build draws, re-solve only the brushes an edit touched, and upload only
//! the sub-ranges that changed.

use fio_app::mapview::build_mesh;
use fio_app::scene::{Scene, Uploads};
use fio_editor::{Arrow, Editor, Mods, Tool, ViewKind};
use fio_entities::EntityContext;
use fio_sim::entity_rows::{render_kind, KIND_MODEL, KIND_SPRITE};

fn editor(map: &str) -> Editor {
    let path = format!("{}/../../../maps/{map}", env!("CARGO_MANIFEST_DIR"));
    Editor::open(
        &path,
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
    )
    .expect("open")
}

type Tri = Vec<u32>;

fn key(t: &[fio_app::mapview::Vertex; 3]) -> Tri {
    t.iter().flatten().map(|f| f.to_bits()).collect()
}

fn bits<const N: usize>(x: &[f32; N]) -> Vec<u32> {
    x.iter().map(|f| f.to_bits()).collect()
}

/// Everything the scene draws, layout-independent: the 3D triangles and,
/// per 2D view, the fill triangles and the segments, each sorted.
fn sorted(s: &Scene) -> Vec<Vec<Tri>> {
    let mut out = vec![s.triangles().iter().map(key).collect::<Vec<_>>()];
    for v in 0..3 {
        let (fills, segs) = s.view_2d(v);
        out.push(
            fills
                .iter()
                .map(|t| t.iter().flat_map(bits).collect())
                .collect(),
        );
        out.push(segs.iter().map(bits).collect());
    }
    for x in &mut out {
        x.sort();
    }
    out
}

fn same_as_fresh(s: &Scene, ed: &mut Editor) {
    let mut f = Scene::new();
    f.sync(&mut ed.world, &ed.selection);
    assert!(
        sorted(s) == sorted(&f),
        "incremental scene differs from a fresh build"
    );
}

/// Elements to upload across every pool; None when any pool is a full upload.
fn upload_len(s: &mut Scene) -> Option<usize> {
    let p = &mut s.pools;
    let solid = [
        p.tris.take_uploads(),
        p.faces.take_uploads(),
        p.objects.take_uploads(),
    ];
    let ups = solid
        .into_iter()
        .chain(p.fills.iter_mut().map(|x| x.take_uploads()))
        .chain(p.segs.iter_mut().map(|x| x.take_uploads()))
        .chain(p.overlay.iter_mut().map(|x| x.take_uploads()))
        .collect::<Vec<_>>();
    let mut n = 0;
    for u in ups {
        match u {
            Uploads::None => {}
            Uploads::Full => return None,
            Uploads::Ranges(r) => n += r.iter().map(|r| r.len()).sum::<usize>(),
        }
    }
    Some(n)
}

fn tris_upload(s: &mut Scene) -> Option<usize> {
    match s.pools.tris.take_uploads() {
        Uploads::None => Some(0),
        Uploads::Full => None,
        Uploads::Ranges(r) => Some(r.iter().map(|r| r.len()).sum()),
    }
}

#[test]
fn incremental_scene_matches_full_build() {
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    assert!(s.sync(&mut ed.world, &ed.selection));
    assert!(upload_len(&mut s).is_none(), "first build is a full upload");
    let n = ed.world.brushes.len();
    assert_eq!(s.rebuilt_last, n);
    // Brush triangles equal the viewer's whole-map mesh; each thing the
    // sprite and model passes do not draw adds a 12-triangle marker box.
    let full = build_mesh(&ed.world);
    s.sync_entities(&ed.world, None, [0.0; 3]);
    let things = ed.world.things.len();
    let kind = |r: usize| render_kind(s.entities.class_bits(r), false, true);
    let sprites = (0..things).filter(|&r| kind(r) & KIND_SPRITE != 0).count();
    let drawn = (0..things)
        .filter(|&r| kind(r) & (KIND_SPRITE | KIND_MODEL) != 0)
        .count();
    assert!(
        sprites > 0 && drawn > sprites,
        "Office_Floor has sprite and model things"
    );
    assert_eq!(
        s.triangles().len(),
        full.indices.len() / 3 + 12 * (things - drawn)
    );

    // No change: nothing re-solved, nothing to upload.
    assert!(!s.sync(&mut ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 0);
    assert_eq!(upload_len(&mut s), Some(0));
    let gen = s.generation;
    assert!(!s.sync(&mut ed.world, &ed.selection));
    assert_eq!(s.generation, gen, "idle frames do not invalidate the views");

    // Draw a brush: exactly one re-solved; the upload is that brush only.
    ed.press_2d(
        ViewKind::Top,
        Tool::Brush,
        [5000.0, 5000.0],
        Mods::default(),
        1.0,
    );
    ed.move_2d([5100.0, 5100.0]);
    assert!(ed.release_2d(Mods::default(), 1.0));
    assert!(s.sync(&mut ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 1);
    let t = tris_upload(&mut s).expect("ranges");
    assert_eq!(t, 36, "one box brush: 12 triangles");
    // Its six faces' rows and its own. 2D: a rectangle per view (2 fill
    // triangles, 4 outline segments), and the new brush is selected: its
    // outline again in the overlay.
    let rest = upload_len(&mut s).expect("ranges");
    assert_eq!(rest, 6 + 1 + 3 * (6 + 4 + 4));
    same_as_fresh(&s, &mut ed);

    // Nudge the selected new brush: one re-solved, rewritten in place.
    let len_before = s.pools.tris.data.len();
    assert!(ed.nudge(ViewKind::Top, Arrow::Right, false));
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.rebuilt_last, 1);
    assert_eq!(s.pools.tris.data.len(), len_before, "in place");
    same_as_fresh(&s, &mut ed);

    // Selection change alone: its row in the 3D tables, nothing re-solved;
    // the deselected brush's outline returns to the plain pen.
    let segs_before = s.pools.segs[0].data.len();
    upload_len(&mut s);
    ed.set_selection([]);
    assert!(s.sync(&mut ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 0);
    assert_eq!(s.pools.segs[0].data.len(), segs_before);
    assert_eq!(upload_len(&mut s), Some(1 + 3 * (6 + 4 + 4)));
    assert!(
        s.pools
            .overlay
            .iter()
            .all(|p| p.data.iter().all(|g| g[8] == 0.0)),
        "overlay emptied"
    );
    same_as_fresh(&s, &mut ed);
    assert!(
        s.view_2d(0)
            .1
            .iter()
            .all(|g| g[8].abs() == 1.0 || g[0] == g[2] && g[1] == g[3]),
        "no 2px outline left (a dashed pen is -1)"
    );

    // Undo twice (nudge, draw): back to the loaded map.
    assert!(ed.undo() && ed.undo());
    s.sync(&mut ed.world, &ed.selection);
    same_as_fresh(&s, &mut ed);
    assert_eq!(ed.world.brushes.len(), n);

    // Redo the draw; delete a loaded brush; undo the delete.
    assert!(ed.redo());
    s.sync(&mut ed.world, &ed.selection);
    same_as_fresh(&s, &mut ed);
    let h = ed.world.brushes.handle(3);
    ed.set_selection([fio_world::ObjectRef::Brush(h)]);
    ed.delete_selection();
    s.sync(&mut ed.world, &ed.selection);
    same_as_fresh(&s, &mut ed);
    assert!(ed.undo());
    s.sync(&mut ed.world, &ed.selection);
    same_as_fresh(&s, &mut ed);
}

#[test]
fn bounds_follow_moves() {
    let mut ed = editor("Simple_Map_Test.json");
    ed.refresh_bounds();
    let h = ed.world.brushes.handle(0);
    let (lo, _) = ed.bounds.bounds(h).unwrap();
    let x0 = ed.world.brushes.pos[0].x;
    ed.set_selection([fio_world::ObjectRef::Brush(h)]);
    assert!(ed.nudge(ViewKind::Top, Arrow::Right, false));
    ed.refresh_bounds();
    assert_eq!(ed.bounds.refreshed_last, 1);
    let (lo2, _) = ed.bounds.bounds(h).unwrap();
    let dx = ed.world.brushes.pos[0].x - x0;
    assert!(dx > 0.0);
    assert!(
        (lo2[0] - lo[0] - dx).abs() < 1e-9,
        "{lo:?} -> {lo2:?} (dx {dx})"
    );
}

/// A scene built with `mask` from scratch.
fn fresh_filtered(ed: &mut Editor, mask: u32) -> Scene {
    let mut f = Scene::new();
    f.set_filter_mask(mask);
    f.sync(&mut ed.world, &ed.selection);
    f
}

#[test]
fn filters_hide_without_re_solving() {
    use fio_app::filters::{brush_group, group};
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let all = sorted(&s);
    upload_len(&mut s);

    // Hide world brushes and lights: nothing re-solved, the same as a
    // fresh build with those filters, and the filtered set names them.
    let mask = 1 << group::WORLD | 1 << group::LIGHTS;
    let gen = s.generation;
    assert!(s.set_filter_mask(mask));
    assert!(!s.set_filter_mask(mask), "unchanged");
    assert!(s.generation > gen);
    let rebuilt = s.rebuilt_total;
    assert!(!s.sync(&mut ed.world, &ed.selection));
    assert_eq!(s.rebuilt_total, rebuilt, "nothing re-solved");
    assert!(
        upload_len(&mut s).is_some_and(|n| n > 0),
        "ranges, not a full upload"
    );
    assert!(sorted(&s) == sorted(&fresh_filtered(&mut ed, mask)));
    let world_brushes = (0..ed.world.brushes.len())
        .filter(|&r| brush_group(&ed.world.brushes.records[r]) == group::WORLD)
        .count();
    assert!(world_brushes > 0);
    let brushes = s
        .filtered
        .iter()
        .filter(|o| matches!(o, fio_world::ObjectRef::Brush(_)))
        .count();
    assert_eq!(brushes, world_brushes);
    assert!(sorted(&s) != all);

    // A new world brush drawn while world brushes are hidden is hidden too.
    let v = s.filtered_version;
    ed.press_2d(
        ViewKind::Top,
        Tool::Brush,
        [5000.0, 5000.0],
        Mods::default(),
        1.0,
    );
    ed.move_2d([5100.0, 5100.0]);
    assert!(ed.release_2d(Mods::default(), 1.0));
    s.sync(&mut ed.world, &ed.selection);
    assert!(s.filtered_version > v);
    assert!(s.filtered.contains(&ed.selection[0]));
    assert!(sorted(&s) == sorted(&fresh_filtered(&mut ed, mask)));

    // Deleting it drops it from the filtered set.
    ed.delete_selection();
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(
        s.filtered
            .iter()
            .filter(|o| matches!(o, fio_world::ObjectRef::Brush(_)))
            .count(),
        world_brushes
    );

    // Show all (as Play does): exactly the unfiltered drawing again.
    let before = s.rebuilt_total;
    assert!(s.set_filter_mask(0));
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.rebuilt_total, before, "nothing re-solved");
    assert!(s.filtered.is_empty());
    same_as_fresh(&s, &mut ed);
}

#[test]
fn picking_skips_filtered_objects() {
    use fio_editor::pick;
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    s.set_filter_mask(1 << fio_app::filters::group::WORLD);
    s.sync(&mut ed.world, &ed.selection);
    ed.view_hidden = s.filtered.clone();
    ed.refresh_bounds();
    // A marquee over everything selects no hidden object.
    let mut idx = std::mem::take(&mut ed.bounds);
    let hits = pick::objects_in_rect_indexed(
        &ed.world,
        &mut idx,
        ViewKind::Top,
        [-1e6, -1e6],
        [1e6, 1e6],
        false,
        |o| ed.view_hidden.contains(&o),
    );
    assert!(!hits.is_empty());
    assert!(hits.iter().all(|o| !ed.view_hidden.contains(o)));
    let all = pick::objects_in_rect_indexed(
        &ed.world,
        &mut idx,
        ViewKind::Top,
        [-1e6, -1e6],
        [1e6, 1e6],
        false,
        |_| false,
    );
    assert_eq!(all.len(), hits.len() + ed.view_hidden.len());
}

#[test]
fn nodraw_faces_are_tagged_and_filtered_by_the_renderer() {
    use fio_app::filters::group;
    use fio_app::mapview::FACE_NODRAW;
    for map in ["_SHOWCASE.json", "MonsterTest.json"] {
        let mut ed = editor(map);
        let mut s = Scene::new();
        s.sync(&mut ed.world, &ed.selection);
        // Nodraw faces are in the mesh while editing, tagged for the
        // renderer to drop; every other face is untagged.
        let tris = s.triangles();
        let tagged = tris
            .iter()
            .filter(|t| t.iter().all(|v| v[9] == FACE_NODRAW))
            .count();
        assert!(tagged > 0, "{map}: nodraw faces drawn while editing");
        assert!(
            tris.iter().all(|t| t.iter().all(|v| v[9] == t[0][9])),
            "{map}: one tag per face"
        );

        // Filter > Nodraw off: no geometry is re-solved; only brushes with
        // nothing but nodraw faces leave the scene (and picking), and the
        // walls with a few nodraw faces stay.
        let rebuilt = s.rebuilt_total;
        assert!(s.set_filter_mask(1 << group::NODRAW));
        s.sync(&mut ed.world, &ed.selection);
        assert_eq!(s.rebuilt_total, rebuilt, "{map}: nothing re-solved");
        let only_nodraw = (0..ed.world.brushes.len())
            .filter(|&r| {
                fio_geometry::faces::solid_tool_kind(&ed.world.brushes.records[r]) == Some("nodraw")
            })
            .count();
        let brushes = s
            .filtered
            .iter()
            .filter(|o| matches!(o, fio_world::ObjectRef::Brush(_)))
            .count();
        assert!(brushes <= only_nodraw, "{map}: {brushes} > {only_nodraw}");
        eprintln!("{map}: {tagged} nodraw triangles, {brushes} nodraw-only brushes hidden");
        assert!(s.set_filter_mask(0));
        assert!(s.filtered.is_empty());
    }
}

/// The 3D view culls back faces, as Classic does: every triangle, brush
/// face or entity marker, must turn counter-clockwise seen from outside.
#[test]
fn triangles_wind_counter_clockwise_from_outside() {
    let mut markers = 0;
    for map in [
        "conference_room.json",
        "DevTest.json",
        "Angled_Brush_Test.json",
        "Office_Floor.json",
    ] {
        let mut ed = editor(map);
        let mut s = Scene::new();
        s.sync(&mut ed.world, &ed.selection);
        let (mut ccw, mut cw, mut ccw_u, mut cw_u) = (0, 0, 0, 0);
        for t in s.triangles() {
            let p = |i: usize| [t[i][0] as f64, t[i][1] as f64, t[i][2] as f64];
            let (a, b, c) = (p(0), p(1), p(2));
            let e1 = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let e2 = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                e1[1] * e2[2] - e1[2] * e2[1],
                e1[2] * e2[0] - e1[0] * e2[2],
                e1[0] * e2[1] - e1[1] * e2[0],
            ];
            let d = n[0] * t[0][3] as f64 + n[1] * t[0][4] as f64 + n[2] * t[0][5] as f64;
            let unlit = t[0][9] > 1.5;
            match (d > 0.0, unlit) {
                (true, false) => ccw += 1,
                (false, false) => cw += 1,
                (true, true) => ccw_u += 1,
                (false, true) => cw_u += 1,
            }
        }
        assert!(ccw > 0, "{map}");
        markers += ccw_u;
        assert_eq!(
            (cw, cw_u),
            (0, 0),
            "{map}: clockwise brush / marker triangles"
        );
    }
    // Models and sprites draw in their own passes, and Glow brushes are
    // lit (`draw_glow_brushes`): these maps may hold no unlit box at all;
    // any there is must wind the same way (checked above).
    let _ = markers;
}

/// The scene build derives brushes on the worker pool: one thread and
/// four give the same triangles and bounds, bit for bit.
#[test]
fn the_scene_build_does_not_depend_on_the_core_count() {
    let build = |n: usize| {
        fio_par::with_threads(n, || {
            let mut ed = editor("Office_Floor.json");
            let mut s = Scene::new();
            s.sync(&mut ed.world, &ed.selection);
            let tris: Vec<Tri> = s.triangles().iter().map(key).collect();
            let b = s.bounds;
            (tris, [b.0, b.1].map(|v| v.map(f64::to_bits)))
        })
    };
    assert_eq!(build(1), build(4));
}

#[test]
fn visgroups_and_the_cordon_hide_by_id_and_place() {
    use fio_app::filters::ViewFilters;
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let mut f = ViewFilters::default();
    assert!(s.set_filters(Some(&f)));
    assert!(!s.set_filters(Some(&f)), "the same version");
    assert!(s.filtered.is_empty());

    // A hidden visgroup of one brush and one entity: those two, by UUID.
    let (b, t) = (ed.world.brushes.handle(0), ed.world.things.handle(0));
    let ids = [
        ed.world.brushes.ids[0].to_string(),
        ed.world.things.ids[0].to_string(),
    ];
    let g = f.add_visgroup("Visgroup 1", ids);
    assert!(s.set_filters(Some(&f)));
    assert!(s.filtered.is_empty(), "shown");
    f.set_visgroup_visible(g, false);
    let rebuilt = s.rebuilt_total;
    s.set_filters(Some(&f));
    assert_eq!(s.rebuilt_total, rebuilt, "nothing re-derived");
    let want: std::collections::HashSet<_> = [
        fio_world::ObjectRef::Brush(b),
        fio_world::ObjectRef::Thing(t),
    ]
    .into();
    assert_eq!(s.filtered, want);

    // The cordon round the first entity: it shows, a far one does not.
    f.set_visgroup_visible(g, true);
    let p = ed.world.things.pos[0];
    f.set_cordon(
        Some(true),
        Some([p.x - 1.0, p.y - 1.0, p.z - 1.0]),
        Some([p.x + 1.0, p.y + 1.0, p.z + 1.0]),
    );
    s.set_filters(Some(&f));
    assert!(!s.filtered.contains(&fio_world::ObjectRef::Thing(t)));
    assert!(s.filtered.len() > 1, "the rest is outside");
    // A brush reaching into the box shows.
    for r in 0..ed.world.brushes.len() {
        let (lo, hi) = fio_editor::pick::brush_bounds(&ed.world.brushes.records[r]);
        let touches = f.cordon.touches_box(lo, hi);
        assert_eq!(
            s.filtered
                .contains(&fio_world::ObjectRef::Brush(ed.world.brushes.handle(r))),
            !touches
        );
    }
    // Play: everything.
    assert!(s.set_filters(None));
    assert!(s.filtered.is_empty());
}

/// The sky cycle reaches the renderer through the scene's look and light
/// rows, only when they change (`engine.sky_cycle` as `qt_game_view` reads
/// `render_state.sky_cycle`): conference_room's cycle in Play, then Stop
/// gives the map's own look back.
#[test]
fn the_sky_cycle_reaches_the_look_and_the_lights_only_on_a_change() {
    use fio_app::hd::Look;
    use fio_sim::session::{Held, PlaySession};
    let mut ed = editor("conference_room.json");
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    s.sync_look(&ed.world, None);
    let map_look = Look::new(&fio_sim::hd_sky::map_sky(&ed.world), None);
    assert_eq!(s.look, map_look);
    let (look0, lights0) = (s.look_version, s.lights_version);
    // An idle frame changes nothing.
    s.sync(&mut ed.world, &ed.selection);
    assert!(!s.sync_look(&ed.world, None));
    assert_eq!((s.look_version, s.lights_version), (look0, lights0));

    let mut play = PlaySession::start(&mut ed.world).expect("play");
    let mut looks = 0;
    let mut tinted = false;
    let ticks = 600;
    for _ in 0..ticks {
        play.tick(&mut ed.world, Held::default());
        s.sync(&mut ed.world, &ed.selection);
        if s.sync_look(&ed.world, Some(&play)) {
            looks += 1;
            let frame = play.sky_cycle.frame().unwrap();
            assert_eq!(
                s.look,
                Look::new(frame.hd_sky.as_ref().unwrap(), frame.classic_tint)
            );
            tinted |= s.look.classic_tint.is_some();
        }
    }
    assert!(
        looks > 10 && looks <= ticks / 6 + 1,
        "{looks} look changes in {ticks} ticks"
    );
    assert!(tinted, "Late afternoon's Classic tint fades in");
    assert!(
        s.lights_version > lights0,
        "the lights the cycle drives are journalled"
    );
    play.stop(&mut ed.world);
    s.sync(&mut ed.world, &ed.selection);
    assert!(s.sync_look(&ed.world, None));
    assert_eq!(s.look, map_look);
}

/// The vertex bounds of everything the 3D view draws (null filler left out).
fn drawn_bounds(s: &Scene) -> ([f32; 3], [f32; 3]) {
    let mut lo = [f32::MAX; 3];
    let mut hi = [f32::MIN; 3];
    for t in s.triangles() {
        for v in t {
            for i in 0..3 {
                lo[i] = lo[i].min(v[i]);
                hi[i] = hi[i].max(v[i]);
            }
        }
    }
    (lo, hi)
}

/// Play's runtime transforms move a dynamic brush's triangles (a brush made
/// prop_physics here: Soma's published pose), turned about its centre, and
/// Stop draws it where it was authored again.
#[test]
fn a_brush_is_drawn_at_its_runtime_transform() {
    use fio_geometry::placement::Runtime;
    use fio_physics::{MoverRuntime, RuntimeTable};
    let doc = fio_json::parse(
        r#"{"version":5,"brushes":[{"id":"c","pos":[0,16,0],"size":[64,32,16],"is_physics":true}],"things":[]}"#,
    )
    .unwrap();
    let mut ed = Editor::load_doc(
        &doc,
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(drawn_bounds(&s), ([-32.0, 0.0, -8.0], [32.0, 32.0, 8.0]));
    let h = ed.world.brushes.handle(0);
    let mut rt = RuntimeTable::default();
    rt.set(
        h,
        Runtime {
            centre: [100.0, 50.0, 0.0],
            axis: [0.0, 1.0, 0.0],
            angle: 90.0,
        },
    );
    assert!(s.sync_brush_poses(&ed.world, Some(&rt as &dyn MoverRuntime)));
    let (lo, hi) = drawn_bounds(&s);
    let near = |a: [f32; 3], b: [f32; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-3);
    assert!(
        near(lo, [92.0, 34.0, -32.0]) && near(hi, [108.0, 66.0, 32.0]),
        "{lo:?} {hi:?}"
    );
    // Nothing moved since: nothing written.
    assert!(!s.sync_brush_poses(&ed.world, Some(&rt as &dyn MoverRuntime)));
    // Stop: back where it was authored.
    assert!(s.sync_brush_poses(&ed.world, None));
    assert_eq!(drawn_bounds(&s), ([-32.0, 0.0, -8.0], [32.0, 32.0, 8.0]));
    assert!(!s.sync_brush_poses(&ed.world, None));
}

/// What the other passes draw of a dynamic brush goes with it: a glass
/// door's pane (the glass pass) and an opaque door's shadow caster (the
/// shadow maps), both put back by Stop. (The 3D view drew the Office's
/// glass atrium doors shut while their collision swung open.)
#[test]
fn glass_and_shadows_follow_the_runtime_transform() {
    use fio_geometry::placement::Runtime;
    use fio_physics::{MoverRuntime, RuntimeTable};
    let doc = fio_json::parse(
        r#"{"version":5,"brushes":[
            {"id":"g","pos":[0,16,0],"size":[64,32,4],"is_door":true,"shader":"Glass"},
            {"id":"d","pos":[200,16,0],"size":[64,32,4],"is_door":true}],"things":[]}"#,
    )
    .unwrap();
    let mut ed = Editor::load_doc(
        &doc,
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let (g, d) = (ed.world.brushes.handle(0), ed.world.brushes.handle(1));
    let pane_x = |s: &Scene| {
        let p = &s.see_through.glass[&g.slot];
        let xs: Vec<f32> = p.tris.iter().map(|v| v[0]).collect();
        (
            p.centre,
            xs.iter().copied().fold(f32::MAX, f32::min),
            xs.iter().copied().fold(f32::MIN, f32::max),
        )
    };
    let caster = |s: &Scene| {
        s.shadow_casters()
            .find(|(k, _)| *k == d.slot)
            .map(|(_, c)| (c.center, c.lo, c.hi))
            .unwrap()
    };
    assert_eq!(pane_x(&s), ([0.0, 16.0, 0.0], -32.0, 32.0));
    assert_eq!(caster(&s).0, [200.0, 16.0, 0.0]);
    let v0 = s.see_through.version;
    let mut rt = RuntimeTable::default();
    rt.set(
        g,
        Runtime {
            centre: [10.0, 16.0, -40.0],
            axis: [0.0, 1.0, 0.0],
            angle: 90.0,
        },
    );
    rt.set(d, Runtime::moved([200.0, 16.0, 100.0]));
    assert!(s.sync_brush_poses(&ed.world, Some(&rt as &dyn MoverRuntime)));
    assert!(s.see_through.version > v0);
    let (c, lo, hi) = pane_x(&s);
    assert_eq!(c, [10.0, 16.0, -40.0]);
    // Turned a quarter: 4 wide across x now.
    assert!(
        (lo - 8.0).abs() < 1e-3 && (hi - 12.0).abs() < 1e-3,
        "{lo} {hi}"
    );
    let (c, lo, hi) = caster(&s);
    assert_eq!(c, [200.0, 16.0, 100.0]);
    assert_eq!((lo[2], hi[2]), (98.0, 102.0));
    // Stop: both back where they were authored.
    assert!(s.sync_brush_poses(&ed.world, None));
    assert_eq!(pane_x(&s), ([0.0, 16.0, 0.0], -32.0, 32.0));
    assert_eq!(caster(&s).0, [200.0, 16.0, 0.0]);
    assert!(!s.sync_brush_poses(&ed.world, None));
}

/// One brush moving has only itself written: the others Play has moved stay
/// where they were drawn, shadow casters and all, however often the scene
/// changes; and one the editor writes again meanwhile is posed again.
#[test]
fn a_brush_at_rest_is_not_posed_again() {
    use fio_geometry::placement::Runtime;
    use fio_physics::{MoverRuntime, RuntimeTable};
    let doc = fio_json::parse(
        r#"{"version":5,"brushes":[
            {"id":"a","pos":[0,16,0],"size":[64,32,16],"is_physics":true},
            {"id":"b","pos":[500,16,0],"size":[64,32,16],"is_physics":true}],"things":[]}"#,
    )
    .unwrap();
    let mut ed = Editor::load_doc(
        &doc,
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let (a, b) = (ed.world.brushes.handle(0), ed.world.brushes.handle(1));
    let caster = |s: &Scene, h: fio_world::Handle| {
        s.shadow_casters()
            .find(|(k, _)| *k == h.slot)
            .map(|(_, c)| std::sync::Arc::clone(c))
            .unwrap()
    };
    let mut rt = RuntimeTable::default();
    rt.set(a, Runtime::moved([0.0, 116.0, 0.0]));
    rt.set(b, Runtime::moved([500.0, 216.0, 0.0]));
    assert!(s.sync_brush_poses(&ed.world, Some(&rt as &dyn MoverRuntime)));
    let (rest, first) = (caster(&s, a), caster(&s, b));
    for step in 1..4 {
        rt.set(b, Runtime::moved([500.0, 216.0 - f64::from(step), 0.0]));
        assert!(s.sync_brush_poses(&ed.world, Some(&rt as &dyn MoverRuntime)));
        assert!(
            std::sync::Arc::ptr_eq(&rest, &caster(&s, a)),
            "at rest: the same caster"
        );
        assert!(!std::sync::Arc::ptr_eq(&first, &caster(&s, b)));
    }
    let (lo, hi) = drawn_bounds(&s);
    assert_eq!((lo[1], hi[1]), (100.0, 229.0));
    // Selected: its row is written, and it stands posed as it was.
    let picked = [fio_world::ObjectRef::Brush(a)];
    s.sync(&mut ed.world, &picked);
    assert!(!s.sync_brush_poses(&ed.world, Some(&rt as &dyn MoverRuntime)));
    assert_eq!(drawn_bounds(&s), (lo, hi));
    // Stop: both where they were authored.
    assert!(s.sync_brush_poses(&ed.world, None));
    let (lo, hi) = drawn_bounds(&s);
    assert_eq!((lo[1], hi[1]), (0.0, 32.0));
}

/// (corners, faces' rows, objects' rows) the next upload writes, and the
/// corners drawn elsewhere, or no more, or again.
fn written_3d(s: &mut Scene) -> ([usize; 3], usize) {
    let p = &mut s.pools;
    let n = |u: Uploads, all: usize| match u {
        Uploads::None => 0,
        Uploads::Full => all,
        Uploads::Ranges(r) => r.iter().map(|r| r.len()).sum(),
    };
    let out = [
        n(p.tris.take_uploads(), p.tris.data.len()),
        n(p.faces.take_uploads(), p.faces.data.len()),
        n(p.objects.take_uploads(), p.objects.data.len()),
    ];
    (out, p.take_turned().iter().map(|r| r.len()).sum())
}

/// Selecting an object, filtering it, hiding it and Play moving it write its
/// row in the 3D tables, or its transform's four, and none of its corners.
#[test]
fn selecting_filtering_hiding_and_moving_write_rows_and_no_corners() {
    use fio_app::filters::group;
    use fio_geometry::placement::Runtime;
    use fio_physics::{MoverRuntime, RuntimeTable};
    let doc = fio_json::parse(
        r#"{"version":5,"brushes":[
            {"id":"wall","pos":[0,16,0],"size":[64,32,16]},
            {"id":"door","pos":[500,16,0],"size":[64,32,16],"is_door":true}],"things":[]}"#,
    )
    .unwrap();
    let mut ed = Editor::load_doc(
        &doc,
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    // Row 0 of the faces and of the objects is nothing's.
    assert_eq!(written_3d(&mut s), ([72, 1 + 12, 1 + 2], 0));
    let (wall, door) = (ed.world.brushes.handle(0), ed.world.brushes.handle(1));

    // The selection: the tint of one row, then of the two it moves between.
    s.sync(&mut ed.world, &[fio_world::ObjectRef::Brush(wall)]);
    assert_eq!(written_3d(&mut s), ([0, 0, 1], 0));
    s.sync(&mut ed.world, &[fio_world::ObjectRef::Brush(door)]);
    assert_eq!(written_3d(&mut s), ([0, 0, 2], 0));
    s.sync(&mut ed.world, &[]);
    assert_eq!(written_3d(&mut s), ([0, 0, 1], 0));

    // A filter, on and off.
    let all = s.triangles();
    assert!(s.set_filter_mask(1 << group::MOVERS));
    assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
    assert_eq!(s.triangle_count(), 12);
    assert!(s.set_filter_mask(0));
    assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
    assert_eq!(s.triangles(), all);

    // Hidden by a flag of its own (streaming), and shown.
    for (parked, n) in [(true, 12), (false, 24)] {
        ed.world.park_brushes([0], parked);
        s.sync(&mut ed.world, &[]);
        assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
        assert_eq!(s.triangle_count(), n);
    }

    // Switched off by the streaming while editing: out of the 3D view and
    // of the shadows, and in the 2D views as it was.
    s.set_editing(true);
    let mut seen = s.caster_changes.version();
    let flat = s.view_2d(0);
    for (parked, n) in [(true, 12), (false, 24)] {
        ed.world.park_brushes([0], parked);
        s.sync(&mut ed.world, &[]);
        assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
        assert_eq!((s.triangle_count(), s.brushes_drawn()), (n, n / 12));
        assert_eq!(s.caster_changes.since(seen), Some(&[wall.slot][..]));
        assert_eq!(s.shadow_caster(wall.slot).is_some(), !parked);
        seen = s.caster_changes.version();
        assert_eq!(s.view_2d(0), flat);
    }
    s.set_editing(false);

    // The door opens: four rows for where it is, and its own says which;
    // then the four alone, turned or not.
    let mut rt = RuntimeTable::default();
    let mut to = |s: &mut Scene, at: Runtime| {
        rt.set(door, at);
        assert!(s.sync_brush_poses(&ed.world, Some(&rt as &dyn MoverRuntime)));
    };
    to(&mut s, Runtime::moved([500.0, 17.0, 0.0]));
    assert_eq!(written_3d(&mut s), ([0, 0, 5], 36));
    to(&mut s, Runtime::moved([500.0, 40.0, 0.0]));
    assert_eq!(written_3d(&mut s), ([0, 0, 4], 36));
    let (lo, hi) = drawn_bounds(&s);
    assert_eq!((lo[1], hi[1]), (0.0, 56.0));
    // Stop: its own row again. (The four are given up, and not written.)
    assert!(s.sync_brush_poses(&ed.world, None));
    assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
    assert_eq!(s.triangles(), all);
}

/// Three walls of a kind, the first of them hidden and gone to the disk, and
/// its record.
fn one_on_the_disk() -> (Editor, Scene, fio_json::Map) {
    let doc = fio_json::parse(
        r#"{"version":5,"brushes":[
            {"id":"a","pos":[0,16,0],"size":[64,32,16]},
            {"id":"b","pos":[500,16,0],"size":[64,32,16]},
            {"id":"c","pos":[900,16,0],"size":[64,32,16]}],"things":[]}"#,
    )
    .unwrap();
    let mut ed = Editor::load_doc(
        &doc,
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    assert_eq!(written_3d(&mut s).0, [3 * 36, 1 + 3 * 6, 1 + 3]);
    ed.world.park_brushes([0], true);
    s.sync(&mut ed.world, &[]);
    assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
    let h = ed.world.brushes.handle(0);
    let away = ed.world.page_out_brush(h, Default::default()).unwrap();
    // The scene looks when something changes: the next one's row is all
    // that is written.
    for parked in [true, false] {
        ed.world.park_brushes([1], parked);
        s.sync(&mut ed.world, &[]);
        assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
    }
    (ed, s, away)
}

/// The chunks to draw as the renderer has them after `s`'s last changes.
fn chunks(s: &Scene) -> Vec<[f32; 8]> {
    let mut c = fio_app::cull::ChunkBounds::default();
    c.update(s.pools.tables(), &[0..s.pools.tris.data.len()]);
    c.rows
}

/// A hidden brush that goes to the disk writes nothing in the 3D tables. Its
/// corners lie there still: they are in no chunk's box or draw, no triangle
/// or shadow of the scene's.
#[test]
fn a_brush_gone_to_the_disk_writes_nothing_and_is_not_drawn() {
    let (mut ed, mut s, away) = one_on_the_disk();
    let stale = |s: &Scene| {
        let t = s.pools.tables();
        let at = |c: &fio_app::mesh_table::Corner| c.face != 0 && c.pos[0].abs() < 100.0;
        (0..t.corners.len())
            .filter(|&i| at(&t.corners[i]))
            .collect::<Vec<_>>()
    };
    assert_eq!(stale(&s).len(), 36, "still there");
    let t = s.pools.tables();
    assert!(stale(&s)
        .iter()
        .all(|&i| !t.shown(i) && t.corner(i).is_none()));
    assert_eq!((s.triangle_count(), s.triangles().len()), (24, 24));
    // Its corners were the first: the one chunk's draw begins after them.
    let [row] = chunks(&s)[..] else { panic!() };
    assert_eq!((row[7], row[3]), (36.0, 72.0));
    assert!(row[0] > 400.0, "nor in its box: {row:?}");
    let casters: Vec<u32> = s.shadow_casters().map(|(slot, _)| slot).collect();
    assert_eq!(casters, [1, 2]);
    // Back as it was, it is shown again by its row alone.
    let h = ed.world.brushes.handle(0);
    assert!(ed.world.page_in_brush(h, away));
    ed.world.park_brushes([0], false);
    s.sync(&mut ed.world, &[]);
    assert_eq!(written_3d(&mut s), ([0, 0, 1], 36));
    assert_eq!(s.triangle_count(), 36);
    same_as_fresh(&s, &mut ed);
}

/// What another brush writes over part of the corners a brush left shows
/// nothing of the rest, whose faces and row are nobody else's until all of
/// them are written over.
#[test]
fn a_row_is_not_given_away_while_a_corner_left_behind_leads_to_it() {
    let (mut ed, mut s, away) = one_on_the_disk();
    // A wedge has fewer corners than the box that went.
    let add = |ed: &mut Editor, text: &str| {
        let rec = fio_json::parse(text).unwrap();
        ed.world.add_brush(rec.as_object().unwrap().clone())
    };
    let wedge = r#"{"pos":[1500,16,0],"size":[64,32,16],"geometry":{"planes":[
        {"n":[1,0,0],"d":32},{"n":[-1,0,0],"d":32},{"n":[0,-1,0],"d":16},
        {"n":[0,0,-1],"d":8},{"n":[0,0.4472136,0.8944272],"d":0}]}}"#;
    add(&mut ed, wedge);
    s.sync(&mut ed.world, &[]);
    let n = s.pools.tris.data.len();
    assert_eq!(n, 3 * 36, "it lies where the box did");
    let ([corners, faces, objects], _) = written_3d(&mut s);
    assert!((1..36).contains(&corners) && faces > 0 && objects == 1);
    // The box's corners that are left lead to its row, which is off; no
    // face that is shown leads there.
    let t = s.pools.tables();
    let row = |i: usize| t.faces[t.corners[i].face as usize].object;
    let left: Vec<usize> = (corners..36).collect();
    assert!(left.iter().all(|&i| !t.shown(i) && t.corner(i).is_none()));
    let off = row(corners);
    let shown = (0..n).filter(|&i| t.shown(i));
    assert!(shown.into_iter().all(|i| row(i) != off));
    let ends = |x: f32| x > 400.0;
    assert!(chunks(&s).iter().all(|c| c[3] == 0.0 || ends(c[0])));
    // It is made again elsewhere, and is not what lies half there.
    let h = ed.world.brushes.handle(0);
    assert!(ed.world.page_in_brush(h, away));
    ed.world.park_brushes([0], false);
    s.sync(&mut ed.world, &[]);
    assert_eq!(written_3d(&mut s).0, [36, 6, 1]);
    same_as_fresh(&s, &mut ed);
}

/// Brushes hidden, sent to the disk, brought back, moved, deleted, selected
/// and filtered in any order: the tables show what a scene made now shows, a
/// copy kept by the uploads alone is the tables, and chunks followed by what
/// changed are those worked out afresh. So too when most has gone and the
/// rest is laid out again.
#[test]
fn whatever_happens_the_tables_show_what_is_there() {
    use fio_app::filters::group;
    fn follow<T: Copy + PartialEq + std::fmt::Debug>(
        copy: &mut Vec<T>,
        data: &[T],
        up: Uploads,
    ) -> Vec<std::ops::Range<usize>> {
        let ranges = match up {
            Uploads::None => Vec::new(),
            Uploads::Full => vec![0..data.len()],
            Uploads::Ranges(r) => r,
        };
        let fill = data.first().copied();
        copy.resize(data.len(), fill.unwrap());
        for r in &ranges {
            copy[r.clone()].copy_from_slice(&data[r.clone()]);
        }
        assert!(*copy == data, "a change that was not told");
        ranges
    }
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    let mut bounds = fio_app::cull::ChunkBounds::default();
    let (mut corners, mut faces, mut objects) = (Vec::new(), Vec::new(), Vec::new());
    let mut away: Vec<(fio_world::Handle, fio_json::Map)> = Vec::new();
    let (mut seed, mut whole) = (11u32, 0);
    let mut next = |n: usize| {
        seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
        (seed >> 12) as usize % n
    };
    for round in 0..120 {
        // A run of neighbours, as a cell is.
        let n = ed.world.brushes.len();
        let (from, many) = (next(n), next(40) + 1);
        let rows: Vec<usize> = (from..(from + many).min(n)).collect();
        let here = |ed: &Editor, r: usize| !ed.world.brushes.is_away(r);
        let (rows, what) = match round {
            80 => ((0..n * 3 / 4).collect(), 0),
            81 => ((0..n).collect(), 2),
            _ => (rows, next(8)),
        };
        match what {
            0 | 1 => ed.world.park_brushes(rows, true),
            2 | 3 => {
                for r in rows {
                    let h = ed.world.brushes.handle(r);
                    if ed.world.brushes.is_parked(r) {
                        let rec = ed.world.page_out_brush(h, Default::default());
                        away.extend(rec.map(|rec| (h, rec)));
                    }
                }
            }
            4 | 5 => {
                for (h, rec) in away.drain(..away.len().min(many)) {
                    assert!(ed.world.page_in_brush(h, rec));
                    let r = ed.world.brushes.row(h).unwrap();
                    ed.world.park_brushes([r], next(4) == 0);
                }
            }
            6 => {
                for r in rows {
                    if !here(&ed, r) {
                        continue;
                    }
                    let h = ed.world.brushes.handle(r);
                    let p = ed.world.brushes.pos[r];
                    let at = fio_json::Value::vec3([p.x + 32.0, p.y, p.z]);
                    ed.world.brush_record_mut(h).unwrap().insert("pos", at);
                    ed.world.commit_brush(h, fio_world::journal::MOVED);
                }
            }
            _ => {
                if here(&ed, from) {
                    let h = ed.world.brushes.handle(from);
                    ed.world.remove_brush(h);
                }
            }
        }
        let selected = fio_world::ObjectRef::Brush(ed.world.brushes.handle(next(n - 1)));
        let selection = [selected];
        let selection = &selection[..next(2)];
        s.sync(&mut ed.world, selection);
        let mask = if round % 9 == 8 { 1 << group::WORLD } else { 0 };
        s.set_filter_mask(mask);
        let p = &mut s.pools;
        let up = p.tris.take_uploads();
        whole += usize::from(up == Uploads::Full);
        let mut changed = follow(&mut corners, &p.tris.data, up);
        let up = p.faces.take_uploads();
        follow(&mut faces, &p.faces.data, up);
        let up = p.objects.take_uploads();
        follow(&mut objects, &p.objects.data, up);
        changed.extend(p.take_turned());
        bounds.update(p.tables(), &changed);
        assert!(bounds.rows == chunks(&s), "round {round}: the chunks");
        if round % 6 == 5 {
            let mut fresh = Scene::new();
            fresh.set_filter_mask(mask);
            fresh.sync(&mut ed.world, selection);
            assert!(sorted(&s) == sorted(&fresh), "round {round}");
            // The System Monitor's brushes, were every chunk drawn.
            let brushes = |s: &Scene| {
                let n = s.pools.tris.data.len();
                let chunks = n.div_ceil(fio_app::cull::CHUNK_VERTS);
                s.pools.brush_chunks.drawn(&vec![[0, 1, 0, 0]; chunks])
            };
            assert_eq!(brushes(&s), brushes(&fresh), "round {round}");
            if mask == 0 {
                assert_eq!(brushes(&s) as usize, s.brushes_drawn());
            }
        }
    }
    assert!(whole >= 2, "nothing was laid out again");
}

/// Whatever brushes become movers, stop being ones, come, go, hide or are
/// chosen while others move, what is drawn is what a scene made now draws.
#[test]
fn movers_are_posed_as_in_a_scene_made_anew() {
    use fio_geometry::placement::Runtime;
    use fio_physics::{MoverRuntime, RuntimeTable};
    let mut seed = 0x9E3779B97F4A7C15u64;
    let mut below = |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as usize % n
    };
    let mut w = fio_world::World::new();
    let mut s = Scene::new();
    let mut rt = RuntimeTable::default();
    let (mut posed, mut wired) = (0, 0);
    for step in 0..600 {
        let any = (!w.brushes.is_empty()).then(|| w.brushes.handle(below(w.brushes.len())));
        let mut chosen = Vec::new();
        match (below(9), any) {
            (0 | 1, _) => {
                let door = ["", r#","is_door":true"#, r#","is_physics":true"#][below(3)];
                let text = format!(r#"{{"pos":[{},0,0],"size":[8,8,8]{door}}}"#, below(900));
                let rec = fio_json::parse(&text).unwrap().as_object().unwrap().clone();
                w.insert_brush_at(below(30), rec);
            }
            (7, Some(h)) => {
                let tag = fio_json::parse(["null", "[9,8,7]"][below(2)]).unwrap();
                w.set_brush_field(h, "color", tag);
                let wire = format!(r#"[{{"output":"O","target":"n{}","input":"I"}}]"#, below(6));
                w.set_brush_field(h, "io_connections", fio_json::parse(&wire).unwrap());
                let name = fio_json::Value::Str(format!("n{}", below(6)));
                w.set_brush_field(h, "name", name);
                let x = below(700) as f64;
                w.set_brush_field(h, "pos", fio_json::Value::vec3([x, 0.0, 0.0]));
            }
            (2, Some(h)) if w.brushes.len() > 8 => {
                let _ = w.remove_brush(h);
            }
            (3, Some(h)) => {
                let key = ["is_door", "is_mover", "hidden"][below(3)];
                w.set_brush_field(h, key, fio_json::Value::Bool(below(2) == 0));
            }
            (4, Some(h)) => chosen.push(fio_world::ObjectRef::Brush(h)),
            (5 | 6, Some(h)) => {
                rt.set(
                    h,
                    Runtime::moved([below(900) as f64, below(90) as f64, 5.0]),
                );
            }
            _ => {}
        }
        let play = below(5) > 0;
        let runtime = play.then_some(&rt as &dyn MoverRuntime);
        s.sync(&mut w, &chosen);
        s.sync_brush_poses(&w, runtime);
        let mut fresh = Scene::new();
        fresh.sync(&mut w, &chosen);
        fresh.sync_brush_poses(&w, runtime);
        assert_eq!(sorted(&s), sorted(&fresh), "{step}");
        let casters = |s: &Scene| -> Vec<_> {
            s.shadow_casters()
                .map(|(k, c)| (k, c.center, c.lo, c.hi))
                .collect()
        };
        assert_eq!(casters(&s), casters(&fresh), "{step}");
        // The 2D views' words, and the lines of what is wired to what.
        let words = |s: &mut Scene| {
            let (labels, tags) = s.labels_2d();
            (labels.to_vec(), tags.to_vec())
        };
        assert_eq!(words(&mut s), words(&mut fresh), "{step}");
        s.sync_marks(&mut w, &[], 0);
        fresh.sync_marks(&mut w, &[], 0);
        assert_eq!(s.marks.drawn, fresh.marks.drawn, "{step}");
        assert_eq!(s.marks.links_pool.data, fresh.marks.links_pool.data);
        assert_eq!(s.brushes_drawn(), fresh.brushes_drawn());
        wired += s.marks.drawn.len();
        posed += usize::from(play);
    }
    assert!(posed > 300 && wired > 300, "{posed} {wired}");
}

/// A filter put on and off gives what it shows again the spans it retired:
/// the pools hold no more than they did, and what is drawn is what a scene
/// made now draws.
#[test]
fn filters_put_on_and_off_do_not_grow_the_pools() {
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let (n, tris) = (s.pools.tris.data.len(), s.triangle_count());
    assert!(n > 4096, "enough for it to matter: {n}");
    assert_eq!(tris, s.triangles().len());
    for _ in 0..12 {
        assert!(s.set_filter_mask(!0));
        assert_eq!(s.triangle_count(), 0);
        assert!(s.set_filter_mask(0));
        assert_eq!(s.triangle_count(), tris);
        assert!(
            s.pools.tris.data.len() <= 2 * n + 4096,
            "{} of {n}",
            s.pools.tris.data.len()
        );
    }
    same_as_fresh(&s, &mut ed);
}

/// Brushes parked by the streaming and brought back are drawn from what was derived before: nothing is derived
/// again, the pools do not grow, and what is drawn is what a scene made now
/// draws. An edit while one is hidden is seen when it shows.
#[test]
fn a_brush_shown_again_is_not_derived_again() {
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    let brushes: Vec<fio_world::Handle> = (0..ed.world.brushes.len())
        .map(|r| ed.world.brushes.handle(r))
        .collect();
    let park = |ed: &mut Editor, h: fio_world::Handle, parked: bool| {
        let r = ed.world.brushes.row(h).unwrap();
        ed.world.park_brushes([r], parked);
    };
    let held = |s: &Scene| s.pools.stats().iter().map(|p| p.1).sum::<usize>();
    let n = held(&s);
    for round in 0..6 {
        // Every third, or all of them (which is enough to derive in parallel).
        let step = if round % 2 == 0 { 3 } else { 1 };
        for &h in brushes.iter().step_by(step) {
            park(&mut ed, h, true);
        }
        s.sync(&mut ed.world, &ed.selection);
        same_as_fresh(&s, &mut ed);
        for &h in brushes.iter().step_by(step) {
            park(&mut ed, h, false);
        }
        s.sync(&mut ed.world, &ed.selection);
        assert_eq!(s.rebuilt_last, 0, "round {round}: nothing to derive again");
        assert_eq!(held(&s), n, "round {round}: back where they were");
        same_as_fresh(&s, &mut ed);
    }
    // Painted, moved and shown: as it is now.
    let h = brushes[0];
    park(&mut ed, h, true);
    s.sync(&mut ed.world, &ed.selection);
    let p = ed.world.brushes.pos[0];
    ed.world
        .brush_record_mut(h)
        .unwrap()
        .insert("pos", fio_json::Value::vec3([p.x + 64.0, p.y, p.z]));
    ed.world.commit_brush(h, fio_world::journal::MOVED);
    s.sync(&mut ed.world, &ed.selection);
    park(&mut ed, h, false);
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.rebuilt_last, 1);
    same_as_fresh(&s, &mut ed);
}

/// The Filter menu, the visgroups and Isolate leave entities out of the 3D
/// view's sprites and models too, not of the 2D views alone.
#[test]
fn filtered_entities_are_not_drawn_in_the_3d_view() {
    use fio_app::filters::{group, ViewFilters};
    let mut ed = editor("Office_Floor.json");
    let mut s = Scene::new();
    s.sync(&mut ed.world, &ed.selection);
    s.sync_entities(&ed.world, None, [0.0; 3]);
    let lights: Vec<u32> = (0..ed.world.things.len())
        .filter(|&r| ed.world.things.kind[r].starts_with("light"))
        .map(|r| r as u32)
        .collect();
    // (No pictures load here: the rows to draw, not what was drawn.)
    let drawn = |s: &mut Scene| {
        s.sprites.update(&s.entities, false, [0.0; 3], |_| None);
        s.sprites.sprite_rows.len()
    };
    let all = drawn(&mut s);
    assert!(!lights.is_empty() && lights.iter().all(|r| s.sprites.sprite_rows.contains(r)));
    let mut f = ViewFilters::default();
    f.set_shown(group::LIGHTS, false);
    s.set_filters(Some(&f));
    s.sync_entities(&ed.world, None, [0.0; 3]);
    let without = drawn(&mut s);
    assert!(!lights.iter().any(|r| s.sprites.sprite_rows.contains(r)));
    assert_eq!(without, all - lights.len());
    f.show_all();
    s.set_filters(Some(&f));
    s.sync_entities(&ed.world, None, [0.0; 3]);
    assert_eq!(drawn(&mut s), all);
}

/// A renderer keeps what it uploaded until a version moves, so a world's
/// scene never starts at versions an earlier one's reached: the pictures of
/// the world left would stay in the next.
#[test]
fn a_new_worlds_versions_are_no_earlier_worlds() {
    let made = || {
        let mut s = Scene::new();
        s.sprites.update(&s.entities, true, [0.0; 3], |_| None);
        [
            s.sprites.version,
            s.sprites.play_version,
            s.entities.version(),
            s.generation,
            s.lights_version,
            s.placed.version,
            s.marks.version,
        ]
    };
    let (first, second) = (made(), made());
    for (a, b) in first.into_iter().zip(second) {
        assert!(b > a + 1_000_000, "{first:?} {second:?}");
    }
}

/// Play's brushes are posed by the list of those that moved: one that stands
/// is not asked where it is, and the shadow pass is told of the moved ones'
/// casters alone.
#[test]
fn only_the_brushes_that_moved_are_looked_at() {
    use fio_geometry::placement::Runtime;
    use fio_physics::{MoverRuntime, RuntimeTable};
    use fio_world::change_log::ChangeLog;
    use fio_world::Handle;
    /// A runtime that lists its changes, and what it was asked for.
    #[derive(Default)]
    struct Listed {
        table: RuntimeTable,
        changes: ChangeLog<Handle>,
        asked: std::cell::RefCell<Vec<u32>>,
    }
    impl MoverRuntime for Listed {
        fn runtime(&self, h: Handle) -> Option<Runtime> {
            self.asked.borrow_mut().push(h.slot);
            self.table.runtime(h)
        }
        fn generation(&self) -> u64 {
            self.changes.version()
        }
        fn moved_since(&self, generation: u64) -> Option<Vec<Handle>> {
            self.changes.since(generation).map(<[_]>::to_vec)
        }
    }
    let brush = |i: usize| {
        format!(
            r#"{{"id":"b{i}","pos":[{},16,0],"size":[64,32,16],"is_door":true}}"#,
            i * 100
        )
    };
    let brushes: Vec<String> = (0..50).map(brush).collect();
    let doc = format!(
        r#"{{"version":5,"brushes":[{}],"things":[]}}"#,
        brushes.join(",")
    );
    let mut ed = Editor::load_doc(
        &fio_json::parse(&doc).unwrap(),
        fio_editor::default_registry(None),
        EntityContext::deterministic(),
        || "2026-01-01T00:00:00".into(),
    )
    .unwrap();
    let mut s = Scene::new();
    s.sync(&mut ed.world, &[]);
    let seen = s.caster_changes.version();
    let mut rt = Listed::default();
    let h = |i: usize| ed.world.brushes.handle(i);
    let (seven, nine) = (h(7), h(9));
    let set = |rt: &mut Listed, h: Handle, y: f64| {
        rt.table.set(h, Runtime::moved([0.0, y, 0.0]));
        rt.changes.note(h);
    };
    set(&mut rt, seven, 40.0);
    // The first time every brush Play can move is looked at.
    assert!(s.sync_brush_poses(&ed.world, Some(&rt)));
    assert_eq!(rt.asked.take().len(), 50);
    for y in [41.0, 42.0] {
        set(&mut rt, nine, y);
        assert!(s.sync_brush_poses(&ed.world, Some(&rt)));
        assert_eq!(rt.asked.take(), [nine.slot]);
    }
    let told = s.caster_changes.since(seen).unwrap();
    assert_eq!(told, [seven.slot, nine.slot]);
    assert!(told.iter().all(|&slot| s.shadow_caster(slot).is_some()));
    // Written by the editor meanwhile: looked at once more, by itself.
    ed.world
        .brush_record_mut(seven)
        .unwrap()
        .insert("size", fio_json::Value::vec3([64.0, 8.0, 16.0]));
    ed.world.commit_brush(seven, fio_world::journal::SHAPE);
    s.sync(&mut ed.world, &[]);
    assert!(s.sync_brush_poses(&ed.world, Some(&rt)));
    assert_eq!(rt.asked.take(), [seven.slot]);
    let (lo, hi) = drawn_bounds(&s);
    assert_eq!((lo[1], hi[1]), (0.0, 58.0));
}

/// The colours `radiosity` takes from the brushes are the same whether it is
/// on when they are made or after, when their triangles are in the 3D tables
/// alone; one that is selected keeps its own.
#[test]
fn the_skins_read_back_from_the_tables_are_those_of_the_triangles_made() {
    let mut ed = editor("Office_Floor.json");
    let chosen = [fio_world::ObjectRef::Brush(ed.world.brushes.handle(3))];
    let mut before = Scene::new();
    before.set_radiosity(true);
    before.sync(&mut ed.world, &[]);
    let mut after = Scene::new();
    after.sync(&mut ed.world, &chosen);
    after.set_radiosity(true);
    let skins = |s: &Scene| s.standing_skins().map(|k| k.cloned()).collect::<Vec<_>>();
    let made = skins(&before);
    assert!(made.iter().flatten().count() > 100);
    assert!(made == skins(&after));
    after.set_radiosity(false);
    assert!(skins(&after).iter().all(Option::is_none));
}
