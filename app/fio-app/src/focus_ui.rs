//! The Scene Hierarchy's "Focus on" (`MainWindow.focus_on_object`,
//! `focus_on_bounds`).

use fio_editor::ViewKind;
use fio_world::ObjectRef;

use crate::App;

impl App {
    /// `SceneHierarchy.focus_on(targets)`: every view centred on them, the
    /// 3D view as it is turned.
    pub(crate) fn focus_on(&mut self, targets: &[ObjectRef]) {
        let Some((mid, radius)) = fio_app::hierarchy::focus_target(&self.ed.world, targets) else { return };
        if let [one] = targets {
            let name = fio_editor::link::fields(&self.ed.world, *one).and_then(|p| p.get("name")?.as_str()).unwrap_or("");
            self.ui.status = format!("Focused on {}", if name.is_empty() { "object" } else { name });
        }
        for (i, kind) in ViewKind::ALL.iter().enumerate() {
            let (a1, a2) = kind.axes();
            let v = &mut self.ui.views[i];
            v.center = [mid[a1], mid[a2]];
            let least = self.ui.view2d_least[i];
            if least > 0.0 {
                v.zoom = (f64::from(least) / (radius * 6.0)).clamp(0.05, 8.0);
            }
            // A view not shown yet is not to be framed on the map instead.
            self.ui.framed[i] = true;
        }
        let f = self.cam.forward();
        let back = (radius * 3.0).max(128.0);
        self.cam.pos = std::array::from_fn(|k| (mid[k] - f64::from(f[k]) * back) as f32);
        self.request_redraw();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn focus_knows_sizes() {
        let cx = fio_entities::EntityContext::deterministic();
        let mut ed = fio_editor::Editor::new_map(fio_editor::default_registry(None), cx).unwrap();
        let fio_editor::Outcome::Placed(Ok(h)) = ed.apply(&fio_editor::Command::PlaceEntity {
            class: "Light".into(),
            view: ViewKind::Top,
            at: [64.0, 32.0],
        }) else {
            panic!("placed")
        };
        assert_eq!(fio_app::hierarchy::focus_target(&ed.world, &[ObjectRef::Thing(h)]).unwrap().1, 512.0);
    }
}
