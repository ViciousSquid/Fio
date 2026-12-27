//! What the GUI Editor does to a layout: elements added, dragged on the grid,
//! copied, put in order and taken away, and pages with what is on them.

use fio_json::{Map, Value};
use fio_sim::gui::{element_rect, elements};
use fio_sim::gui_edit::{self as ed, AlignTo, Design};

fn names(layout: &Map) -> Vec<String> {
    let name = |e: &Value| e.get("name").and_then(Value::as_str).unwrap().to_string();
    elements(layout).iter().map(name).collect()
}

fn page_of(d: &Design, i: usize) -> &str {
    let page = elements(&d.layout)[i].get("page");
    page.and_then(Value::as_str).unwrap_or("")
}

#[test]
fn a_canvas_has_the_shape_of_its_face() {
    let [w, h] = ed::canvas_for(128.0, 64.0, 512);
    assert_eq!((w, h), (512, 256));
    let layout = ed::blank_layout(Some((64.0, 128.0)), false);
    assert!(!ed::shape_mismatch(64.0, 128.0, &layout));
    assert!(ed::shape_mismatch(128.0, 64.0, &layout));
}

#[test]
fn elements_are_added_dragged_copied_ordered_and_deleted() {
    let mut d = Design::new(ed::blank_layout(Some((128.0, 128.0)), false));
    d.add("button");
    d.add("button");
    d.add("label");
    assert_eq!(d.selected, Some(2));
    let all = names(&d.layout);
    assert_eq!(all.len(), 3);
    assert_ne!(all[0], all[1], "each has a name of its own");

    // The body of it is moved, a corner makes it larger, both on the grid.
    d.select(Some(0));
    (d.grid, d.snap) = (16, true);
    assert!(d.set_rect([32.0, 32.0, 64.0, 32.0]));
    let at = |d: &Design| element_rect(d.element().unwrap());
    assert!(d.drag("move", at(&d), (21.0, -3.0)));
    assert_eq!(at(&d), (48.0, 32.0, 64.0, 32.0));
    assert!(d.drag("se", at(&d), (30.0, 9.0)));
    assert_eq!(at(&d), (48.0, 32.0, 96.0, 48.0));

    assert!(d.duplicate());
    assert_eq!(names(&d.layout).len(), 4);
    let copy = d.selected.unwrap();
    assert_ne!(at(&d), (48.0, 32.0, 96.0, 48.0), "the copy lies beside it");
    assert!(d.order(-1));
    assert_eq!(d.selected, Some(copy - 1), "what is chosen stays chosen");
    d.select(Some(0));
    assert!(!d.order(-1), "none is before the first");
    assert!(d.delete());
    assert_eq!(names(&d.layout).len(), 3);
}

#[test]
fn a_page_goes_with_what_is_on_it() {
    let mut d = Design::new(ed::blank_layout(None, false));
    d.add("label");
    assert!(d.add_page("Two"));
    assert!(!d.add_page("two"), "one page of a name");
    assert_eq!(d.page(), "Two");
    d.add("button");
    let last = elements(&d.layout).len() - 1;
    assert_eq!(page_of(&d, last), "Two");
    assert!(d.rename_page("Second"));
    assert_eq!((d.page().as_str(), page_of(&d, last)), ("Second", "Second"));
    assert_eq!(ed::only_on(&d.layout, "second"), 1);
    assert!(d.delete_page());
    assert!(d.page() != "Second");
    assert!((0..elements(&d.layout).len()).all(|i| page_of(&d, i) != "Second"));
}

#[test]
fn a_gui_file_reads_back_as_the_layout() {
    let mut d = Design::new(ed::blank_layout(None, false));
    d.add("button");
    d.add("label");
    let text = ed::gui_file_text(&d.layout).unwrap();
    assert_eq!(ed::layout_from_gui_file(text.as_bytes()), Ok(d.layout));
    for wrong in ["", "[]", "{}", r#"{"format": "png"}"#] {
        assert!(ed::layout_from_gui_file(wrong.as_bytes()).is_err());
    }
    let area = (0.0, 0.0, 100.0, 50.0);
    assert_eq!(
        ed::aligned((3.0, 4.0, 20.0, 10.0), area, AlignTo::Centre)[0],
        40.0
    );
}
