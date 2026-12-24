//! The Rust half of the comparative benchmark suite (`fio-rs/bench/`).
//!
//! * `--bench-suite OUT.json [--suite-frames N]`: map loading, map saving,
//!   the editor frame, 2D drawing, the Play tick and the Play render frame,
//!   each measured as `fio-rs/bench/python_fio.py` measures Python Fio, on
//!   the same map with the same scripted input.
//! * `--play-audit SECONDS --audit-json OUT.json`: Play as shipped (the
//!   simulation and render threads running, the window paced to 60 Hz,
//!   scripted input), reporting the CPU each thread used and the memory, as
//!   `tools/audit_play.py --loop` reports Python's.
//!
//! `fio-rs/bench/README.md` defines every number. Thread CPU and memory
//! come from `/proc` on Linux and from Mach on macOS (`probe`).

use std::path::PathBuf;
use std::time::{Duration, Instant};

use fio_json::{Map, Value};
use fio_sim::input::TickInput;
use fio_sim::Held;
use winit::event_loop::ActiveEventLoop;
use winit::keyboard::KeyCode;

use crate::gfx::ViewJob;
use crate::App;

pub(crate) struct SuiteOpts {
    pub map: PathBuf,
    pub out: PathBuf,
    /// Play frames measured (after 30 of warm-up), as `--frames` in
    /// `tools/bench_compare.py`.
    pub frames: u32,
}

pub(crate) struct AuditOpts {
    pub map: PathBuf,
    pub out: PathBuf,
    pub seconds: f64,
    pub load_s: f64,
    pub rss_start: f64,
    pub rss_loaded: f64,
}

/// What `--play-audit` has gathered so far.
pub(crate) struct Audit {
    opts: AuditOpts,
    /// Play settles for two seconds before the window is measured (as
    /// `audit_play.py`).
    settle_until: Instant,
    started: Option<(Instant, Vec<(u32, String, f64)>, u64)>,
    frame: u64,
    next_paint: Instant,
    paints: Vec<f64>,
    rss_timeline: Vec<f64>,
    last_rss: Instant,
}

/// `tools/bench_compare.py` `_script(frame)`: W held throughout, A as well
/// for 90 frames in every 180, the mouse turning -6 then +6 pixels a frame
/// for 45 frames each, and a shot every 20 frames. Returns (A held, mouse
/// dx, fire).
pub(crate) fn script(frame: u64) -> (bool, f64, bool) {
    let left = (frame / 90) % 2 == 1;
    let dx = if (frame / 45) % 2 == 1 { 6.0 } else { -6.0 };
    (left, dx, frame % 20 == 0)
}

pub(crate) use probe::{mem_mb, thread_cpu_s, threads_cpu};

/// What the process and its threads use, per platform: Linux reads
/// `/proc`; macOS asks Mach (`task_threads`, `thread_info`, `task_info`);
/// elsewhere the numbers are zero (the timings still stand).
#[cfg(target_os = "linux")]
mod probe {
    /// CPU seconds the calling thread has used (`/proc/thread-self/schedstat`:
    /// nanoseconds on the CPU).
    pub(crate) fn thread_cpu_s() -> f64 {
        std::fs::read_to_string("/proc/thread-self/schedstat")
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
            .map_or(0.0, |ns| ns / 1e9)
    }

    /// Every thread of the process: (id, name, CPU seconds).
    pub(crate) fn threads_cpu() -> Vec<(u32, String, f64)> {
        let mut out = Vec::new();
        let Ok(dir) = std::fs::read_dir("/proc/self/task") else {
            return out;
        };
        for e in dir.flatten() {
            let Some(tid) = e.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else {
                continue;
            };
            let base = e.path();
            let name = std::fs::read_to_string(base.join("comm"))
                .unwrap_or_default()
                .trim()
                .to_string();
            let ns = std::fs::read_to_string(base.join("schedstat"))
                .ok()
                .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
                .unwrap_or(0.0);
            out.push((tid, name, ns / 1e9));
        }
        out
    }

