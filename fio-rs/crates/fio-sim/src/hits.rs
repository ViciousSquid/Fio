//! The game is asked before a hit lands (Rust only).
//!
//! Every blow to a player, a monster or an explosive Prop comes through here
//! before it does anything: with a game whose code takes part
//! ([`Game::minds_hits`]), what lands is what its code answers
//! ([`Game::before_hit`]); without one nothing is built, drawn or asked. A
//! blow of nothing (or less) is none, and is not asked about; each pellet of
//! a shotgun is a blow of its own.
//!
//! An answer of 0 is a blow that never landed: no pain cry, mark, wound,
//! blood, anger or output. Below 0 heals, to no more than the top health
//! (what a monster began with; an explosive Prop's damage so far). One that
//! is no number changes nothing. A blast's push is its force's, not its
//! damage's, and stays.
//!
//! The game belongs to the session, and is lent ([`Hits::lend`]) to the
//! gameplay state for the phases that hurt: a game whose own code is running
//! (a wire or command it set off) is not asked in the middle of it.

use fio_ai::blow::{Blow, By};
use fio_ai::rng::PyRandom;
use fio_game::{Game, Hit};
use fio_world::{Handle, ObjectRef, World};

use crate::io_host::GameState;
use crate::players::Players;

/// The game's code while the session's hits may ask it.
#[derive(Default)]
pub struct Hits {
    game: Option<Box<dyn Game>>,
}

impl std::fmt::Debug for Hits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Hits").field("game", &self.game.is_some()).finish()
    }
}

impl Hits {
    /// The session's game, if it has one that minds hits, until
    /// [`Hits::give_back`]. False when there was none to lend (or it is lent
    /// already).
    pub(crate) fn lend(&mut self, from: &mut Option<Box<dyn Game>>) -> bool {
        if from.as_ref().is_some_and(|g| g.running() && g.minds_hits()) {
            self.game = from.take();
            return true;
        }
        false
    }

    pub(crate) fn give_back(&mut self, to: &mut Option<Box<dyn Game>>) {
        *to = self.game.take();
    }

    /// What lands instead of `damage`: `None` for as it is.
    fn ask(&mut self, damage: f64, hit: impl FnOnce() -> Hit) -> Option<f64> {
        let game = self.game.as_mut()?;
        if !(damage > 0.0) || !game.running() || !game.minds_hits() {
            return None;
        }
        let told = game.before_hit(&hit());
        (told.is_finite() && told != damage).then_some(told)
    }

    /// [`Hits::ask`] about a blow to `thing`, which has `health` left.
    pub fn ask_thing(
        &mut self,
        world: &World,
        players: &Players,
        thing: Handle,
        health: impl FnOnce() -> f64,
        damage: f64,
        blow: &Blow,
    ) -> Option<f64> {
        self.ask(damage, || Hit {
            victim: uuid(world, ObjectRef::Thing(thing)),
            attacker: name(world, players, blow.by),
            kind: blow.kind,
            weapon: blow.weapon.to_string(),
            damage,
            health: health(),
            from: blow.from.unwrap_or_else(|| {
                world.things.row(thing).map_or([0.0; 3], |r| world.things.pos[r].to_array())
            }),
        })
    }
}

/// An object's UUID.
fn uuid(world: &World, o: ObjectRef) -> String {
    let id = match o {
        ObjectRef::Thing(h) => world.things.row(h).map(|r| &world.things.ids[r]),
        ObjectRef::Brush(h) => world.brushes.row(h).map(|r| &world.brushes.ids[r]),
    };
    id.map(|id| id.to_string()).unwrap_or_default()
}

/// Whoever struck, as wires and games name them: a UUID, a player's word, or
/// nothing.
pub fn name(world: &World, players: &Players, by: By) -> String {
    match by {
        By::Nobody => String::new(),
        By::Object(o) => uuid(world, o),
        By::Player(id) => players.word(id),
    }
}

/// `damage` to the player at `place` in the list, asked about first, its cry
/// heard from where the player is; a blow from somewhere leaves a mark there.
#[allow(clippy::too_many_arguments)]
pub fn hurt_player(
    world: &World,
    players: &mut Players,
    place: usize,
    damage: f64,
    blow: &Blow,
    state: &mut GameState,
    rng: &mut PyRandom,
) {
    let (health, at) = (players[place].vitals.health, players[place].pos());
    let mut damage = damage;
    if health > 0.0 {
        let told = state.hits.ask(damage, || Hit {
            victim: players.word(players[place].id),
            attacker: name(world, players, blow.by),
            kind: blow.kind,
            weapon: blow.weapon.to_string(),
            damage,
            health,
            from: blow.from.unwrap_or(at),
        });
        if let Some(told) = told {
            if told <= 0.0 {
                let v = &mut players[place].vitals;
                v.health = (health - told).min(v.max_health).max(health);
                return;
            }
            damage = told;
        }
    }
    players[place].hurt(damage, blow.from, rng, &mut state.sounds);
    if health > 0.0 && players[place].vitals.health <= 0.0 {
        players[place].killed_by = name(world, players, blow.by);
    }
}
