//! `navigation/<map name>.json`: found by the map's own name, in the package
//! being played, else in the project (the user's own first,
//! [`fio_format::user_files`]). A map of another project than Fio's own
//! folder has it there, beside its `maps`.

use crate::doc::Navigation;
use fio_format::{asset_archive, fileio, package_session, user_files};
use std::path::{Path, PathBuf};

/// The project's folder of them.
pub const FOLDER: &str = "navigation";

/// The project path of a map's navigation file: `navigation/<name>.json`,
/// for a map by its path, its file name or its name. `None`: it has no name
/// yet.
pub fn path_for(map: impl AsRef<Path>) -> Option<String> {
    let map = map.as_ref().to_string_lossy().replace('\\', "/");
    let name = map.rsplit('/').next().unwrap_or("");
    let name = name.strip_suffix(".json").or_else(|| name.strip_suffix(".JSON")).unwrap_or(name);
    (!name.is_empty() && name != "." && name != "..").then(|| format!("{FOLDER}/{name}.json"))
}

fn read(doc: Result<fio_json::Value, String>, name: &str) -> Result<Navigation, String> {
    let mut left_out = 0;
    let nav = doc.and_then(|d| Navigation::from_value(&d, &mut left_out)).map_err(|e| format!("{name} was not used: {e}"))?;
    if left_out > 0 {
        eprintln!("[Navigation] {}: {left_out} node(s) or link(s) that mean nothing were left out", fio_format::user_files::said(&name));
    }
    Ok(nav)
}

/// A file read from anywhere. The error is a line for the console.
pub fn load_file(file: &Path) -> Result<Navigation, String> {
    let name = file.file_name().map_or_else(String::new, |n| format!("{FOLDER}/{}", n.to_string_lossy()));
    let bytes = std::fs::read(file).map_err(|e| e.to_string());
    read(bytes.and_then(|b| fio_json::parse_bytes(&b).map_err(|e| e.to_string())), &name)
}

/// The navigation of `map` (its path or name) in the project at `root`:
/// `None` when it has none. The error is a line for the console; whoever has
/// it must not save over the file.
pub fn load(root: &Path, map: impl AsRef<Path>) -> Result<Option<Navigation>, String> {
    let Some(name) = path_for(&map) else { return Ok(None) };
    if let Some(package) = asset_archive::package_for(root) {
        // A package's maps have only its own.
        if !package_session::has_member(&package, &name) {
            return Ok(None);
        }
        return read(package_session::load_json(&package, &name), &name).map(Some);
    }
    load_of_project(root, map)
}

/// [`load`], though a package is played: of a person's own map in its game.
pub fn load_of_project(root: &Path, map: impl AsRef<Path>) -> Result<Option<Navigation>, String> {
    let Some(name) = path_for(&map) else { return Ok(None) };
    let theirs = user_files::other_project(root, map.as_ref()).map(|p| user_files::in_project(&p, &name));
    let file = theirs.filter(|f| f.is_file()).unwrap_or_else(|| user_files::find(root, &name));
    if !file.is_file() {
        return Ok(None);
    }
    load_file(&file).map(Some)
}

