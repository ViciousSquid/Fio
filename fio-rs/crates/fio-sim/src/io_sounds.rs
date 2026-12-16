//! The Speaker's inputs: `PlaySound`, `StopSound`, `Toggle`, `SetVolume`.
//!
//! Python reference: `editor/io_handlers.py` (`speaker_play`,
//! `speaker_stop`, `speaker_toggle`, `speaker_set_volume`). A play queues a
//! request for the audio layer (`crate::sounds`), carrying the Speaker's
//! position and radius unless it is global; a stop queues the stop of its
//! channel. Its `state` is written through the write log (Stop restores it).

use fio_geometry::py::{py_float, py_str};
use fio_json::{Map, Value};
use fio_logic::manager::{IoHost, IoManager};
use fio_logic::EntityRef;
use fio_world::ObjectRef;

use crate::io_host::Host;
use crate::sounds::{Owner, Play, SoundRequest, SPEAKER_RADIUS};

impl Host<'_> {
    pub(crate) fn speaker_input(&mut self, io: &mut IoManager, target: EntityRef, input: &str, param: &str) -> Result<(), String> {
        match input {
            "playsound" => self.speaker_play(io, target),
            "stopsound" => {
                self.speaker_stop(io, target);
                Ok(())
            }
            "toggle" => {
                let on = self
                    .props(target)
                    .and_then(|p| p.get("state"))
                    .is_some_and(|v| matches!(v, Value::Str(s) if &**s == "on"));
                if on {
                    self.speaker_stop(io, target);
                    Ok(())
                } else {
                    self.speaker_play(io, target)
                }
            }
            "setvolume" => {
                // `max(0.0, min(1.0, _finite(param)))`; a bad number is ignored.
                if let Some(v) = fio_logic::handlers::finite(param) {
                    let v = if v < 1.0 { v } else { 1.0 };
                    let v = if 0.0 < v { v } else { 0.0 };
                    self.edit_speaker(target, |p| {
                        p.insert("volume", Value::Float(v));
                    });
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn edit_speaker(&mut self, target: EntityRef, f: impl FnOnce(&mut Map)) {
        let Some(o) = self.index.object(target) else { return };
        self.writes.begin(self.world, o, false);
        let rec = match o {
            ObjectRef::Brush(h) => self.world.brush_record_mut(h),
            ObjectRef::Thing(h) => self.world.thing_props_mut(h),
        };
        if let Some(r) = rec {
            f(r);
        }
        self.writes.flush_one(self.world, o);
    }

    fn set_state(&mut self, target: EntityRef, on: bool) {
        self.edit_speaker(target, |p| {
            p.insert("state", Value::Str(if on { "on" } else { "off" }.into()));
        });
    }

    /// `speaker_play(entity, param, logic)`.
    fn speaker_play(&mut self, io: &mut IoManager, target: EntityRef) -> Result<(), String> {
        let Some(props) = self.props(target) else { return Ok(()) };
        let name = props.get("name").map(py_str).unwrap_or_else(|| "unnamed".into());
        let file = props.get("sound_file").cloned().unwrap_or(Value::Str("".into()));
        let volume = match props.get("volume") {
            None => 1.0,
            Some(v) => py_float(v).ok_or_else(|| format!("could not convert to float: {}", py_str(v)))?,
        };
        let looping = props.get("looping").is_some_and(Value::truthy);
        let global = props.get("global").is_some_and(Value::truthy);
        // `max(0.0, float(radius))`, 512 when it is not a number.
        let radius = match props.get("radius") {
            None => SPEAKER_RADIUS,
            Some(v) => match py_float(v) {
                Some(r) => {
                    if r > 0.0 {
                        r
                    } else {
                        0.0
                    }
                }
                None => SPEAKER_RADIUS,
            },
        };
        if !file.truthy() {
            self.set_state(target, true);
            IoHost::log(self, "Error", &format!("No sound file configured for speaker '{name}'!"));
            return Ok(());
        }
        let raw = py_str(&file);
        let Some(path) = fio_format::audio_paths::speaker_sound_path(&raw) else {
            IoHost::log(
                self,
                "Error",
                &format!("Speaker '{name}': '{raw}' is not in assets/sounds or assets/music; not played."),
            );
            return Ok(());
        };
        self.set_state(target, true);
        let Some(h) = self.index.thing_handle(target) else { return Ok(()) };
        let position = if global {
            None
        } else {
            self.world.things.row(h).map(|r| self.world.things.pos[r].to_array())
        };
        let mut play = Play::new(path, volume).owned(Owner::Thing(h));
        play.looping = looping;
        play.position = position;
        play.radius = Some(radius);
        play.global = global;
        self.state.sounds.push(SoundRequest::Play(play));
        io.fire_output(self, target, "OnSoundStarted", None, None);
        Ok(())
    }

    /// `speaker_stop(entity, param, logic)`.
    fn speaker_stop(&mut self, io: &mut IoManager, target: EntityRef) {
        self.set_state(target, false);
        if let Some(h) = self.index.thing_handle(target) {
            self.state.sounds.push(SoundRequest::Stop(Owner::Thing(h)));
        }
        io.fire_output(self, target, "OnSoundFinished", None, None);
    }
}
