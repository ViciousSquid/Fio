//! `shipped.txt` is what is in `assets/`, as git has it.

use fio_format::{shipped, zip::ZipArchive};
use std::collections::BTreeMap;
use std::path::Path;

#[test]
fn the_list_is_what_ships() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let Ok(git) = std::process::Command::new("git").arg("-C").arg(&root).args(["ls-files", "-z", "assets"]).output() else { return };
    let tracked = String::from_utf8(git.stdout).unwrap();
    if tracked.is_empty() {
        return; // Not a checkout.
    }
    let mut loose = BTreeMap::new();
    let mut packed = BTreeMap::new();
    // (A theme can be taken away: a package takes what it uses of one along.)
    let theme = |n: &str| n.starts_with("assets/theme_") && n.ends_with(".fiopak");
    for name in tracked.split('\0').filter(|n| !n.is_empty() && !theme(n)) {
        let data = std::fs::read(root.join(name)).unwrap();
        if name.ends_with(".fiopak") {
            let mut zip = ZipArchive::from_bytes(data).unwrap();
            for e in zip.entries().to_vec().iter().filter(|e| !e.name.ends_with('/')) {
                let n = fio_format::asset_archive::user_member_name(&e.name).unwrap_or_else(|| e.name.clone());
                packed.insert(n.clone(), shipped::checksum(&n, &zip.read_entry(e).unwrap()));
            }
        } else {
            loose.insert(name.to_string(), shipped::checksum(name, &data));
        }
    }
    // A loose file comes before one of its name in an archive.
    packed.extend(loose);
    let list: String = packed.iter().map(|(n, c)| format!("{c:08x} {n}\n")).collect();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("shipped.txt");
    if std::env::var_os("FIO_WRITE_SHIPPED").is_some() {
        std::fs::write(&file, &list).unwrap();
        return;
    }
    let now = std::fs::read_to_string(&file).unwrap().replace("\r\n", "\n");
    let odd: Vec<&str> = list.lines().filter(|l| !now.contains(l)).chain(now.lines().filter(|l| !list.contains(l))).take(9).collect();
    assert!(now == list, "assets/ is not what shipped.txt says; see src/shipped.rs:\n{}", odd.join("\n"));
}
