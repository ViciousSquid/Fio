//! What a newly placed entity of every class holds, in order: the text a
//! map saves. A change here changes every map made from then on, so it is
//! to be meant. `FIO_DIFF_BLESS=1` writes `defaults.txt` anew.

use fio_entities::{EntityContext, EntityEnv, Registry};
use std::path::PathBuf;

#[test]
fn a_new_entity_of_every_class_is_as_it_was() {
    let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let r = Registry::core(EntityEnv::from_project_root(&here.join("../..")));
    let mut is = String::new();
    for class in r.entity_types() {
        let mut cx = EntityContext::deterministic();
        let thing = r.construct(&class, None, None, &mut cx).unwrap();
        is += &format!("{class} {}\n", fio_json::dumps_compact(&thing.to_dict()));
    }
    let file = here.join("tests/defaults.txt");
    if std::env::var_os("FIO_DIFF_BLESS").is_some() {
        std::fs::write(&file, &is).unwrap();
    }
    let was = std::fs::read_to_string(&file).unwrap();
    for (is, was) in is.lines().zip(was.lines()) {
        assert_eq!(is, was);
    }
    assert_eq!(is.lines().count(), was.lines().count());
}
