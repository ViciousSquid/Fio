//! The smallest useful game: monsters near the player follow; blows on the
//! player are halved while the key `G` is held (the map's Player Start has to
//! list it in `game_keys`); the kills are counted, and kept in a saved game.

use fio_game_sdk::{game, Fio, Game, Hit, HitKind, Object};
use std::borrow::Cow;

const NEAR: f64 = 500.0;
const SPEED: f64 = 120.0;

#[derive(Default)]
struct Hello {
    player: Object,
    guarding: bool,
    kills: u32,
    // Kept from tick to tick, so that a tick makes no new lists.
    monsters: Vec<Object>,
    places: Vec<Option<[f64; 3]>>,
}

impl Hello {
    /// What a new game and a loaded one both need.
    fn begin(&mut self, fio: &Fio) {
        self.player = fio.object("!player");
        fio.listen(Object::NONE, "OnDeath");
    }
}

impl Game for Hello {
    fn start(&mut self, fio: &Fio) {
        self.begin(fio);
        // `game/data/greeting.txt`, when the game has one.
        let greeting = fio.data_text("greeting.txt");
        fio.log(
            greeting
                .as_deref()
                .map_or("Hello from the game.", str::trim),
        );
    }

    fn tick(&mut self, fio: &Fio, _dt: f64) {
        let Some(player) = fio.position(self.player) else {
            return;
        };
        fio.find_into("monster", &mut self.monsters);
        fio.positions(&self.monsters, &mut self.places);
        for (monster, place) in self.monsters.iter().zip(&self.places) {
            let Some(place) = place else { continue };
            let (x, z) = (player[0] - place[0], player[2] - place[2]);
            if x * x + z * z < NEAR * NEAR {
                fio.walk(*monster, x, z, SPEED);
            }
        }
    }

    fn output(
        &mut self,
        fio: &Fio,
        _source: Object,
        _output: &str,
        _value: &str,
        activator: Object,
    ) {
        if activator == self.player {
            self.kills += 1;
            fio.log(&format!("Kills: {}", self.kills));
        }
    }

    fn key(&mut self, _fio: &Fio, _player: Object, key: &str, down: bool) {
        if key == "G" {
            self.guarding = down;
        }
    }

    fn before_hit(&mut self, hit: &Hit) -> f64 {
        if hit.victim == self.player && self.guarding && hit.kind != HitKind::Fall {
            hit.damage / 2.0
        } else {
            hit.damage
        }
    }

    fn save(&mut self) -> Cow<'_, [u8]> {
        self.kills.to_le_bytes().to_vec().into()
    }

    fn load(&mut self, fio: &Fio, state: &[u8]) {
        self.begin(fio);
        self.kills = state.try_into().map(u32::from_le_bytes).unwrap_or(0);
    }
}

game!(Hello, before_hit);
