//! What a frame draws, counted where it is recorded: every render pass begun
//! and every draw goes through the methods here ([`Begin`], [`Draw`]) and
//! through no others (a test reads the source for one that does not).
//!
//! What each number means:
//!
//! * a pass is one `begin_render_pass`, whatever it draws, also when it only
//!   clears. Compute passes and copies are not render passes, nor are those
//!   counted that wgpu begins of its own to clear a new texture;
//! * a draw is one draw command recorded; an indirect one of many draws
//!   counts one;
//! * a triangle is one that a draw command gives the card, in view or not:
//!   an instance of four counts four, a triangle drawn as three lines counts
//!   one, one of no size (the filler of a table) counts. Lines are none;
//! * the triangles that the card's own culling leaves are known to the card
//!   alone: [`Draw::draw_culled`] counts how often its answer was drawn, and
//!   the renderer reads the answer back (`frame_figures.rs`).
//!
//! The counts only go up, a thread's own (a frame is recorded on one, and
//! tests run side by side): whoever wants those of a stretch of work takes
//! [`now`] before it and [`Drawn::since`] after.

use std::cell::Cell;
use std::ops::{Add, AddAssign, Range};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Drawn {
    pub passes: u32,
    pub draws: u32,
    /// Those that the CPU knows.
    pub tris: u64,
    /// How often what the card's culling left was drawn.
    pub culled: u32,
    /// Brushes that the scene's passes drew (glass, water, fog, tools), each
    /// in one pass only; those of the world's surfaces are the culling's.
    pub brushes: u32,
    /// Lights whose reach comes into the first 3D view, and the shadows that
    /// show there (ARCHITECTURE.md): the renderer's answer, not counted here.
    pub lights: u32,
    pub shadows: u32,
}

thread_local! {
    static COUNT: Cell<Drawn> = const { Cell::new(Drawn { passes: 0, draws: 0, tris: 0, culled: 0, brushes: 0, lights: 0, shadows: 0 }) };
}

/// All that this thread has recorded so far.
pub fn now() -> Drawn {
    COUNT.get()
}

fn count(d: Drawn) {
    COUNT.set(COUNT.get() + d);
}

fn draw(tris: u64) {
    count(Drawn {
        draws: 1,
        tris,
        ..Default::default()
    });
}

/// `n` brushes drawn.
pub fn brushes(n: usize) {
    count(Drawn {
        brushes: n as u32,
        ..Default::default()
    });
}

impl Drawn {
    /// What came after `before`.
    pub fn since(self, before: Drawn) -> Drawn {
        Drawn {
            passes: self.passes.wrapping_sub(before.passes),
            draws: self.draws.wrapping_sub(before.draws),
            tris: self.tris.wrapping_sub(before.tris),
            culled: self.culled.wrapping_sub(before.culled),
            brushes: self.brushes.wrapping_sub(before.brushes),
            lights: self.lights.wrapping_sub(before.lights),
            shadows: self.shadows.wrapping_sub(before.shadows),
        }
    }
}

impl Add for Drawn {
    type Output = Drawn;
    fn add(self, o: Drawn) -> Drawn {
        Drawn {
            passes: self.passes.wrapping_add(o.passes),
            draws: self.draws.wrapping_add(o.draws),
            tris: self.tris.wrapping_add(o.tris),
            culled: self.culled.wrapping_add(o.culled),
            brushes: self.brushes.wrapping_add(o.brushes),
            lights: self.lights.wrapping_add(o.lights),
            shadows: self.shadows.wrapping_add(o.shadows),
        }
    }
}

impl AddAssign for Drawn {
    fn add_assign(&mut self, o: Drawn) {
        *self = *self + o;
    }
}

/// `begin_render_pass`, counted.
pub trait Begin {
    fn begin_counted<'e>(
        &'e mut self,
        desc: &wgpu::RenderPassDescriptor<'_>,
    ) -> wgpu::RenderPass<'e>;
}

impl Begin for wgpu::CommandEncoder {
    fn begin_counted<'e>(
        &'e mut self,
        desc: &wgpu::RenderPassDescriptor<'_>,
    ) -> wgpu::RenderPass<'e> {
        count(Drawn {
            passes: 1,
            ..Default::default()
        });
        self.begin_render_pass(desc)
    }
}

/// The draw commands, counted, by what the pipeline makes of its vertices.
pub trait Draw {
    /// Three vertices a triangle.
    fn draw_list(&mut self, vertices: Range<u32>, instances: Range<u32>);
    /// A triangle for every vertex after the second.
    fn draw_strip(&mut self, vertices: Range<u32>, instances: Range<u32>);
    /// Lines: no triangle.
    fn draw_lines(&mut self, vertices: Range<u32>, instances: Range<u32>);
    /// Three indices a triangle.
    fn draw_list_indexed(&mut self, indices: Range<u32>, base: i32, instances: Range<u32>);
    /// `count` draws whose arguments the CPU wrote, `tris` triangles in all.
    fn draw_written(&mut self, args: &wgpu::Buffer, offset: u64, count: u32, tris: u64);
    /// `count` draws whose arguments the card's culling wrote.
    fn draw_culled(&mut self, args: &wgpu::Buffer, count: u32);
}

fn list(elements: &Range<u32>, instances: &Range<u32>) -> u64 {
    elements.len() as u64 / 3 * instances.len() as u64
}

