//! Meshes a map gets by itself (`fio_nav::scouted`): when they are made
//! anew, and when they are somebody's own.

use fio_format::ids::SeqUuids;
use fio_nav::scouted::{lacking, meant, own, put, stamp};
use fio_nav::{Kinds, Mesh, Navigation, Scene};
use fio_world::World;

fn map(wall: f64, more: &str, things: &str) -> Scene {
    let text = format!(
        r#"{{"version":5,"brushes":[{{"id":"floor","name":"floor","pos":[0,-16,0],"size":[2048,32,2048]}},
        {{"id":"wall","name":"wall","pos":[{wall},128,0],"size":[32,256,512]{more}}}],
        "things":[{{"type":"playerstart","pos":[0,40,200],"properties":{{"id":"s","name":"s"}}}}{things}]}}"#
    );
    Scene::of(&World::from_level(&fio_json::parse(&text).unwrap()).unwrap(), None)
}

fn scouted(flies: bool, of: &str) -> Mesh {
    let mut m = Mesh::for_kind(flies);
    let mut ids = SeqUuids::default();
    let (a, b) = (m.add_node([0.0; 3], &mut ids), m.add_node([200.0, 0.0, 0.0], &mut ids));
    m.add_link(&a, &b, &mut ids);
    (m.scouted, m.stamp) = (true, of.into());
    m
}

const WALKERS: Kinds = Kinds { walkers: true, flyers: false };

#[test]
fn a_stamp_is_of_what_is_solid() {
    let was = stamp(&map(300.0, "", ""));
    assert_eq!(was, stamp(&map(300.0, "", "")));
    // A colour, a light, a name: no difference.
    let light = r#",{"type":"light","pos":[0,90,0],"properties":{"id":"l","name":"l"}}"#;
    assert_eq!(was, stamp(&map(300.0, r#","colour":[1,2,3],"brush_group":"x""#, light)));
    assert_ne!(was, stamp(&map(301.0, "", "")), "a wall was moved");
    assert_ne!(was, stamp(&map(300.0, r#","is_door":true"#, "")), "it is a door");
}

#[test]
fn a_mesh_is_lacking_where_there_is_none_or_an_old_one() {
    let mut nav = Navigation::default();
    assert_eq!(lacking(None, Kinds::BOTH, None), Kinds::BOTH);
    assert_eq!(lacking(Some(&nav), WALKERS, None), WALKERS, "an empty one is none");
    assert_eq!(lacking(Some(&nav), Kinds::NONE, None), Kinds::NONE);
    assert!(put(&mut nav, scouted(false, "aa")));
    assert_eq!(nav.meshes.len(), 2, "it is in the place of the empty one");
    assert_eq!(lacking(Some(&nav), WALKERS, None), Kinds::NONE);
    assert_eq!(lacking(Some(&nav), WALKERS, Some("aa")), Kinds::NONE);
    assert_eq!(lacking(Some(&nav), WALKERS, Some("bb")), WALKERS, "the map has changed");
    nav.meshes[0].scouted = false;
    assert_eq!(lacking(Some(&nav), WALKERS, Some("bb")), Kinds::NONE, "somebody's own stays");
}

#[test]
fn it_never_takes_the_place_of_somebodys_own() {
    let mut nav = Navigation::of(WALKERS);
    assert_eq!(meant(Some(&nav), false).id, nav.meshes[0].id, "an empty one is filled");
    put(&mut nav, scouted(false, "aa"));
    nav.meshes[0].scouted = false;
    let kept = nav.meshes[0].clone();
    assert!(!put(&mut nav, scouted(false, "bb")));
    // Beside it, twice the same one.
    let beside = meant(Some(&nav), false);
    assert_ne!(beside.id, kept.id);
    assert_eq!(beside.name, "Walkers (scouted)");
    let made = Mesh { nodes: scouted(false, "").nodes, scouted: true, stamp: "bb".into(), ..beside.clone() };
    assert!(put(&mut nav, made));
    assert_eq!(meant(Some(&nav), false).id, beside.id);
    assert_eq!((nav.meshes.len(), &nav.meshes[0]), (2, &kept));
    assert_eq!(nav.mesh_for(false, 64.0, 96.0).map(|m| &m.id), Some(&kept.id), "monsters go by the one that is somebody's own");
}

#[test]
fn what_is_edited_is_somebodys_own() {
    let mut nav = Navigation::of(Kinds::NONE);
    put(&mut nav, scouted(false, "aa"));
    let changed = |f: &dyn Fn(&mut Mesh)| {
        let mut now = nav.clone();
        f(&mut now.meshes[0]);
        (own(&nav, &mut now).len(), now.meshes[0].scouted, now.meshes[0].stamp.clone())
    };
    assert_eq!(changed(&|m| m.nodes[0].pos[0] = 5.0), (1, false, "aa".into()));
    assert_eq!(changed(&|m| m.links[0].one_way = true), (1, false, "aa".into()));
    assert_eq!(changed(&|m| m.wide = 32.0), (1, false, "aa".into()));
    // How it looks, and what is walked, make it nobody's.
    assert_eq!(changed(&|m| (m.visible, m.colour, m.name) = (false, [1, 2, 3], "x".into())), (0, true, "aa".into()));
    assert_eq!(changed(&|m| (m.learns, m.links[0].heat) = (true, 9)), (0, true, "aa".into()));
    // Made anew by a scout.
    assert_eq!(changed(&|m| *m = scouted(false, "bb")), (0, true, "bb".into()));
}

#[test]
fn the_file_has_the_mark() {
    let mut nav = Navigation::of(Kinds::NONE);
    put(&mut nav, scouted(true, "00000000000000aa"));
    assert_eq!(Navigation::from_value(&nav.to_value(), &mut 0), Ok(nav));
}
