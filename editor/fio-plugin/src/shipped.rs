//! The plugins shipped with Fio (`plugins/tidy`, `plugins/deathmatch`) as
//! native plugins: their entity classes (`fio_entities::plugins`) and their
//! editor menu actions. Tidy's Play side is `fio_sim::tidy`; Deathmatch's
//! matches are a game's own code (the example game), not Fio's.
//! `plugins/bigworld` is core in this engine (`fio_entities::core_types`).

use crate::{ActionCx, ActionResult, EditorApi, FioPlugin, PluginInfo};
use fio_entities::plugins::{deathmatch_classes, tidy_classes};

/// The plugins every build has.
pub fn shipped() -> Vec<Box<dyn FioPlugin>> {
    vec![Box::new(Tidy), Box::new(Deathmatch)]
}

/// `main_window.load_level_file(<plugin dir>/<file>)`.
fn open_bundled(cx: &mut ActionCx<'_>, plugin: &str, file: &str) -> ActionResult {
    let path = cx.project_root.join("plugins").join(plugin).join(file);
    if !path.is_file() {
        return Err(format!("{file} is missing from the {plugin} plugin."));
    }
    cx.open_map = Some(path);
    Ok(format!("Opening {file}"))
}

pub struct Tidy;

impl FioPlugin for Tidy {
    fn info(&self) -> PluginInfo {
        PluginInfo::new("tidy", "2.0.0", "3.0.0", "Tidy", "Put core Props away into categorized receptacles and goals.")
    }
    fn register(&self, api: &mut EditorApi) -> Result<(), String> {
        api.register_menu_action("Load Demo map", "Load the bundled Tidy demonstration map", |cx| {
            open_bundled(cx, "tidy", "Tidy_Test.json")
        });
        for c in tidy_classes() {
            api.register_entity(c);
        }
        Ok(())
    }
}

pub struct Deathmatch;

/// `ARENAS`: (label, file, tooltip).
const ARENAS: [(&str, &str, &str); 1] =
    [("Load Fortress arena", "Fortress_Arena.json", "Large fortress: floors, courtyards, long sightlines")];

impl FioPlugin for Deathmatch {
    fn info(&self) -> PluginInfo {
        PluginInfo::new("deathmatch", "2.0.0", "3.0.0", "Deathmatch", "Free-for-all arena combat with tactical bot opponents.")
    }
    fn register(&self, api: &mut EditorApi) -> Result<(), String> {
        for c in deathmatch_classes() {
            api.register_entity(c);
        }
        api.register_menu_action("Load Demo map", "Load the bundled Deathmatch arena", |cx| {
            open_bundled(cx, "deathmatch", "Deathmatch_Arena.json")
        });
        api.register_menu_action("Load CTF map", "Load the red/blue CTF arena", |cx| open_bundled(cx, "deathmatch", "CTF_Arena.json"));
        for (label, file, tip) in ARENAS {
            api.register_menu_action(label, tip, move |cx| open_bundled(cx, "deathmatch", file));
        }
        Ok(())
    }
}
