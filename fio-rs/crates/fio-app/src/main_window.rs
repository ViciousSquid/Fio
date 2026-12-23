//! The editor's window: its size and place, kept with the layout
//! (`save_layout`, `restore_layout`: Qt's `saveGeometry`), and its title
//! (`update_title`).

use crate::App;
use fio_app::docks::LAYOUT_SECTION;
use fio_app::settings::{get_ini, set_ini};
use winit::dpi::{PhysicalPosition, PhysicalSize};
use winit::window::{Window, WindowAttributes};

const KEY: &str = "window";

/// A window's place while it is not maximised, in pixels, and whether it is.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Place {
    at: Option<(i32, i32)>,
    size: (u32, u32),
    maximised: bool,
}

impl Place {
    fn read(ini: &str) -> Option<Place> {
        let text = get_ini(ini, LAYOUT_SECTION, KEY)?;
        let v: Vec<&str> = text.split(',').map(str::trim).collect();
        let [w, h, x, y, how] = v[..] else { return None };
        let size = (w.parse().ok()?, h.parse().ok()?);
        let at = x.parse().ok().zip(y.parse().ok());
        ((200..=32768).contains(&size.0) && (150..=32768).contains(&size.1)).then_some(Place { at, size, maximised: how == "max" })
    }

    fn write(&self) -> String {
        let (x, y) = self.at.map_or(("-".into(), "-".into()), |(x, y)| (x.to_string(), y.to_string()));
        format!("{},{},{x},{y},{}", self.size.0, self.size.1, if self.maximised { "max" } else { "own" })
    }

    /// Its place, if a title bar there would be on one of the `screens`
    /// (one unplugged since is not).
    fn on(&self, screens: &[((i32, i32), (u32, u32))]) -> Option<PhysicalPosition<i32>> {
        let (x, y) = self.at?;
        let bar = (i64::from(x) + i64::from(self.size.0) / 2, i64::from(y) + 10);
        let within = |v: i64, from: i32, len: u32| (i64::from(from)..i64::from(from) + i64::from(len)).contains(&v);
        screens.iter().any(|(p, s)| within(bar.0, p.0, s.0) && within(bar.1, p.1, s.1)).then_some(PhysicalPosition::new(x, y))
    }
}

fn screens(monitors: impl Iterator<Item = winit::monitor::MonitorHandle>) -> Vec<((i32, i32), (u32, u32))> {
    monitors.map(|m| (m.position().into(), m.size().into())).collect()
}

/// A new window's attributes, by the saved layout.
pub(crate) fn apply(attrs: WindowAttributes, el: &winit::event_loop::ActiveEventLoop, ini: &str) -> WindowAttributes {
    let Some(p) = Place::read(ini) else { return attrs.with_maximized(true) };
    let attrs = attrs.with_inner_size(PhysicalSize::new(p.size.0, p.size.1)).with_maximized(p.maximised);
    match p.on(&screens(el.available_monitors())) {
        Some(at) => attrs.with_position(at),
        None => attrs,
    }
}

/// A panel's window at `out`, if that is on a screen (else wherever the
/// desktop puts it).
pub(crate) fn placed(attrs: WindowAttributes, el: &winit::event_loop::ActiveEventLoop, out: fio_app::docks::Out) -> WindowAttributes {
    let p = Place { at: out.at, size: out.size, maximised: false };
    match p.on(&screens(el.available_monitors())) {
        Some(at) => attrs.with_position(at),
        None => attrs,
    }
}

impl App {
    /// `ini` with the window's place in it. Full screen, and while a game
    /// has the window, it keeps the one it had.
    pub(crate) fn store_window(&self, ini: &str) -> String {
        let Some(w) = self.window.as_ref().filter(|w| !self.kiosk.on && w.fullscreen().is_none() && self.opts.max_frames.is_none()) else { return ini.into() };
        let now = Place { at: w.outer_position().ok().map(Into::into), size: w.inner_size().into(), maximised: w.is_maximized() };
        // Maximised, its own size is the one it goes back to.
        let kept = Place::read(ini).filter(|_| now.maximised);
        let place = kept.map_or(now, |k| Place { maximised: true, ..k });
        if now.maximised && kept.is_none() {
            let size = winit::dpi::LogicalSize::new(1280.0, 800.0).to_physical::<u32>(w.scale_factor());
            return set_ini(ini, LAYOUT_SECTION, KEY, &Place { at: None, size: size.into(), maximised: true }.write());
        }
        set_ini(ini, LAYOUT_SECTION, KEY, &place.write())
    }

    /// View > Restore Layout: the window as it was saved.
    pub(crate) fn restore_window(&self, ini: &str) {
        let (Some(w), Some(p)) = (self.window.as_ref(), Place::read(ini)) else { return };
        if self.kiosk.on || w.fullscreen().is_some() {
            return;
        }
        w.set_maximized(p.maximised);
        if !p.maximised {
            let _ = w.request_inner_size(PhysicalSize::new(p.size.0, p.size.1));
            if let Some(at) = p.on(&screens(w.available_monitors())) {
                w.set_outer_position(at);
            }
        }
    }

    /// The title: the map's name, and `*` while it has unsaved changes.
    pub(crate) fn update_title(&mut self, window: &Window) {
        // (In Play the map is away with the simulation.)
        if self.owner.away() && !self.kiosk.on {
            return;
        }
        let title = self.window_title();
        if title != self.ui.title {
            window.set_title(&title);
            self.ui.title = title;
        }
    }

    pub(crate) fn window_title(&self) -> String {
        if self.kiosk.on {
            return "Fio".into();
        }
        let name = self.ed.path.as_ref().and_then(|p| p.file_name()).map_or("Untitled".into(), |n| n.to_string_lossy());
        let changed = self.ed.is_modified() || self.nav_unsaved();
        format!("Fio - {name}{}", if changed { " *" } else { "" })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_is_kept_and_one_on_no_screen_is_not_used() {
        let p = Place { at: Some((-1200, 40)), size: (900, 700), maximised: false };
        let ini = set_ini("", LAYOUT_SECTION, KEY, &p.write());
        assert_eq!(Place::read(&ini), Some(p));
        let both = [((0, 0), (1920, 1080)), ((-1920, 0), (1920, 1080))];
        assert_eq!(p.on(&both), Some(PhysicalPosition::new(-1200, 40)));
        assert_eq!(p.on(&both[..1]), None, "the second screen is gone");
        for bad in ["", "1,2", "0,0,0,0,own", "x,700,0,0,own", "99999999,700,0,0,max"] {
            assert_eq!(Place::read(&set_ini("", LAYOUT_SECTION, KEY, bad)), None, "{bad}");
        }
        let nowhere = Place { at: None, maximised: true, ..p };
        assert_eq!(Place::read(&set_ini("", LAYOUT_SECTION, KEY, &nowhere.write())), Some(nowhere));
    }
}
