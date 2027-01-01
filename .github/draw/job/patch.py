"puts the filming code into a copy of the source (argv 1): not for the repository"
import sys; R=sys.argv[1]+'/'
def sub(f,a,b,n=1):
    s=open(R+f).read(); assert s.count(a)>=1,(f,a); open(R+f,'w').write(s.replace(a,b,n))
sub('app/fio-app/src/main.rs','''        self.play_cam = Some(cam);
        self.gui_play.read(s);''','''        if let Some(c) = no_window::fly_now() {
            (cam.pos, cam.yaw, cam.pitch, cam.fov_y) = ([c[0], c[1], c[2]], c[3], c[4], c[5]);
            (cam.view, cam.clip) = (None, None);
            self.play_view = hud::View { mode: CameraMode::ThirdPerson, aim: None, player: cam.pos.map(f64::from) };
        }
        self.play_cam = Some(cam);
        self.gui_play.read(s);''')
sub('app/fio-app/src/no_window.rs','''    /// The whole run: every picture asked for''','''    /// The match is on, and the one at the keys only watches it.
    fn fly_begin(&mut self) -> Result<(), String> {
        for _ in 0..60_000 {
            self.sim_home();
            self.poll_loading();
            if self.playing() && self.loading.is_none() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        if !self.playing() {
            return Err("no match".into());
        }
        for n in 0..60 {
            if n == 30 {
                drop(self.game_press(crate::game_input::Press::Key(winit::keyboard::KeyCode::KeyV), false));
                self.game_release(crate::game_input::Press::Key(winit::keyboard::KeyCode::KeyV));
            }
            self.play_frame(crate::TICK_DT);
        }
        Ok(())
    }

    /// `FIO_FLY`: a match filmed along a cutscene's camera. `FIO_FLY_AT`: after
    /// so many seconds of it. With `FIO_FLY_NOTE` nothing is drawn: who was
    /// where is written there.
    fn fly(&mut self, path: &str, size: [u32; 2]) -> Result<(), String> {
        use std::io::Write;
        let doc = fio_json::parse(&std::fs::read_to_string(path).map_err(|e| e.to_string())?).map_err(|e| format!("{e:?}"))?;
        let n = |v: &fio_json::Value, k: &str| v.get(k).and_then(fio_json::Value::as_f64).unwrap_or(0.0);
        let mut keys: Vec<(f64, [f32; 6])> = Vec::new();
        for k in doc.get("camera").and_then(|c| c.as_array()).ok_or("no camera")? {
            let p = k.get("pos").and_then(|p| p.as_array()).ok_or("no pos")?;
            let p = [0, 1, 2].map(|i| p[i].as_f64().unwrap_or(0.0) as f32);
            keys.push((n(k, "time"), [p[0], p[1], p[2], (n(k, "yaw") as f32).to_radians(), (n(k, "pitch") as f32).to_radians(), n(k, "fov") as f32]));
        }
        let at = |t: f64| {
            let i = keys.partition_point(|k| k.0 <= t).clamp(1, keys.len() - 1);
            let (a, b) = (&keys[i - 1], &keys[i]);
            let f = ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0) as f32;
            std::array::from_fn(|k| a.1[k] + (b.1[k] - a.1[k]) * f)
        };
        let num = |k: &str| std::env::var(k).ok().and_then(|v| v.parse::<f64>().ok());
        self.fly_begin()?;
        let last = keys.last().ok_or("no keys")?.0;
        // (Who watches stays in one place: the same match, filmed or not.)
        let seat = at(0.0);
        let sit = |a: &mut App| {
            if let Some(s) = a.session.as_mut() {
                s.players.body.pos = fio_math::Vec3::new(seat[0], seat[1], seat[2]);
                s.players.body.velocity = Default::default();
            }
        };
        let mut out = match std::env::var("FIO_FLY_NOTE") {
            Ok(f) => Some(std::io::BufWriter::new(std::fs::File::create(f).map_err(|e| e.to_string())?)),
            Err(_) => None,
        };
        let mut note = |a: &App, t: u64| {
            let Some(out) = out.as_mut().filter(|_| t % 12 == 0) else { return };
            let _ = write!(out, "{:.2}", t as f64 / 60.0);
            let w = &a.ed.world.things;
            for row in 0..w.props.len() {
                let p = &w.props[row];
                let s = |k: &str| p.get(k).and_then(fio_json::Value::as_str).unwrap_or("");
                let hidden = p.get("hidden").is_some_and(fio_json::Value::truthy);
                let q = w.pos[row];
                if let n @ ("Rage" | "Rage 2" | "Haste") = s("name") {
                    let _ = write!(out, " !{},{:.0},{:.0},{:.0},{}", n.replace(' ', "_"), q.x, q.y, q.z, u8::from(!hidden && !p.get("collect_collected").is_some_and(fio_json::Value::truthy)));
                }
                if s("type") != "Monster" && s("type") != "monster" || hidden {
                    continue;
                }
                let dead = p.get("dead").is_some_and(fio_json::Value::truthy);
                let _ = write!(out, " {},{:.0},{:.0},{:.0},{},{:.0}", row, q.x, q.y, q.z, u8::from(dead), p.get("health").and_then(fio_json::Value::as_f64).unwrap_or(0.0));
            }
            let _ = writeln!(out);
        };
        if let Some(long) = num("FIO_FLY_LONG") {
            for t in 0..(long * 60.0) as u64 {
                sit(self);
                self.play_frame(crate::TICK_DT);
                self.sim_home();
                note(self, t);
            }
            return Ok(());
        }
        let begin = num("FIO_FLY_AT").unwrap_or(20.0);
        let (from, to) = (num("FIO_FLY_FROM").unwrap_or(0.0), num("FIO_FLY_TO").unwrap_or(last).min(last));
        let every = num("FIO_FLY_EVERY").unwrap_or(1.0) as u64;
        // (What is drawn before the film begins: textures, shadows, eyes.)
        let warm = 90.0 / 60.0;
        let mut t = 0u64;
        let first = ((begin + from) * 60.0).round() as u64;
        let end = ((begin + to) * 60.0).round() as u64;
        *FLY.lock().unwrap() = Some(at(from));
        while t < end {
            let time = t as f64 / 60.0 - begin;
            *FLY.lock().unwrap() = Some(at(time.max(from)));
            sit(self);
            let seen = t >= first && (t - first) % every == 0;
            if seen || time >= from - warm && every == 1 || t + 3 > first && t < first {
                self.frame_unseen(size)?;
            } else {
                self.play_frame(crate::TICK_DT);
                self.sim_home();
                self.sync_scene();
            }
            if let (true, Some(f), Some(g)) = (seen, &self.opts.film, &self.gfx) {
                let c = g.read_target(0).ok_or("no 3D view")?;
                f.borrow_mut().write_all(&c.ppm()).map_err(|e| format!("--film: {e}"))?;
            }
            note(self, t);
            t += 1;
        }
        Ok(())
    }

    /// The whole run: every picture asked for''')
sub('app/fio-app/src/no_window.rs','''        let frames = self.opts.max_frames.unwrap_or(FRAMES).max(1);''','''        if let Ok(path) = std::env::var("FIO_FLY") {
            return self.fly(&path, size);
        }
        let frames = self.opts.max_frames.unwrap_or(FRAMES).max(1);''')
s=open(R+'app/fio-app/src/no_window.rs').read(); i=s.index('\nimpl App {')
open(R+'app/fio-app/src/no_window.rs','w').write(s[:i]+'''
/// Where the filming camera is now.
static FLY: std::sync::Mutex<Option<[f32; 6]>> = std::sync::Mutex::new(None);
pub(crate) fn fly_now() -> Option<[f32; 6]> {
    *FLY.lock().unwrap()
}
'''+s[i:])
