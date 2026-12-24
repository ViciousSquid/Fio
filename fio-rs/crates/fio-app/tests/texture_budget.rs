//! Maps opened under a small texture budget: everything is there, only
//! smaller.

use fio_app::scene::Scene;
use fio_app::texture_budget::{Budget, MB};
use fio_app::textures::{Textures, BUCKETS, LOADING, MISSING};
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..")
}

/// The map at `path` with its textures asked for under `mb`.
fn open(path: &Path, mb: u64) -> Scene {
    let mut w = fio_app::mapview::load_world(&path.to_string_lossy()).unwrap();
    let mut s = Scene::new();
    let mut t = Textures::new(&root());
    t.set_budget(Budget::of(mb * MB));
    s.textures = Some(t);
    s.sync(&mut w, &[]);
    s
}

/// Every shipped map: the same textures under the same ids, laid out by the
/// same sizes, in a place each; and no more than the budget, or none left to
/// make smaller.
#[test]
fn a_small_budget_loses_nothing() {
    let mut shrunk = 0;
    for path in fio_format::pack_maps::files(&root().join("maps")) {
        let name = path.display();
        let (whole, small) = (open(&path, 8192), open(&path, 16));
        let [w, s] = [&whole, &small].map(|s| s.textures.as_ref().unwrap());
        assert_eq!(w.places.smaller(), 0, "{name}");
        assert_eq!(w.named, s.named, "{name}");
        assert_eq!(w.map.len(), s.map.len(), "{name}");
        for id in 0..w.map.len() as u32 {
            assert_eq!(w.size_of(id), s.size_of(id), "{name}");
        }
        let all = s.places.all();
        let fits = s.places.held() <= 16 * MB;
        assert!(
            fits || all.iter().all(|p| BUCKETS[p.bucket] <= 256),
            "{name}"
        );
        for (own, now) in w.places.all().iter().zip(all) {
            assert!(
                now.bucket >= own.bucket.min(2),
                "{name}: none below 256 pixels"
            );
        }
        let mut places: Vec<_> = all.iter().map(|p| (p.bucket, p.index)).collect();
        places.sort_unstable();
        places.dedup();
        assert_eq!(places.len(), all.len(), "{name}: a place each");
        assert!(whole.triangles() == small.triangles(), "{name}");
        shrunk += s.places.smaller();
    }
    assert!(shrunk > 50, "{shrunk}");
}

/// One of them decoded to the end: every texture has its pixels, of the size
/// of its place.
#[test]
fn every_texture_of_a_map_shows_under_a_small_budget() {
    let mut s = open(&root().join("maps/_SHOWCASE.json"), 16);
    let t = s.textures.as_mut().unwrap();
    t.wait();
    assert!(t.places.smaller() > 0 && !t.loading());
    for (layer, l) in t.layers.iter().enumerate() {
        let side = BUCKETS[t.places.at(layer).bucket] as usize;
        assert_eq!(
            l.mips.first().map(Vec::len),
            Some(side * side * 4),
            "{layer}"
        );
        let id = layer as u32;
        assert!(t.ready.contains(&(layer, id)));
        assert!(matches!(id, MISSING | LOADING) || t.mean(id).is_some());
    }
}