    /// (resident, peak resident) in MB, from `/proc/self/status`.
    pub(crate) fn mem_mb() -> (f64, f64) {
        let text = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
        let kb = |key: &str| {
            text.lines()
                .find_map(|l| l.strip_prefix(key))
                .and_then(|v| v.split_whitespace().next()?.parse::<f64>().ok())
                .unwrap_or(0.0)
        };
        (kb("VmRSS:") / 1024.0, kb("VmHWM:") / 1024.0)
    }
}

#[cfg(target_os = "macos")]
#[allow(deprecated)] // libc's Mach bindings point at the mach2 crate
mod probe {
    extern "C" {
        // <mach/mach_port.h>; not in libc.
        fn mach_port_deallocate(
            task: libc::mach_port_t,
            name: libc::mach_port_t,
        ) -> libc::kern_return_t;
    }

    fn secs(t: libc::time_value_t) -> f64 {
        t.seconds as f64 + t.microseconds as f64 / 1e6
    }

    /// CPU seconds the calling thread has used.
    pub(crate) fn thread_cpu_s() -> f64 {
        let mut ts = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        // SAFETY: a valid out-pointer for the calling thread's clock.
        if unsafe { libc::clock_gettime(libc::CLOCK_THREAD_CPUTIME_ID, &mut ts) } != 0 {
            return 0.0;
        }
        ts.tv_sec as f64 + ts.tv_nsec as f64 / 1e9
    }

    /// Every thread of the process: (Mach port, name, CPU seconds). The
    /// main thread is unnamed on macOS: it is named after the process, as
    /// Linux names it.
    pub(crate) fn threads_cpu() -> Vec<(u32, String, f64)> {
        let mut out = Vec::new();
        // SAFETY: Mach calls on this task with out-pointers they fill; the
        // thread array and its ports are released after use.
        unsafe {
            let task = libc::mach_task_self();
            let mut list: libc::thread_act_array_t = std::ptr::null_mut();
            let mut n: libc::mach_msg_type_number_t = 0;
            if libc::task_threads(task, &mut list, &mut n) != libc::KERN_SUCCESS {
                return out;
            }
            for i in 0..n as usize {
                let port = *list.add(i);
                let mut info: libc::thread_basic_info = std::mem::zeroed();
                let mut count = libc::THREAD_BASIC_INFO_COUNT;
                let ok = libc::thread_info(
                    port,
                    libc::THREAD_BASIC_INFO as libc::thread_flavor_t,
                    &mut info as *mut _ as libc::thread_info_t,
                    &mut count,
                ) == libc::KERN_SUCCESS;
                let mut name = String::new();
                let pt = libc::pthread_from_mach_thread_np(port);
                if pt != 0 as libc::pthread_t {
                    let mut buf = [0 as libc::c_char; 64];
                    if libc::pthread_getname_np(pt, buf.as_mut_ptr(), buf.len()) == 0 {
                        name = std::ffi::CStr::from_ptr(buf.as_ptr())
                            .to_string_lossy()
                            .into_owned();
                    }
                }
                if name.is_empty() && i == 0 {
                    name = "fio-app".into();
                }
                if ok {
                    out.push((port, name, secs(info.user_time) + secs(info.system_time)));
                }
                mach_port_deallocate(task, port);
            }
            libc::vm_deallocate(
                task,
                list as libc::vm_address_t,
                n as libc::vm_size_t * std::mem::size_of::<libc::thread_act_t>() as libc::vm_size_t,
            );
        }
        out
    }

