//! The console's Soma controls (`editor/console_commands.py`:
//! `cmd_phys_gravity`, `cmd_phys_timescale`, `cmd_phys_friction`,
//! `cmd_phys_damping`, `cmd_phys_sleep`, `cmd_phys_info` / `phys`,
//! `cmd_phys_reset`, through `_set_physics_float`), on the session's
//! physics world. Messages are Python's; the console that runs them (the
//! app) checks Play first (`_require_play_mode`) and shows the lines and
//! the toast.
//!
//! Every control woken: `Soma.wake_all`, whose session form also asks
//! every body's gravity anew (`gravity_field` is always set in a Play
//! session), as the world's gravity may have changed.

use fio_logic::pystr::py_float_parse;
use fio_physics::soma::Soma;

use crate::sky_cycle::py_g;

/// The `phys_*` command names (and `phys`) this module runs.
pub const PHYS_COMMANDS: [&str; 8] = [
    "phys_gravity",
    "phys_timescale",
    "phys_friction",
    "phys_damping",
    "phys_sleep",
    "phys_info",
    "phys",
    "phys_reset",
];

/// What a command said: `debug_log` lines `(category, text)` and a toast.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Reply {
    pub lines: Vec<(&'static str, String)>,
    pub toast: Option<String>,
}

impl Reply {
    fn log(category: &'static str, text: String) -> Reply {
        Reply { lines: vec![(category, text)], toast: None }
    }
}

/// `wake_all()` as a Play session's Soma runs it (with its gravity field).
fn wake_all(soma: &mut Soma) {
    soma.wake_all();
    soma.gravity_known.fill(false);
}

/// `max(lo, min(hi, value))` with Python's `min`/`max` (a NaN compares
/// false, so `min(hi, nan)` is `hi`).
fn clamp(value: f64, lo: f64, hi: f64) -> f64 {
    let v = if value < hi { value } else { hi };
    if v > lo {
        v
    } else {
        lo
    }
}

/// `_set_physics_float(args, command, attr, minimum, maximum, label)`.
fn set_float(soma: &mut Soma, args: &str, command: &str, minimum: f64, maximum: f64, label: &str) -> Reply {
    let Some(value) = py_float_parse(args.trim()) else {
        return Reply::log("Error", format!("Usage: {command} <value>"));
    };
    let value = clamp(value, minimum, maximum);
    match command {
        "phys_gravity" => soma.gravity = value,
        "phys_timescale" => soma.time_scale = value,
        "phys_friction" => soma.controls.friction_scale = value,
        _ => soma.controls.damping_scale = value,
    }
    wake_all(soma);
    Reply::log("Info", format!("{label}: {}", py_g(value)))
}

fn controls(soma: &Soma) -> String {
    format!(
        "gravity={}, timescale={}, friction_scale={}, damping_scale={}, sleep={}",
        py_g(soma.gravity),
        py_g(soma.time_scale),
        py_g(soma.controls.friction_scale),
        py_g(soma.controls.damping_scale),
        if soma.controls.sleep_enabled { "ON" } else { "OFF" }
    )
}

/// Run one `phys_*` command on the session's Soma. `None` for a command
/// this module does not run.
pub fn run(soma: &mut Soma, cmd: &str, args: &str) -> Option<Reply> {
    Some(match cmd {
        "phys_gravity" => set_float(soma, args, cmd, -5000.0, 5000.0, "Physics gravity"),
        "phys_timescale" => set_float(soma, args, cmd, 0.0, 4.0, "Physics time scale"),
        "phys_friction" => set_float(soma, args, cmd, 0.0, 4.0, "Physics friction scale"),
        "phys_damping" => set_float(soma, args, cmd, 0.0, 4.0, "Physics damping scale"),
        "phys_sleep" => {
            let arg = if args.is_empty() { "toggle".to_string() } else { args.trim().to_lowercase() };
            soma.controls.sleep_enabled = match arg.as_str() {
                "on" | "1" | "true" => true,
                "off" | "0" | "false" => false,
                _ => !soma.controls.sleep_enabled,
            };
            wake_all(soma);
            let state = if soma.controls.sleep_enabled { "ON" } else { "OFF" };
            Reply {
                lines: vec![("Info", format!("Physics sleep set to {state}"))],
                toast: Some(format!("Physics sleep: {state}")),
            }
        }
        "phys_info" | "phys" => Reply::log("Info", format!("Physics: {}", controls(soma))),
        "phys_reset" => {
            soma.reset_controls();
            wake_all(soma);
            Reply {
                lines: vec![("Info", format!("Physics controls reset to defaults ({})", controls(soma)))],
                toast: Some("Physics controls reset".into()),
            }
        }
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use fio_physics::soma::BodyDesc;

    fn soma() -> Soma {
        let mut s = Soma::new();
        s.register(&BodyDesc {
            origin: [0.0, 10.0, 0.0],
            rotation: None,
            local_centre: [0.0; 3],
            local_half: [10.0; 3],
            rolls: false,
            topples: false,
            round: false,
            mass: 20.0,
            bounciness: 0.0,
            falls: true,
            coarse: false,
            angular_damping: 0.0,
            drop_spin: [0.0; 3],
            friction: 0.55,
            linear_damping: 0.08,
            solid: true,
            physics_enabled: true,
            inactive: false,
            tier: 0,
            mesh: None,
            faces: None,
        });
        s
    }

    #[test]
    fn a_control_is_clamped_set_and_wakes_every_body() {
        let mut s = soma();
        assert!(!s.rows.awake[0]);
        let r = run(&mut s, "phys_gravity", " 9000 ").unwrap();
        assert_eq!(r.lines, [("Info", "Physics gravity: 5000".to_string())]);
        assert_eq!(s.gravity, 5000.0);
        assert!(s.rows.awake[0] && !s.gravity_known[0]);
        run(&mut s, "phys_timescale", "0.25");
        run(&mut s, "phys_friction", "-1");
        run(&mut s, "phys_damping", "nan");
        assert_eq!((s.time_scale, s.controls.friction_scale), (0.25, 0.0));
        assert_eq!(s.controls.damping_scale, 4.0, "Python's min(4.0, nan) is 4.0");
        let r = run(&mut s, "phys_timescale", "fast").unwrap();
        assert_eq!(r.lines, [("Error", "Usage: phys_timescale <value>".to_string())]);
        assert_eq!(s.time_scale, 0.25);
    }

    #[test]
    fn sleep_toggles_and_reset_restores_the_defaults() {
        let mut s = soma();
        let r = run(&mut s, "phys_sleep", "").unwrap();
        assert_eq!(r.toast.as_deref(), Some("Physics sleep: OFF"));
        assert_eq!(r.lines, [("Info", "Physics sleep set to OFF".to_string())]);
        run(&mut s, "phys_sleep", "ON");
        assert!(s.controls.sleep_enabled);
        run(&mut s, "phys_gravity", "-100");
        let r = run(&mut s, "phys", "").unwrap();
        assert_eq!(
            r.lines[0].1,
            "Physics: gravity=-100, timescale=1, friction_scale=1, damping_scale=1, sleep=ON"
        );
        let r = run(&mut s, "phys_reset", "").unwrap();
        assert_eq!(r.toast.as_deref(), Some("Physics controls reset"));
        assert!(r.lines[0].1.starts_with("Physics controls reset to defaults (gravity="), "{:?}", r.lines);
        assert_eq!(s.gravity, -fio_physics::rules::SV_GRAVITY);
        assert!(run(&mut s, "phys_mode", "").is_none());
    }
}