/// Write the navigation of `map`, whole or not at all: where it went.
pub fn save(root: &Path, map: impl AsRef<Path>, nav: &Navigation) -> Result<PathBuf, String> {
    let name = path_for(&map).ok_or("The map has no name yet")?;
    let file = match user_files::other_project(root, map.as_ref()) {
        Some(project) => user_files::in_project(&project, &name),
        None => user_files::to_write(root, &name),
    };
    let options = fio_json::DumpOptions { indent: Some(1), ..Default::default() };
    let written = file.parent().map_or(Ok(()), std::fs::create_dir_all);
    written.and_then(|()| fileio::write_json_atomic(&file, &nav.to_value(), &options)).map_err(|e| format!("Could not save {name}: {e}"))?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Link, LinkKind, Node, Users};
    use fio_format::ids::SeqUuids;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("fio-nav-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_map_finds_its_file_by_its_own_name() {
        assert_eq!(path_for("/x/maps/Office_Floor.json").as_deref(), Some("navigation/Office_Floor.json"));
        assert_eq!(path_for("maps\\A b.json").as_deref(), Some("navigation/A b.json"));
        assert_eq!(path_for("Office.v2").as_deref(), Some("navigation/Office.v2.json"));
        assert_eq!(path_for(""), None);
        assert_eq!(path_for(".."), None);
    }

    #[test]
    fn what_is_saved_is_what_is_read() {
        let root = folder("round");
        assert_eq!(load(&root, "maps/a.json"), Ok(None));
        let mut ids = SeqUuids::default();
        let mut nav = Navigation::default();
        nav.ignored.push("link:x".into());
        let mesh = &mut nav.meshes[0];
        mesh.used_by = Users::Anyone;
        let (a, b) = (mesh.add_node([1.0, 2.5, -3.0], &mut ids), mesh.add_node([0.1, 0.0, 9.0], &mut ids));
        let link = mesh.add_link(&a, &b, &mut ids).unwrap();
        *mesh.link_mut(&link).unwrap() =
            Link { id: link.clone(), a: b.clone(), b: a, one_way: true, kind: LinkKind::Door, on: false, needs: "red_key".into(), object: "00000000-0000-4000-8000-0000000000aa".into(), heat: 3 };
        *mesh.node_mut(&b).unwrap() = Node { id: b.clone(), name: "bridge".into(), pos: [0.1, 0.0, 9.0], on: false, up: 1, volume: "0a1b2c3d-0000-4000-8000-00000000000a".into(), air: 96.0 };
        let file = save(&root, "maps/a.json", &nav).unwrap();
        assert_eq!(file, root.join("navigation/a.json"));
        assert_eq!(load(&root, "maps/a.json"), Ok(Some(nav)));
        std::fs::remove_dir_all(root).unwrap();
    }

    /// As its code and its data are: a map outside Fio's folder.
    #[test]
    fn a_map_of_another_project_has_it_in_that_project() {
        let dir = folder("other");
        let (root, map) = (dir.join("Fio"), dir.join("mine/maps/a.json"));
        std::fs::create_dir_all(root.join("maps")).unwrap();
        std::fs::create_dir_all(map.parent().unwrap()).unwrap();
        let named = |name: &str| Navigation { ignored: vec![name.into()], ..Default::default() };
        // One that is where Fio's own are is still read.
        assert_eq!(save(&root, "a", &named("fio")), Ok(root.join("navigation/a.json")));
        assert_eq!(load(&root, &map), Ok(Some(named("fio"))));
        assert_eq!(save(&root, &map, &named("mine")), Ok(dir.join("mine/navigation/a.json")));
        assert_eq!(load(&root, &map), Ok(Some(named("mine"))));
        assert_eq!(load(&root, root.join("maps/a.json")), Ok(Some(named("fio"))));
        std::fs::remove_dir_all(dir).unwrap();
    }

    /// The first mesh of a new file was once called People, then Humans; and
    /// there was one for small creatures, which works on where it is used.
    #[test]
    fn a_file_of_old_opens_with_walkers() {
        let root = folder("old");
        let file = save(&root, "a", &Navigation::default()).unwrap();
        let new = std::fs::read_to_string(&file).unwrap();
        for once in ["People", "Humans"] {
            std::fs::write(&file, new.replace("Walkers", once)).unwrap();
            assert_eq!(load(&root, "a").unwrap().unwrap().meshes[0].name, "Walkers");
        }
        let small = crate::Mesh::new("2f9b6d14-0c7a-4e85-9b3e-6a1d7f0c2e48".into(), "Small creatures", [255, 92, 214], 32.0, 40.0, 18.0);
        let mut old = Navigation::default();
        old.meshes.insert(1, small);
        save(&root, "a", &old).unwrap();
        let read = load(&root, "a").unwrap().unwrap();
        assert_eq!(read, old);
        let names = |n: Navigation| n.meshes.iter().map(|m| m.name.clone()).collect::<Vec<_>>();
        let only = |walkers, flyers| crate::Kinds { walkers, flyers };
        assert_eq!(names(read.clone().without_unused(only(true, false))), ["Walkers"]);
        assert_eq!(names(read.without_unused(only(false, true))), ["Flyers"]);
        old.meshes[1].add_node([0.0; 3], &mut SeqUuids::default());
        assert_eq!(names(old.clone().without_unused(only(true, false))), ["Walkers", "Small creatures"]);
        assert_eq!(old.mesh_for(false, 30.0, 30.0).unwrap().name, "Small creatures");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_broken_file_is_told_and_a_bad_row_is_left_out() {
        let root = folder("broken");
        std::fs::create_dir_all(root.join("navigation")).unwrap();
        let put = |text: &str| std::fs::write(root.join("navigation/a.json"), text).unwrap();
        for bad in ["{", "[]", "{}", r#"{"version": 9, "meshes": []}"#] {
            put(bad);
            let said = load(&root, "a").unwrap_err();
            assert!(said.starts_with("navigation/a.json was not used: "), "{said}");
        }
        let id = |n: u32| format!("00000000-0000-4000-8000-0000000000{n:02}");
        put(&format!(
            r#"{{"meshes": [{{"id": "{0}", "nodes": [
                {{"id": "{1}", "pos": [0, 0, 0]}}, {{"id": "{2}", "pos": [NaN, 0, 0]}},
                {{"id": "{1}", "pos": [5, 0, 0]}}, {{"id": "x", "pos": [5, 0, 0]}}, {{"id": "{3}", "pos": [9, 0, 0]}}],
              "links": [{{"id": "{4}", "a": "{1}", "b": "{3}"}}, {{"id": "{5}", "a": "{1}", "b": "{2}"}},
                {{"id": "{6}", "a": "{1}", "b": "{1}"}}]}}]}}"#,
            id(0),
            id(1),
            id(2),
            id(3),
            id(4),
            id(5),
            id(6)
        ));
        let nav = load(&root, "a").unwrap().unwrap();
        assert_eq!(nav.meshes[0].nodes.iter().map(|n| n.id.clone()).collect::<Vec<_>>(), [id(1), id(3)]);
        assert_eq!(nav.meshes[0].links.len(), 1);
        std::fs::remove_dir_all(root).unwrap();
    }
}