impl Draw for wgpu::RenderPass<'_> {
    fn draw_list(&mut self, vertices: Range<u32>, instances: Range<u32>) {
        draw(list(&vertices, &instances));
        self.draw(vertices, instances);
    }

    fn draw_strip(&mut self, vertices: Range<u32>, instances: Range<u32>) {
        draw(vertices.len().saturating_sub(2) as u64 * instances.len() as u64);
        self.draw(vertices, instances);
    }

    fn draw_lines(&mut self, vertices: Range<u32>, instances: Range<u32>) {
        draw(0);
        self.draw(vertices, instances);
    }

    fn draw_list_indexed(&mut self, indices: Range<u32>, base: i32, instances: Range<u32>) {
        draw(list(&indices, &instances));
        self.draw_indexed(indices, base, instances);
    }

    fn draw_written(&mut self, args: &wgpu::Buffer, offset: u64, count: u32, tris: u64) {
        draw(tris);
        self.multi_draw_indirect(args, offset, count);
    }

    fn draw_culled(&mut self, args: &wgpu::Buffer, n: u32) {
        count(Drawn {
            draws: 1,
            culled: 1,
            ..Default::default()
        });
        self.multi_draw_indirect(args, 0, n);
    }
}

/// egui's own draws of `prims`, counted as its renderer makes them: one a
/// mesh whose clip has a pixel (`egui_wgpu::Renderer::render`; Fio paints
/// with no callback). `wanted`: the frame is measured; the count goes over the
/// meshes, which the others are spared.
pub fn draw_ui(
    egui: &egui_wgpu::Renderer,
    pass: &mut wgpu::RenderPass<'static>,
    prims: &[egui::ClippedPrimitive],
    screen: &egui_wgpu::ScreenDescriptor,
    wanted: bool,
) {
    let (mut draws, mut tris) = (0, 0);
    for p in if wanted { prims } else { &[] } {
        if let egui::epaint::Primitive::Mesh(m) = &p.primitive {
            if clip_has_a_pixel(p.clip_rect, screen) {
                draws += 1;
                tris += m.indices.len() as u64 / 3;
            }
        }
    }
    count(Drawn {
        draws,
        tris,
        ..Default::default()
    });
    egui.render(pass, prims, screen);
}

/// (`egui_wgpu`'s `ScissorRect`, which is its own.)
fn clip_has_a_pixel(clip: egui::Rect, screen: &egui_wgpu::ScreenDescriptor) -> bool {
    let side = |lo: f32, hi: f32, size: u32| {
        let [lo, hi] = [lo, hi].map(|v| (v * screen.pixels_per_point).round() as u32);
        let lo = lo.clamp(0, size);
        hi.clamp(lo, size) > lo
    };
    let [w, h] = screen.size_in_pixels;
    side(clip.min.x, clip.max.x, w) && side(clip.min.y, clip.max.y, h)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    /// The arguments of the call that starts `text` (after its bracket), what
    /// is in brackets of their own left out.
    fn arguments(text: &str) -> String {
        let (mut deep, mut own) = (1, String::new());
        for c in text.chars() {
            deep -= i32::from(matches!(c, ')' | ']' | '}'));
            if deep == 0 {
                break;
            }
            if deep == 1 {
                own.push(c);
            }
            deep += i32::from(matches!(c, '(' | '[' | '{'));
        }
        own
    }

    /// The passes and draws in `source` that nobody counts, as written there.
    fn uncounted(source: &str) -> Vec<String> {
        let code: String = source
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .flat_map(|l| [l, "\n"])
            .collect();
        let mut found = Vec::new();
        for call in [
            ".begin_render_pass(",
            ".draw_indexed(",
            "draw_indirect(",
            "draw_indexed_indirect(",
            "draw_indirect_count(",
            "draw_mesh_tasks",
            ".execute_bundles(",
            "create_render_bundle_encoder(",
            // egui's own.
            "egui.render(",
        ] {
            found.extend(code.match_indices(call).map(|_| call.to_string()));
        }
        // Others have a `draw` too: a pass's takes two ranges, or is a pass's.
        for (i, call) in code.match_indices(".draw(") {
            let of = code[..i]
                .rsplit(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or("");
            let with = arguments(&code[i + call.len()..]);
            if of.ends_with("pass") || with.contains("..") {
                found.push(format!("{of}.draw({with})"));
            }
        }
        found
    }

    #[test]
    fn every_pass_and_draw_is_counted() {
        for raw in [
            "enc.begin_render_pass(&d)",
            "pass.draw(r.clone(), n)",
            "p\n.draw(0..3, 0..1)",
            "rp.multi_draw_indirect(&a, 0, 2)",
            "self.egui.render(&mut p, jobs, &sd)",
        ] {
            assert_eq!(uncounted(raw).len(), 1, "{raw}");
        }
        for fine in [
            "enc.begin_counted(&d)",
            "pass.draw_list(0..3, 0..1)",
            "self.marks.draw(&d, &q, &mut pass)",
            "// pass.draw(0..3, 0..1)",
            "s.draw(|x, y| { a[0..3].fill(x) })",
        ] {
            assert_eq!(uncounted(fine), [""; 0], "{fine}");
        }
        fn read(dir: &Path, seen: &mut usize) {
            for e in std::fs::read_dir(dir).unwrap().flatten() {
                let (path, name) = (e.path(), e.file_name().into_string().unwrap());
                if path.is_dir() {
                    read(&path, seen);
                } else if name.ends_with(".rs") && !name.contains("test") && name != "drawn.rs" {
                    *seen += 1;
                    let bad = uncounted(&std::fs::read_to_string(&path).unwrap());
                    assert!(
                        bad.is_empty(),
                        "{}: use fio_app::drawn's: {bad:?}",
                        path.display()
                    );
                }
            }
        }
        let mut seen = 0;
        read(
            &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
            &mut seen,
        );
        assert!(seen > 100, "{seen} files");
    }
}
