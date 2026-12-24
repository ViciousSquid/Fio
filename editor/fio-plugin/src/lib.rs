//! The plugin host (`plugins/api.py`, `plugins/manager.py`) for native
//! plugins: a plugin implements [`FioPlugin`]; at load the [`PluginManager`]
//! checks its API version and calls `register` with an [`EditorApi`], through
//! which it declares entity classes, menu actions, console commands and
//! procedural [`Generator`]s. The manager owns what each plugin registered,
//! so enabling or disabling a plugin is a flag, not a re-registration.
//!
//! Rules kept from Python: plugins load in name order; a plugin needing a
//! newer API than [`API_VERSION`] is refused with a message; a duplicate name
//! keeps the first; `FIO_DISABLED_PLUGINS` (comma-separated) skips plugins;
//! `FIO_NO_PLUGINS=1` turns the system off; a plugin whose `requires` are
//! missing stays loaded but disabled (its entities stay known, so maps naming
//! them still open); a failing `register` discards what it half-registered.
//!
//! Plugins are trusted, in-process code, as in Python (`plugins/API.md`).
//! Native plugins are compiled in: the app passes its list to
//! [`PluginManager::load`] ([`shipped`] gives the ones every build has).

pub mod generator;
pub mod shipped;

use fio_editor::Editor;
use fio_entities::{EntityClass, EntityEnv, Registry, ThingError};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Arc;

pub use generator::{GenEntity, GenInput, GenOutput, Generator, Regenerated};

/// `plugins.api.API_VERSION`: the API surface this host implements.
pub const API_VERSION: &str = "3.0.0";

/// `version_tuple`: "1.2.3" -> (1, 2, 3); missing or bad parts are 0.
pub fn version_tuple(v: &str) -> (u32, u32, u32) {
    let mut it = v.trim().split('.').map(|p| p.trim().parse::<u32>().unwrap_or(0));
    (it.next().unwrap_or(0), it.next().unwrap_or(0), it.next().unwrap_or(0))
}

/// A plugin's class attributes (`FioPlugin.name`, `version`, ...).
#[derive(Clone, Debug, PartialEq)]
pub struct PluginInfo {
    pub name: String,
    pub version: String,
    pub description: String,
    /// Default editor category for the plugin's entities.
    pub category: String,
    /// Minimum API version the plugin needs.
    pub api_version: String,
    /// Names of plugins this one depends on.
    pub requires: Vec<String>,
}

impl PluginInfo {
    pub fn new(name: &str, version: &str, api_version: &str, category: &str, description: &str) -> Self {
        PluginInfo {
            name: name.into(),
            version: version.into(),
            description: description.into(),
            category: category.into(),
            api_version: api_version.into(),
            requires: Vec::new(),
        }
    }
}

/// `FioPlugin`: the editor-side surface (`register`). Runtime hooks
/// (`register_runtime`, `connect`, the play lifecycle) are not ported yet.
pub trait FioPlugin {
    fn info(&self) -> PluginInfo;
    /// Declare everything the plugin adds. An error discards what it
    /// registered and leaves the plugin unloaded.
    fn register(&self, api: &mut EditorApi) -> Result<(), String>;
}

/// What a menu action or console command may ask of the editor window
/// beyond editing the World (which it does through `editor`).
pub struct ActionCx<'a> {
    pub editor: &'a mut Editor,
    pub project_root: &'a std::path::Path,
    /// Set to have the window open this map after the action.
    pub open_map: Option<PathBuf>,
    /// The manager, for actions that use other registrations (generators).
    pub plugins: &'a PluginManager,
}

