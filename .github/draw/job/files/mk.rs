
#[test]
#[ignore = "MAKE"]
fn make() {
    let dir = folder("arenas-make");
    std::fs::create_dir_all(dir.join("Fio/assets")).unwrap();
    std::fs::copy(fio_sim::assets::default_project_root().join("assets/theme_1970s.fiopak"), dir.join("Fio/assets/theme_1970s.fiopak")).unwrap();
    #[cfg(any())] crate::example_game_tests::copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets"), &dir.join("Fio/assets"));
    std::fs::copy(whole(&dir, "DM_Retro", &[]), std::env::var("OUT").unwrap()).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}
