//! The World's owner: the editor (which owns the World) and Play's session,
//! with the only ways they change.
//!
//! * **Edit.** The UI does not call the editor's operations. While it
//!   builds a frame (reading the World as it stands) it queues
//!   [`Command`]s (`App::edit`); after the UI the frame hands the editor
//!   and the commands to the owner thread (`App::send_edits`), which
//!   applies them in order while this thread tessellates and takes the
//!   renderer back; the editor comes home before the scene is synced, so an
//!   edit still reaches the GPU in the frame that made it. What each command
//!   did comes back as an [`Outcome`] and becomes the status line.
//! * **Play.** The same thread advances the session by the frame's time
//!   (`play_frame`), the World away while the UI is built.
//!
//! Anything that must read or change the World outside the frame's own
//! hand-off (menus, Save, Open, F5, quit) calls `App::sim_home` first: it
//! takes the state back and applies the commands still queued, in order,
//! here. Whichever thread holds the state applies the commands; nothing
//! else writes the World while editing.

use crate::App;
use fio_editor::{Command, Editor, Outcome};
use fio_sim::runner::Owner;
use fio_sim::session::{Held, PlaySession};
use fio_sim::streaming::page_store::StoreOptions;
use fio_sim::streaming::paging::PagingOptions;

/// What the owner thread holds.
pub(crate) struct Owned {
    pub ed: Editor,
    pub session: Option<PlaySession>,
}

/// What it is asked to do: the commands, then (Play) the time to advance.
pub(crate) struct Work {
    pub commands: Vec<Command>,
    pub advance: Option<(f64, Held)>,
}

pub(crate) struct Report {
    pub outcomes: Vec<(Command, Outcome)>,
    pub ticks: u32,
}

/// Apply `commands`; in Play on a map streaming from the disk, with every
/// record they may touch in memory, and the selection kept there.
fn apply(
    ed: &mut Editor,
    session: Option<&mut PlaySession>,
    commands: Vec<Command>,
) -> Vec<(Command, Outcome)> {
    let Some(s) = session.filter(|_| !commands.is_empty()) else {
        return ed.apply_all(commands);
    };
    s.whole_world(&mut ed.world);
    let outcomes = ed.apply_all(commands);
    s.hold(&mut ed.world, &ed.selection);
    outcomes
}

fn work(o: &mut Owned, w: Work) -> Report {
    let outcomes = apply(&mut o.ed, o.session.as_mut(), w.commands);
    let ticks = match (w.advance, o.session.as_mut()) {
        (Some((dt, held)), Some(s)) => s.advance_to_commands(&mut o.ed.world, dt, held),
        _ => 0,
    };
    // Editing: the collision grid's per-brush data follows the edits here,
    // off the UI thread, so F5 finds it ready.
    if o.session.is_none() {
        o.ed.refresh_grid_prep();
    }
    Report { outcomes, ticks }
}

pub(crate) type OwnerThread = Owner<Owned, Work, Report>;

pub(crate) fn owner_thread() -> OwnerThread {
    Owner::new("fio-sim", work)
}

/// An editor with no map: what the app holds while its own is away.
pub(crate) fn spare_editor() -> Editor {
    Editor::new(
        fio_world::World::default(),
        fio_entities::Registry::empty(Default::default()),
        crate::new_context(),
    )
}

impl App {
    /// Queue an edit: applied after this frame's UI, in order.
    pub(crate) fn edit(&mut self, c: Command) {
        // (Nor is the map changed on one of the machines that play on it.)
        if self.shares_play() && self.playing() && !matches!(c, Command::Select(_) | Command::PruneSelection) {
            self.ui.status = "Not while others play with you".into();
            return;
        }
        // A terrain stroke in hand was begun on the map as it is: after an
        // undo its terrain may be another, or gone. It is let go of.
        if matches!(c, Command::Undo | Command::Redo) {
            self.leave_stroke();
            self.drop_parts();
        }
        self.cmds.push(c);
    }

    /// Apply an edit now (and everything queued before it), for a caller
    /// that needs the result at once (Save before New/Exit, the property
    /// panel's defaults before it is read).
    pub(crate) fn edit_now(&mut self, c: Command) -> Outcome {
        self.edit(c);
        self.sim_home();
        self.last_outcome.take().unwrap_or(Outcome::Done)
    }

