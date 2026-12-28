//! The scan for missing files at map load and Play start: which files, of
//! which kind, and what wants them.

use fio_app::asset_index::AssetIndex;
use fio_app::missing::MissingFiles;
use fio_app::missing_scan::wants;
use fio_world::World;

/// A map that wants a file of every kind that is not there, and some that
/// are, or that no scan should look for (outside the assets, another host).
#[test]
fn the_scan_finds_every_kind_of_missing_file() {
    let doc = fio_json::parse(include_str!("maps/missing_files.json")).unwrap();
    let world = World::from_level(&doc).unwrap();
    let index = AssetIndex::scan(&fio_sim::assets::default_project_root());
    let mut list = MissingFiles::default();
    for (path, kind, by) in wants(&world).look(&index, None, &Default::default()) {
        list.report(&path, Some(kind), &by);
    }
    let mut found: Vec<String> = list.list().iter().map(|m| format!("{}: {} for {}", m.kind, m.path, m.wanted_by.join(", "))).collect();
    found.sort();
    let want = [
        "HUD sprite: assets/sprites/zap_hud.png for item custom1 (Zap)",
        "cutscene: cutscenes/none.json for logic_camera 'film'",
        "decal image: assets/textures/decals/no_sign.png for decal 'sign'",
        "effect texture: assets/effects/none.gif for effect 'gif'",
        "light cookie: assets/cookies/none.png for light 'lamp'",
        "map: maps/nowhere.json for levelchanger 'exit'",
        "model: assets/models/nope.obj for prop 'crate'",
        "model: assets/models/nope_too.glb for prop 'bare'",
        "music: assets/music/nothing.ogg for speaker 'band'",
        "sky image: assets/backgrounds/no_day.webp for playerstart 'spawn'",
        "sky image: assets/backgrounds/none.webp for playerstart 'spawn'",
        "sound: assets/sounds/nothing.wav for speaker 'horn'",
        "sound: assets/sounds/whoosh_none.wav for portal 'door'",
        "sprite: assets/sprites/monsters/lost.png for monster 'odd'",
        "sprite: assets/sprites/none.png for prop 'flat'",
        "sprite: assets/sprites/zap.png for item custom1 (Zap)",
        "texture: assets/textures/gone/a.jpg for brush wall (north, south), brush 901af83f (north)",
        "texture: assets/textures/gone/b.jpg for brush 901af83f (west)",
        "texture: assets/textures/gone/colours.png for light 'follow'",
        "texture: assets/textures/no_paint.png for prop 'painted'",
    ];
    assert_eq!(found, want);
}

#[test]
fn sounds_of_console_commands_are_looked_for() {
    let level = r#"{"brushes": [{"id": "b", "name": "step", "pos": [0, 0, 0], "size": [64, 64, 64],
            "io_connections": [{"output": "OnTrigger", "target_id": "k", "input": "RunCommand", "parameter": "sound no_such_step.wav"}]}],
        "things": [{"type": "logic_command", "pos": [0, 0, 0], "properties": {"id": "k", "name": "say", "command": "god; sound \"music/no such song.ogg\" !player"}}]}"#;
    let world = World::from_level(&fio_json::parse(level).unwrap()).unwrap();
    let index = AssetIndex::scan(&fio_sim::assets::default_project_root());
    let found = wants(&world).look(&index, None, &Default::default());
    let told: Vec<_> = found.iter().filter(|f| f.0.contains("no")).map(|(p, kind, by)| (p.as_str(), *kind, by[0].as_str())).collect();
    assert_eq!(told, [("assets/sounds/no_such_step.wav", "sound", "brush step"), ("assets/music/no such song.ogg", "music", "logiccommand 'say'")]);
}

#[test]
fn every_look_of_a_logicswap_is_looked_for() {
    let level = r#"{"brushes": [{"id": "b", "name": "step", "pos": [0, 0, 0], "size": [64, 64, 64]}],
        "things": [{"type": "prop", "pos": [0, 0, 0], "properties": {"type": "prop", "id": "p", "model_path": "assets/models/WoodenCrate.obj"}},
            {"type": "logic_swap", "pos": [0, 0, 0], "properties": {"type": "logic_swap", "id": "k", "name": "Theme", "targets": ["b", "p"],
            "looks": [{"name": "A", "rows": []}, {"name": "B", "chance": 0, "rows": [
                {"what": "model", "from": "", "to": "assets/models/no_such.obj"}, {"what": "texture", "from": "", "to": "no_such.png"}]}]}}]}"#;
    let world = World::from_level(&fio_json::parse(level).unwrap()).unwrap();
    let index = AssetIndex::scan(&fio_sim::assets::default_project_root());
    let mut told: Vec<_> = wants(&world).look(&index, None, &Default::default()).into_iter().filter(|f| f.0.contains("no_such")).map(|f| format!("{}: {} for {}", f.1, f.0, f.2.join(", "))).collect();
    told.sort();
    told.dedup(); // (A texture is looked for as a model's and as a brush's.)
    assert_eq!(told, ["model: assets/models/no_such.obj for logic_swap 'Theme'", "texture: assets/textures/no_such.png for logic_swap 'Theme'"]);
}
