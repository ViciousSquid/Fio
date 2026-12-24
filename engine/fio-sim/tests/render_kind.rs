//! The entity render classification against Python's truth table
//! (`diff/python/emit_render_kind_fixture.py`): every masked class word,
//! hidden or not, editing or playing.

use fio_sim::entity_rows::{render_kind, CLASSIFY_BITS};

#[test]
fn render_kind_matches_python_for_every_word() {
    let root = format!("{}/../..", env!("CARGO_MANIFEST_DIR"));
    let text = std::fs::read(format!("{root}/tests/diff/fixtures/entities/render_kind.json")).unwrap();
    let fixture = fio_json::parse_bytes(&text).unwrap();
    assert_eq!(fixture.get("mask").unwrap().as_f64().unwrap() as u16, CLASSIFY_BITS);
    let kinds = fixture.get("kinds").unwrap().as_array().unwrap();
    let mut checked = 0;
    for show in [false, true] {
        for hidden in [false, true] {
            let words = kinds[usize::from(show) * 2 + usize::from(hidden)].as_str().unwrap().as_bytes();
            for (w, &want) in words.iter().enumerate() {
                let bits = (w as u16) & CLASSIFY_BITS;
                assert_eq!(render_kind(bits, hidden, show), want - b'0', "word {w:#x} hidden {hidden} show {show}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 4 * 16384);
}