    /// This frame's commands, the editor told what Texture Lock needs.
    fn take_commands(&mut self) -> Vec<Command> {
        self.ed.texture_lock = self.ui.settings.prefs.texture_lock;
        if !self.ed.texture_lock {
            for name in self.ed.natural_textures() {
                if !self.ed.texture_sizes.contains_key(&name) {
                    let size = crate::ui::surface_inspector_ui::texture_size(
                        self.scene.textures.as_mut(),
                        Some(&name),
                    );
                    self.ed.texture_sizes.insert(name, size);
                }
            }
        }
        std::mem::take(&mut self.cmds)
    }

    /// Hand the editor and this frame's commands to the owner thread.
    pub(crate) fn send_edits(&mut self) {
        if self.cmds.is_empty() || self.owner.away() || self.session.is_some() {
            return;
        }
        let commands = self.take_commands();
        let spare = self
            .spare
            .take()
            .expect("a spare editor while the editor is home");
        let ed = std::mem::replace(&mut self.ed, spare);
        self.away_play = false;
        self.owner.send(
            Owned { ed, session: None },
            Work {
                commands,
                advance: None,
            },
        );
    }

    /// Hand the editor and the session to the owner thread to advance Play.
    pub(crate) fn send_ticks(&mut self, session: PlaySession, elapsed: f64, held: Held) {
        let commands = self.take_commands();
        let spare = self
            .spare
            .take()
            .expect("a spare editor while the editor is home");
        let ed = std::mem::replace(&mut self.ed, spare);
        self.away_play = true;
        self.owner.send(
            Owned {
                ed,
                session: Some(session),
            },
            Work {
                commands,
                advance: Some((elapsed, held)),
            },
        );
    }

    /// Take the editor (and Play's session) back from the owner thread,
    /// waiting for its work if it is still running, then apply the edits
    /// still queued, here.
    pub(crate) fn sim_home(&mut self) {
        if let Some(back) = self.owner.collect() {
            let Owned { ed, session } = back.state;
            self.spare = Some(std::mem::replace(&mut self.ed, ed));
            self.session = session;
            if self.away_play {
                self.ui.sim_ms = back.seconds * 1000.0;
            }
            if let Some(r) = back.report {
                self.sim_ticks += u64::from(r.ticks);
                self.report(r.outcomes);
            }
            if let Some(msg) = back.panic {
                if self.away_play {
                    // The tick did not finish: end Play, restoring the
                    // authored world.
                    self.toggle_play();
                    self.ui.status = format!("Play stopped: a simulation tick failed: {msg}");
                } else {
                    self.ui.status = format!("An edit failed: {msg}");
                }
            }
            self.away_play = false;
        }
        if !self.cmds.is_empty() {
            let commands = self.take_commands();
            let outcomes = apply(&mut self.ed, self.session.as_mut(), commands);
            self.report(outcomes);
        }
    }

    /// The World home and every record of it in memory: for whoever reads
    /// or changes any object it likes in Play (a map streaming from the
    /// disk holds the far ones' records there, `fio_sim::streaming::paging`).
    pub(crate) fn whole_world(&mut self) {
        self.sim_home();
        if let Some(s) = self.session.as_mut() {
            s.whole_world(&mut self.ed.world);
        }
    }

    /// Play's far records go to the disk, unless the map keeps itself in
    /// memory: to a file of this session's own in the user's cache folder,
    /// which is gone when Play stops.
    pub(crate) fn stream_play(&mut self) {
        let Some(s) = self.session.as_mut() else {
            return;
        };
        let options = PagingOptions {
            store: StoreOptions {
                dir: fio_app::user_paths::user_cache_dir(),
                ..Default::default()
            },
            map: self.ed.path.clone(),
        };
        if s.stream_from_disk(&self.ed.world, &options) {
            s.hold(&mut self.ed.world, &self.ed.selection);
        }
    }