/// An action's result: a status-bar message, or an error shown as one.
pub type ActionResult = Result<String, String>;
pub type ActionFn = Arc<dyn Fn(&mut ActionCx<'_>) -> ActionResult + Send + Sync>;
pub type CommandFn = Arc<dyn Fn(&mut ActionCx<'_>, &str) -> ActionResult + Send + Sync>;

#[derive(Clone)]
pub struct MenuAction {
    pub label: String,
    pub tooltip: String,
    pub run: ActionFn,
}

#[derive(Clone)]
pub struct ConsoleCommand {
    pub name: String,
    pub help: String,
    pub run: CommandFn,
}

/// Everything one plugin registered.
#[derive(Default, Clone)]
pub struct Registrations {
    pub entities: Vec<EntityClass>,
    pub menu_actions: Vec<MenuAction>,
    pub tools_actions: Vec<MenuAction>,
    pub console_commands: Vec<ConsoleCommand>,
    /// (entity map type, generator)
    pub generators: Vec<(String, Arc<dyn Generator>)>,
}

/// `EditorAPI`: handed to `register`, scoped to one plugin.
pub struct EditorApi<'a> {
    info: &'a PluginInfo,
    regs: &'a mut Registrations,
    log: &'a mut Vec<String>,
}

impl EditorApi<'_> {
    /// `register_entity(cls)`: placeable classes without a category are
    /// listed under the plugin's.
    pub fn register_entity(&mut self, mut class: EntityClass) {
        if class.placeable && class.category.is_none() {
            class.category = Some(self.info.category.clone());
        }
        self.regs.entities.push(class);
    }

    pub fn register_menu_action(&mut self, label: &str, tooltip: &str, run: impl Fn(&mut ActionCx<'_>) -> ActionResult + Send + Sync + 'static) {
        self.regs.menu_actions.push(MenuAction { label: label.into(), tooltip: tooltip.into(), run: Arc::new(run) });
    }

    pub fn register_tools_action(&mut self, label: &str, tooltip: &str, run: impl Fn(&mut ActionCx<'_>) -> ActionResult + Send + Sync + 'static) {
        self.regs.tools_actions.push(MenuAction { label: label.into(), tooltip: tooltip.into(), run: Arc::new(run) });
    }

    pub fn register_console_command(
        &mut self,
        name: &str,
        help: &str,
        run: impl Fn(&mut ActionCx<'_>, &str) -> ActionResult + Send + Sync + 'static,
    ) {
        self.regs.console_commands.push(ConsoleCommand { name: name.into(), help: help.into(), run: Arc::new(run) });
    }

    /// A procedural generator for entities of map type `entity_type` (the
    /// plugin registers that entity class too: its properties are the
    /// generator's parameters).
    pub fn register_generator(&mut self, entity_type: &str, g: impl Generator + 'static) {
        self.regs.generators.push((entity_type.to_ascii_lowercase(), Arc::new(g)));
    }

    /// `api.log(message)`: prefixed with the plugin's name.
    pub fn log(&mut self, message: &str) {
        self.log.push(format!("[{}] {message}", self.info.name));
    }
}

pub struct LoadedPlugin {
    pub info: PluginInfo,
    pub enabled: bool,
    pub regs: Registrations,
}

/// `PluginManager`.
#[derive(Default)]
pub struct PluginManager {
    pub plugins: Vec<LoadedPlugin>,
    /// Messages for the console / status (load refusals, plugin logs).
    pub log: Vec<String>,
    /// Bumped whenever the enabled set changes (menus rebuild on it).
    pub generation: u64,
}

fn env_list(var: &str) -> Vec<String> {
    std::env::var(var)
        .unwrap_or_default()
        .split(',')
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

fn env_on(var: &str) -> bool {
    matches!(std::env::var(var).unwrap_or_default().trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes" | "on")
}

impl PluginManager {
    /// Load `candidates` with the environment's switches
    /// (`FIO_NO_PLUGINS`, `FIO_DISABLED_PLUGINS`).
    pub fn load(candidates: Vec<Box<dyn FioPlugin>>) -> PluginManager {
        Self::load_with(candidates, &env_list("FIO_DISABLED_PLUGINS"), env_on("FIO_NO_PLUGINS"))
    }

    /// `discover_and_load` over a given candidate list.
    pub fn load_with(candidates: Vec<Box<dyn FioPlugin>>, disabled: &[String], no_plugins: bool) -> PluginManager {
        let mut m = PluginManager::default();
        if no_plugins {
            m.log.push("Plugins are off (FIO_NO_PLUGINS)".into());
            return m;
        }
        let disabled: HashSet<String> = disabled.iter().map(|s| s.to_ascii_lowercase()).collect();
        let mut candidates: Vec<(PluginInfo, Box<dyn FioPlugin>)> = candidates.into_iter().map(|p| (p.info(), p)).collect();
        candidates.sort_by(|a, b| a.0.name.cmp(&b.0.name));
        for (info, plugin) in candidates {
            let key = info.name.to_ascii_lowercase();
            if disabled.contains(&key) {
                continue;
            }
            if m.plugins.iter().any(|p| p.info.name.eq_ignore_ascii_case(&info.name)) {
                m.log.push(format!("Plugin '{}' is already loaded; ignoring the copy.", info.name));
                continue;
            }
            if version_tuple(&info.api_version) > version_tuple(API_VERSION) {
                m.log.push(format!(
                    "Plugin '{}' needs API v{} but this host provides v{API_VERSION}; skipping. Update Fio to use it.",
                    info.name, info.api_version
                ));
                continue;
            }
            let mut regs = Registrations::default();
            let mut log = Vec::new();
            let ok = plugin.register(&mut EditorApi { info: &info, regs: &mut regs, log: &mut log });
            m.log.append(&mut log);
            match ok {
                Ok(()) => m.plugins.push(LoadedPlugin { info, enabled: true, regs }),
                Err(e) => m.log.push(format!("register() failed for '{}': {e}", info.name)),
            }
        }
        m.verify_requirements();
        m
    }

    /// `_verify_requirements`: a plugin whose requirements are not loaded is
    /// disabled (kept loaded).
    fn verify_requirements(&mut self) {
        let available: HashSet<String> = self.plugins.iter().map(|p| p.info.name.to_ascii_lowercase()).collect();
        let mut msgs = Vec::new();
        for p in &mut self.plugins {
            let missing: Vec<&String> = p.info.requires.iter().filter(|r| !available.contains(&r.to_ascii_lowercase())).collect();
            if !missing.is_empty() {
                msgs.push(format!(
                    "Plugin '{}' requires missing plugin(s): {}; disabling it.",
                    p.info.name,
                    missing.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(", ")
                ));
                p.enabled = false;
            }
        }
        self.log.extend(msgs);
    }

    pub fn find(&self, name: &str) -> Option<&LoadedPlugin> {
        self.plugins.iter().find(|p| p.info.name.eq_ignore_ascii_case(name))
    }

    pub fn is_enabled(&self, name: &str) -> bool {
        self.find(name).is_some_and(|p| p.enabled)
    }

    /// Enable or disable a loaded plugin; returns whether it changed.
    pub fn set_enabled(&mut self, name: &str, on: bool) -> bool {
        let Some(p) = self.plugins.iter_mut().find(|p| p.info.name.eq_ignore_ascii_case(name)) else {
            return false;
        };
        if p.enabled == on {
            return false;
        }
        p.enabled = on;
        self.generation += 1;
        true
    }

    /// The entity registry: the core classes plus every loaded plugin's
    /// (enabled or not: a disabled plugin's maps still open).
    pub fn registry(&self, env: EntityEnv) -> Result<Registry, ThingError> {
        let mut r = Registry::core(env);
        for p in &self.plugins {
            for c in &p.regs.entities {
                r.register(c.clone())?;
            }
        }
        Ok(r)
    }

    fn enabled(&self) -> impl Iterator<Item = &LoadedPlugin> {
        self.plugins.iter().filter(|p| p.enabled)
    }

    /// `(plugin name, action)` for the Plugins menu, enabled plugins only.
    pub fn menu_actions(&self) -> Vec<(&str, &MenuAction)> {
        self.enabled().flat_map(|p| p.regs.menu_actions.iter().map(move |a| (p.info.name.as_str(), a))).collect()
    }

    pub fn tools_actions(&self) -> Vec<(&str, &MenuAction)> {
        self.enabled().flat_map(|p| p.regs.tools_actions.iter().map(move |a| (p.info.name.as_str(), a))).collect()
    }

    pub fn console_command(&self, name: &str) -> Option<&ConsoleCommand> {
        self.enabled().flat_map(|p| p.regs.console_commands.iter()).find(|c| c.name.eq_ignore_ascii_case(name))
    }

    /// The generator for entities of map type `kind`, if an enabled plugin has one.
    pub fn generator_for(&self, kind: &str) -> Option<Arc<dyn Generator>> {
        self.enabled()
            .flat_map(|p| p.regs.generators.iter())
            .find(|(k, _)| k.eq_ignore_ascii_case(kind))
            .map(|(_, g)| g.clone())
    }

    /// `(category, class name)` of the enabled plugins' placeable entities.
    pub fn placeable(&self) -> Vec<(String, String)> {
        self.enabled()
            .flat_map(|p| {
                p.regs
                    .entities
                    .iter()
                    .filter(|c| c.placeable)
                    .map(move |c| (c.category.clone().unwrap_or_else(|| p.info.category.clone()), c.name.clone()))
            })
            .collect()
    }
}