    /// (resident, peak resident) in MB (`task_info`, `getrusage`: bytes).
    pub(crate) fn mem_mb() -> (f64, f64) {
        // SAFETY: out-pointers sized as the calls expect.
        unsafe {
            let mut info: libc::mach_task_basic_info = std::mem::zeroed();
            let mut count = libc::MACH_TASK_BASIC_INFO_COUNT;
            let rss = if libc::task_info(
                libc::mach_task_self(),
                libc::MACH_TASK_BASIC_INFO,
                &mut info as *mut _ as libc::task_info_t,
                &mut count,
            ) == libc::KERN_SUCCESS
            {
                info.resident_size as f64
            } else {
                0.0
            };
            let mut ru: libc::rusage = std::mem::zeroed();
            libc::getrusage(libc::RUSAGE_SELF, &mut ru);
            let mb = 1024.0 * 1024.0;
            (rss / mb, (ru.ru_maxrss as f64 / mb).max(rss / mb))
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
mod probe {
    pub(crate) fn thread_cpu_s() -> f64 {
        0.0
    }
    pub(crate) fn threads_cpu() -> Vec<(u32, String, f64)> {
        Vec::new()
    }
    pub(crate) fn mem_mb() -> (f64, f64) {
        (0.0, 0.0)
    }
}

fn ms(t: Instant) -> f64 {
    t.elapsed().as_secs_f64() * 1000.0
}

fn num(x: f64) -> Value {
    Value::Float((x * 1000.0).round() / 1000.0)
}

fn pct(sorted: &[f64], q: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    sorted[((sorted.len() - 1) as f64 * q).round() as usize]
}

/// Median, p95, p99, worst, mean, min and count of `v` (milliseconds).
fn stats(v: &[f64]) -> Value {
    let mut s = v.to_vec();
    s.sort_by(f64::total_cmp);
    let mut m = Map::new();
    m.insert("median", num(pct(&s, 0.5)));
    m.insert("p95", num(pct(&s, 0.95)));
    m.insert("p99", num(pct(&s, 0.99)));
    m.insert("max", num(s.last().copied().unwrap_or(0.0)));
    m.insert("mean", num(s.iter().sum::<f64>() / s.len().max(1) as f64));
    m.insert("min", num(s.first().copied().unwrap_or(0.0)));
    m.insert("n", Value::Int(s.len() as i64));
    Value::Object(m)
}

/// Thread names without their running number (`fio-par-3` -> `fio-par`).
fn thread_kind(name: &str) -> String {
    name.trim_end_matches(|c: char| c.is_ascii_digit())
        .trim_end_matches(['-', ':', '_'])
        .to_string()
}

fn write(path: &PathBuf, v: &Value) {
    let text = fio_json::dumps_indent(v, 2);
    match std::fs::write(path, &text) {
        Ok(()) => println!("fio-app: benchmark written to {}", path.display()),
        Err(e) => eprintln!("fio-app: {}: {e}", path.display()),
    }
}

impl App {
    /// `--bench-suite`: every stepped measurement, then exit.
    pub(crate) fn run_suite(&mut self, el: &ActiveEventLoop, o: SuiteOpts) {
        let mut out = Map::new();
        out.insert("engine", Value::Str("rust".into()));
        out.insert(
            "map",
            Value::Str(
                o.map
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
            ),
        );
        if let Some(g) = self.gfx_home() {
            let info = &g.adapter_info;
            out.insert(
                "adapter",
                Value::Str(format!("{} ({:?})", info.name, info.backend)),
            );
        }
        out.insert("renderer", Value::Str(self.renderer.name().into()));
        out.insert("brushes", Value::Int(self.ed.world.brushes.len() as i64));
        out.insert("things", Value::Int(self.ed.world.things.len() as i64));

        // Map loading: the file to an editor World with its render tables
        // (brush meshes, 2D outlines, the entity table and sprites), ready
        // to draw. Textures are decoded per map here (Python preloads every
        // texture at start-up), so they are timed apart.
        let (mut load, mut load_tex) = (Vec::new(), Vec::new());
        for _ in 0..3 {
            let t = Instant::now();
            let registry = fio_editor::default_registry(Some(&self.root));
            let Ok(mut ed) = fio_editor::Editor::open(&o.map, registry, crate::new_context())
            else {
                eprintln!("fio-app: {} did not open", o.map.display());
                el.exit();
                return;
            };
            let mut scene = fio_app::scene::Scene::new();
            let mut textures = fio_app::textures::Textures::new(&self.root);
            if let Some(t) = &self.scene.textures {
                textures.set_budget(t.budget.clone());
            }
            scene.textures = Some(textures);
            let mut models = fio_app::models::Models::new(&self.root);
            models.blocking = true;
            scene.models = Some(models);
            scene.sync(&mut ed.world, &ed.selection);
            scene.sync_entities(&ed.world, None, self.cam.pos.map(f64::from));
            load.push(ms(t));
            if let Some(tx) = scene.textures.as_mut() {
                tx.wait();
            }
            load_tex.push(ms(t));
        }
        out.insert("load_ms", stats(&load));
        out.insert("load_with_textures_ms", stats(&load_tex));

        // Map saving: the open map encoded as the editor saves it (indented
        // JSON and its paint file) and written atomically, without the
        // backup copy an explicit save also keeps.
        let tmp = std::env::temp_dir().join(format!("fio-bench-{}.json", std::process::id()));
        let mut save = Vec::new();
        for _ in 0..3 {
            let t = Instant::now();
            match self.ed.map_text(false) {
                Ok((text, stamps)) => {
                    if let Err(e) =
                        fio_format::fileio::commit_map_texts(&tmp, &text, stamps.as_ref())
                    {
                        eprintln!("fio-app: save: {e}");
                    }
                }
                Err(e) => eprintln!("fio-app: save: {e:?}"),
            }
            save.push(ms(t));
        }
        let _ = std::fs::remove_file(&tmp);
        out.insert("save_ms", stats(&save));

        // The editor frame: the whole window (UI, the three 2D views and the
        // 3D view) with the map open and nothing changing; wall time per
        // frame in a steady loop, and the UI thread's CPU.
        let (mut wall, mut cpu) = (Vec::new(), Vec::new());
        for i in 0..150 {
            let (t, c) = (Instant::now(), thread_cpu_s());
            self.redraw(el);
            if i >= 30 {
                wall.push(ms(t));
                cpu.push((thread_cpu_s() - c) * 1000.0);
            }
        }
        self.render_home();
        out.insert("editor_frame_ms", stats(&wall));
        out.insert("editor_frame_cpu_ms", stats(&cpu));

        // 2D drawing: the three orthographic views (Top, Front, Side), each
        // 640x480 and framed on the whole map, drawn again after a pan
        // (every frame moves each view's centre), to completion.
        let (lo, hi) = self.scene.bounds;
        let mut views: Vec<(fio_editor::ViewKind, fio_app::view2d::View2D)> = Vec::new();
        for (idx, kind) in fio_editor::ViewKind::ALL.into_iter().enumerate() {
            let (i1, i2) = kind.axes();
            let mut v = self.ui.views[idx];
            v.frame([lo[i1], lo[i2]], [hi[i1], hi[i2]], [640.0, 480.0]);
            views.push((kind, v));
        }
        let mut draw2d = Vec::new();
        for i in 0..90 {
            let jobs: Vec<ViewJob> = views
                .iter_mut()
                .enumerate()
                .map(|(idx, (kind, v))| {
                    v.center[0] += 2.0;
                    v.center[1] += 1.0;
                    ViewJob::D2 {
                        slot: 1 + idx,
                        pool: idx,
                        u: self.view2d_uniform(*kind, v, 1.0),
                    }
                })
                .collect();
            if let Some(g) = self.gfx_home() {
                for idx in 0..3 {
                    g.view_texture(1 + idx, 640, 480);
                }
                let t = g.bench_views(&jobs);
                if i >= 10 {
                    draw2d.push(t);
                }
            }
        }
        out.insert("draw_2d_ms", stats(&draw2d));

        // Play, stepped one tick a frame (`tools/bench_compare.py`): the
        // tick (logic, then the monster AI every other tick), then the
        // frame (publication to the render tables, the 3D view drawn at
        // 640x360 and finished).
        self.toggle_play();
        let (mut ticks, mut renders) = (Vec::new(), Vec::new());
        if self.session.is_some() {
            if let Some(g) = self.gfx_home() {
                g.view_texture(0, 640, 360);
            }
            for i in 0..(30 + u64::from(o.frames)) {
                let (left, dx, fire) = script(i);
                let input = TickInput {
                    keys: Held {
                        forward: true,
                        left,
                        ..Default::default()
                    }
                    .to_keys(),
                    mouse: (dx, 0.0),
                    shoot: fire,
                    ..Default::default()
                };
                let s = self.session.as_mut().expect("playing");
                let t = Instant::now();
                s.step(&mut self.ed.world, &input);
                s.step_monster_ai(&mut self.ed.world);
                let tick = ms(t);
                let t = Instant::now();
                self.sync_scene();
                let cam =
                    crate::camera_from_eye(&self.session.as_ref().expect("playing").eye_now());
                if let Some(g) = self.gfx_home() {
                    g.bench_views(&[ViewJob::D3(cam)]);
                }
                if i >= 30 {
                    ticks.push(tick);
                    renders.push(ms(t));
                }
            }
            out.insert("played", Value::Bool(true));
            self.toggle_play();
        } else {
            out.insert("played", Value::Bool(false));
        }
        out.insert("play_tick_ms", stats(&ticks));
        out.insert("render_frame_ms", stats(&renders));
        let (rss, peak) = mem_mb();
        out.insert("rss_end_mb", num(rss));
        out.insert("rss_peak_mb", num(peak));
        write(&o.out, &Value::Object(out));
        self.sim_home();
        self.render_home();
        el.exit();
    }

    /// `--play-audit`: before a frame, the scripted input.
    pub(crate) fn audit_input(&mut self) {
        let Some(a) = self.audit.as_mut() else { return };
        let (left, dx, fire) = script(a.frame);
        a.frame += 1;
        self.keys.insert(KeyCode::KeyW);
        if left {
            self.keys.insert(KeyCode::KeyA);
        } else {
            self.keys.remove(&KeyCode::KeyA);
        }
        self.mouse.0 += dx;
        if fire {
            self.shot = true;
        }
    }

    /// `--play-audit`: after a frame, its time; then wait for the next
    /// 60 Hz slot. Ends the run (report, exit) when the time is up.
    pub(crate) fn audit_frame(&mut self, el: &ActiveEventLoop, frame_start: Instant) -> bool {
        let Some(a) = self.audit.as_mut() else {
            return false;
        };
        let now = Instant::now();
        if a.started.is_none() {
            if now >= a.settle_until {
                let ticks = self.hud.map_or(0, |h| h.1);
                a.started = Some((now, threads_cpu(), ticks));
                a.last_rss = now;
            }
        } else {
            a.paints.push(frame_start.elapsed().as_secs_f64() * 1000.0);
            if now.duration_since(a.last_rss).as_secs_f64() >= 2.0 {
                a.last_rss = now;
                a.rss_timeline.push(mem_mb().0);
            }
        }
        if let Some((t0, _, _)) = &a.started {
            if now.duration_since(*t0).as_secs_f64() >= a.opts.seconds {
                self.finish_audit(el);
                return true;
            }
        }
        // Paced as Python's view: at most one frame a 60th of a second.
        let a = self.audit.as_mut().expect("auditing");
        a.next_paint = (a.next_paint + Duration::from_secs_f64(1.0 / 60.0)).max(now);
        let wait = a.next_paint.saturating_duration_since(Instant::now());
        if !wait.is_zero() {
            std::thread::sleep(wait);
        }
        false
    }

    fn finish_audit(&mut self, el: &ActiveEventLoop) {
        let Some(a) = self.audit.take() else { return };
        let Some((t0, cpu0, ticks0)) = a.started else {
            return;
        };
        let seconds = t0.elapsed().as_secs_f64();
        self.render_home();
        let cpu1 = threads_cpu();
        let ticks1 = self.hud.map_or(0, |h| h.1);
        let rss_playing = mem_mb().0;
        // CPU per kind of thread, in cores (CPU seconds per second).
        let mut kinds: Vec<(String, f64)> = Vec::new();
        for (tid, name, s1) in &cpu1 {
            let s0 = cpu0.iter().find(|(t, _, _)| t == tid).map_or(0.0, |x| x.2);
            let kind = if name == "fio-app" {
                "main".to_string()
            } else {
                thread_kind(name)
            };
            match kinds.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, v)) => *v += (s1 - s0) / seconds,
                None => kinds.push((kind, (s1 - s0) / seconds)),
            }
        }
        kinds.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut by_thread = Map::new();
        for (k, v) in kinds.iter().filter(|(_, v)| *v > 0.005) {
            by_thread.insert(k.clone(), num(*v));
        }
        let total: f64 = kinds.iter().map(|(_, v)| v).sum();
        let mut paints = a.paints.clone();
        paints.sort_by(f64::total_cmp);
        let mut out = Map::new();
        out.insert("engine", Value::Str("rust".into()));
        out.insert("renderer", Value::Str(self.renderer.name().into()));
        out.insert(
            "map",
            Value::Str(
                a.opts
                    .map
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into(),
            ),
        );
        out.insert("seconds", num(seconds));
        out.insert("played", Value::Bool(self.playing()));
        if let Some(g) = self.gfx.as_ref() {
            let [w, h] = g.view_size(0);
            out.insert(
                "view_3d",
                Value::Array(vec![Value::Int(w.into()), Value::Int(h.into())]),
            );
        }
        out.insert("load_s", num(a.opts.load_s));
        let mut rss = Map::new();
        rss.insert("start", num(a.opts.rss_start));
        rss.insert("loaded", num(a.opts.rss_loaded));
        rss.insert("playing", num(rss_playing));
        rss.insert("peak", num(mem_mb().1));
        rss.insert(
            "timeline",
            Value::Array(a.rss_timeline.iter().map(|v| num(*v)).collect()),
        );
        out.insert("rss_mb", Value::Object(rss));
        out.insert("cpu_cores_total", num(total));
        out.insert("cpu_cores_by_thread", Value::Object(by_thread));
        out.insert(
            "ticks_per_s",
            num(ticks1.saturating_sub(ticks0) as f64 / seconds),
        );
        out.insert("paints_per_s", num(paints.len() as f64 / seconds));
        let mut p = Map::new();
        p.insert("p50", num(pct(&paints, 0.5)));
        p.insert("p95", num(pct(&paints, 0.95)));
        p.insert("p99", num(pct(&paints, 0.99)));
        p.insert("max", num(paints.last().copied().unwrap_or(0.0)));
        out.insert("paint_ms", Value::Object(p));
        write(&a.opts.out, &Value::Object(out));
        self.sim_home();
        self.render_home();
        el.exit();
    }
}

impl Audit {
    pub(crate) fn new(opts: AuditOpts) -> Self {
        let now = Instant::now();
        Audit {
            opts,
            settle_until: now + Duration::from_secs(2),
            started: None,
            frame: 0,
            next_paint: now,
            paints: Vec::new(),
            rss_timeline: Vec::new(),
            last_rss: now,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The script is `bench_compare._script`'s.
    #[test]
    fn script_matches_python() {
        assert_eq!(script(0), (false, -6.0, true));
        assert_eq!(script(45), (false, 6.0, false));
        assert_eq!(script(90), (true, -6.0, false));
        assert_eq!(script(180), (false, -6.0, true));
        assert_eq!(thread_kind("fio-par-12"), "fio-par");
        assert_eq!(thread_kind("llvmpipe-3"), "llvmpipe");
    }
}