    /// The status line for what the commands did (as the editor said when
    /// it called the operations itself).
    fn report(&mut self, outcomes: Vec<(Command, Outcome)>) {
        self.edits_applied += outcomes.len() as u64;
        use Command as C;
        use Outcome as O;
        for (c, o) in outcomes {
            if matches!(c, C::Clone { .. } | C::Paste) && self.ed.copies_refused > 0 {
                let said = "Only one of this entity is allowed per map - not copied.";
                self.ui
                    .console
                    .toast(fio_app::console::ToastLevel::Error, said, None);
            }
            let status = match (&c, &o) {
                (C::Delete, O::Count(n)) => Some(format!("Deleted {n}")),
                (C::Copy, O::Count(n)) => Some(format!("Copied {n}")),
                (C::Clone { .. }, O::Made(v)) => {
                    self.ui.flash_brushes(v);
                    Some(format!("Cloned {}", v.len()))
                }
                (C::CloneCarry { .. }, O::Made(v)) => (!v.is_empty())
                    .then(|| "Cloned — move the cursor and click to place (Esc cancels)".into()),
                (C::Paste, O::Made(v)) => {
                    self.ui.flash_brushes(v);
                    Some(format!("Pasted {}", v.len()))
                }
                (C::Undo, O::Stepped(Some(l))) => Some(format!("Undo {l}")),
                (C::Redo, O::Stepped(Some(l))) => Some(format!("Redo {l}")),
                (C::Release2d { .. } | C::Release3d, O::Changed(Some(l))) => Some(l.clone()),
                (_, O::Toast(m)) => {
                    // `show_toast(..., is_error=True)`: a card in the console.
                    if let (C::Curve(_), Err(m)) = (&c, m) {
                        self.ui
                            .console
                            .toast(fio_app::console::ToastLevel::Error, m, None);
                    }
                    Some(m.as_ref().unwrap_or_else(|e| e).clone())
                }
                (C::Curve(_), O::Changed(Some(l))) => Some(l.clone()),
                (C::Pick3d { .. }, O::Picked(Some(h))) => Some(format!(
                    "Selected {}",
                    crate::ui::object_label(&self.ed, *h)
                )),
                (C::PlaceEntity { .. } | C::PlaceReady { .. }, O::Placed(r)) => Some(match r {
                    Ok(_) => format!("Placed {}", placed(&c)),
                    Err(e) if e == fio_editor::editor::ONLY_ONE => {
                        self.ui
                            .console
                            .toast(fio_app::console::ToastLevel::Error, e, None);
                        e.clone()
                    }
                    Err(e) => format!("Place {} failed: {e}", placed(&c)),
                }),
                (C::PlacePortalPair { .. }, O::Placed(r)) => Some(match r {
                    Ok(_) => "Placed a linked portal pair".into(),
                    Err(e) => format!("Portal pair: {e}"),
                }),
                // View2D's Convert To toasts (nothing said when nothing changed).
                (_, O::Converted(r)) => match r {
                    Ok(m) if m.is_empty() => None,
                    Ok(m) | Err(m) => Some(m.clone()),
                },
                (C::AreaSelect { op, .. }, O::Area(r)) => Some(match r {
                    Ok(0) => format!("{}: nothing found", op.label()),
                    Ok(n) => format!("{}: {n} object(s)", op.label()),
                    Err(e) => e.to_string(),
                }),
                (C::Save | C::SaveAs(_), O::Saved(r)) => Some(match r {
                    Ok(p) => {
                        self.nav_save(p, matches!(c, C::SaveAs(_)));
                        self.note_recent(p);
                        self.prune_caches();
                        let how = if self.ed.minified { " (minified)" } else { "" };
                        format!("Saved{how} {}", p.display())
                    }
                    Err(e) => format!("Save failed: {e}"),
                }),
                (
                    C::CollisionEdit { .. } | C::CollisionSave { .. } | C::CollisionDiscard { .. },
                    O::Collision(note),
                ) => {
                    self.collision_note(matches!(c, C::CollisionSave { .. }), note);
                    None
                }
                _ => None,
            };
            if let Some(s) = status {
                self.ui.status = s;
            }
            self.last_outcome = Some(o);
        }
    }
}

/// What the 2D views' menu placed.
fn placed(c: &Command) -> &str {
    match c {
        Command::PlaceEntity { class, .. } => class,
        Command::PlaceReady { what, .. } => &what.label,
        _ => "it",
    }
}
