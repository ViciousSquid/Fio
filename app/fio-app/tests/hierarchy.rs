//! The Scene Hierarchy's names, orders and search.

use fio_app::hierarchy::{self, Sort};
use fio_app::mapview::load_doc;
use fio_world::{ObjectRef, World};

fn row(w: &World, o: ObjectRef) -> (char, usize) {
    match o {
        ObjectRef::Brush(h) => ('b', w.brushes.row(h).unwrap()),
        ObjectRef::Thing(h) => ('t', w.things.row(h).unwrap()),
    }
}

#[test]
fn the_hierarchy_names_sorts_and_finds() {
    let w = load_doc(&fio_json::parse(include_str!("maps/broken.json")).unwrap()).unwrap();
    let labels: Vec<String> = w.brushes.records.iter().enumerate().map(|(i, r)| hierarchy::brush_label(r, i)).collect();
    // One without a name says what it is, or its number.
    assert_eq!(labels, ["Door_Main", "Trig", "Clip_1", "Brush 4", "alpha", "Gravity Volume 6", "Zulu"]);
    // By the scene (a group's together), by name, by kind.
    let orders: [([usize; 7], [usize; 11]); 3] = [
        ([0, 3, 1, 2, 4, 5, 6], [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10]),
        ([4, 3, 0, 2, 5, 1, 6], [10, 8, 7, 0, 1, 2, 3, 4, 5, 6, 9]),
        ([4, 2, 0, 3, 5, 1, 6], [10, 0, 1, 2, 7, 3, 4, 5, 6, 8, 9]),
    ];
    for (sort, (brushes, things)) in Sort::ALL.into_iter().zip(orders) {
        let rows = hierarchy::build(&w, sort);
        let of = |l: &[hierarchy::Row]| l.iter().map(|r| row(&w, r.object).1).collect::<Vec<_>>();
        assert_eq!((of(&rows.brushes), of(&rows.things)), (brushes.to_vec(), things.to_vec()), "{sort:?}");
        assert!(rows.curves.is_empty());
    }
    let find = |text: &str, whole| hierarchy::find(&w, text, whole).into_iter().map(|o| row(&w, o)).collect::<Vec<_>>();
    assert_eq!(find("lamp", false), [('t', 0), ('t', 1), ('t', 2)]);
    assert_eq!(find("LAMP", true), []);
    assert_eq!(find("_1", false), [('b', 2), ('t', 0), ('t', 3)]);
    // By kind too.
    assert_eq!(find("trigger", true), [('b', 1)]);
    assert_eq!(find("monster", false), [('t', 7)]);
}
