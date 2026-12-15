//! The journal-driven scene must always draw exactly what a from-scratch
//! build draws, re-solve only the brushes an edit touched, and upload only
//! the sub-ranges that changed.

use fio_app::mapview::build_mesh;
use fio_app::scene::{Scene, Uploads};
use fio_editor::{Arrow, Editor, Mods, Tool, ViewKind};
use fio_entities::EntityContext;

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

fn key(t: &[[f32; 9]; 3]) -> Tri {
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
    let ups = [p.tris.take_uploads()]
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
    // Brush triangles equal the viewer's whole-map mesh; things add 12 each.
    let full = build_mesh(&ed.world);
    assert_eq!(
        s.triangles().len(),
        full.indices.len() / 3 + 12 * ed.world.things.len()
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
    // 2D: a rectangle per view (2 fill triangles, 4 outline segments), and
    // the new brush is selected: its outline again in the overlay.
    let rest = upload_len(&mut s).expect("ranges");
    assert_eq!(rest, 3 * (6 + 4 + 4));
    same_as_fresh(&s, &mut ed);

    // Nudge the selected new brush: one re-solved, rewritten in place.
    let len_before = s.pools.tris.data.len();
    assert!(ed.nudge(ViewKind::Top, Arrow::Right, false));
    s.sync(&mut ed.world, &ed.selection);
    assert_eq!(s.rebuilt_last, 1);
    assert_eq!(s.pools.tris.data.len(), len_before, "in place");
    same_as_fresh(&s, &mut ed);

    // Selection change alone: re-tinted in place, nothing re-solved; the
    // deselected brush's outline returns to the plain pen.
    let segs_before = s.pools.segs[0].data.len();
    upload_len(&mut s);
    ed.set_selection([]);
    assert!(s.sync(&mut ed.world, &ed.selection));
    assert_eq!(s.rebuilt_last, 0);
    assert_eq!(s.pools.segs[0].data.len(), segs_before);
    assert_eq!(upload_len(&mut s), Some(36 + 3 * (6 + 4 + 4)));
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
            .all(|g| g[8] == 1.0 || g[0] == g[2] && g[1] == g[3]),
        "no 2px outline left"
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
