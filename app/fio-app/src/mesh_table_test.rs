//! The 3D tables read by the shader (`mesh_table::WGSL`) and on the CPU
//! (`Tables::corner`): the same corners, on a software adapter too.

use super::*;
use fio_app::mesh_table::{object_row, pose_rows, wgsl, Corner, FaceRow, Mesh, Tables, POSE_ROWS};

/// Three brushes' corners and rows: authored and tinted; carried; turned.
struct Held {
    corners: Vec<Corner>,
    faces: Vec<FaceRow>,
    objects: Vec<[u32; 4]>,
}

fn held() -> Held {
    let doc = r#"{"brushes": [
        {"id": "a", "pos": [10.3, 20.1, -7.7], "size": [64, 32, 16], "textures": {"north": "tools/nodraw.png"}},
        {"id": "b", "pos": [1000.7, 16.2, 33.3], "size": [6, 140, 72], "textures": {"west": "tools/mirror.png"}},
        {"id": "c", "pos": [-300.1, 5.5, 900.9], "size": [48, 48, 48]}], "things": []}"#;
    let world = fio_world::World::from_level(&fio_json::parse(doc).unwrap()).unwrap();
    let (s, c) = (0.3f64.sin(), 0.3f64.cos());
    let turn = [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]];
    let poses = [
        None,
        Some(pose_rows([1000.7, 16.2, 33.3], [1000.7, 156.6, 33.3], None)),
        Some(pose_rows(
            [-300.1, 5.5, 900.9],
            [-290.0, 77.7, 910.0],
            Some(turn),
        )),
    ];
    let mut h = Held {
        corners: vec![Corner::default(); 3],
        faces: vec![FaceRow::default()],
        objects: vec![[0; 4]],
    };
    let full = fio_app::mapview::build_mesh(&world);
    let per = full.indices.len() / 3;
    for (i, pose) in poses.iter().enumerate() {
        let m = Mesh::new(&full.vertices, &full.indices[i * per..(i + 1) * per]);
        let object = h.objects.len() as u32;
        let at = if pose.is_some() { object + 1 } else { 0 };
        h.objects.push(object_row(m.colour, true, i != 1, at));
        h.objects.extend(pose.iter().flatten());
        let first = h.faces.len() as u32;
        h.faces
            .extend(m.faces.iter().map(|f| FaceRow { object, ..*f }));
        h.corners.extend(m.corners.iter().map(|c| Corner {
            face: first + c.face,
            ..*c
        }));
    }
    assert_eq!(h.objects.len(), 1 + 3 + 2 * POSE_ROWS);
    h
}

#[test]
fn the_shader_reads_the_tables_as_the_cpu_does() {
    let instance = wgpu::Instance::default();
    let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
        eprintln!("no adapter: skipped");
        return;
    };
    let desc = wgpu::DeviceDescriptor {
        required_limits: fio_app::card::asked(&adapter.limits()),
        ..Default::default()
    };
    let (device, queue) = pollster::block_on(adapter.request_device(&desc)).expect("device");
    let h = held();
    let source = wgsl()
        + r#"
struct In { x: f32, y: f32, z: f32, u: f32, v: f32, face: u32 };
struct Out { p: vec3<f32>, bits: u32, n: vec3<f32>, layer: u32, c: vec3<f32>, shown: u32, axes: vec3<u32>, pad: u32 };
@group(0) @binding(0) var<storage, read> corners: array<In>;
@group(0) @binding(3) var<storage, read_write> out: array<Out>;
@compute @workgroup_size(64) fn main(@builtin(global_invocation_id) id: vec3<u32>) {
    if (id.x >= arrayLength(&corners)) { return; }
    let c = corners[id.x];
    let o = placed(vec3<f32>(c.x, c.y, c.z), c.face);
    out[id.x] = Out(o.p, o.bits, o.n, o.layer, o.c, select(0u, 1u, o.shown), o.axes, 0u);
}
"#;
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: None,
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: None,
        layout: None,
        module: &module,
        entry_point: Some("main"),
        compilation_options: Default::default(),
        cache: None,
    });
    let size = h.corners.len() * 64;
    let out = buffer(
        &device,
        size as u64,
        wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
    );
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: None,
        size: size as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let filled = |bytes: &[u8]| {
        let b = buffer(&device, bytes.len() as u64, wgpu::BufferUsages::STORAGE);
        queue.write_buffer(&b, 0, bytes);
        b
    };
    let bufs = [
        filled(bytemuck::cast_slice(&h.corners)),
        filled(bytemuck::cast_slice(&h.faces)),
        filled(bytemuck::cast_slice(&h.objects)),
        out,
    ];
    let entries: Vec<_> = (0..4)
        .map(|i| wgpu::BindGroupEntry {
            binding: i as u32,
            resource: bufs[i].as_entire_binding(),
        })
        .collect();
    let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: None,
        layout: &pipeline.get_bind_group_layout(0),
        entries: &entries,
    });
    let mut enc = device.create_command_encoder(&Default::default());
    {
        let mut pass = enc.begin_compute_pass(&Default::default());
        pass.set_pipeline(&pipeline);
        pass.set_bind_group(0, &bind, &[]);
        pass.dispatch_workgroups(h.corners.len().div_ceil(64) as u32, 1, 1);
    }
    enc.copy_buffer_to_buffer(&bufs[3], 0, &read, 0, size as u64);
    queue.submit([enc.finish()]);
    read.slice(..)
        .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
    device
        .poll(wgpu::PollType::wait_indefinitely())
        .expect("poll");
    let words: Vec<[u32; 16]> =
        bytemuck::cast_slice(&read.slice(..).get_mapped_range().expect("mapped")).to_vec();
    let tables = Tables {
        corners: &h.corners,
        faces: &h.faces,
        objects: &h.objects,
    };
    let mut seen = 0;
    for (at, w) in words.iter().enumerate() {
        let Some(v) = tables.corner(at) else {
            assert_eq!(w[11], 0, "corner {at} is nothing's");
            continue;
        };
        assert_eq!(
            (w[11], w[3] as f32, w[7] as f32),
            (1, v[9], v[12]),
            "corner {at}"
        );
        assert_eq!(
            w[12..15],
            [v[13], v[14], v[15]].map(f32::to_bits),
            "corner {at}: axes"
        );
        seen += 1;
        // (A driver may fuse a multiplication and an addition.)
        for (k, from) in [(0, 0), (4, 3), (8, 6)] {
            for i in 0..3 {
                let (gpu, cpu) = (f32::from_bits(w[k + i]), v[from + i]);
                assert!(
                    (gpu - cpu).abs() <= cpu.abs().max(1.0) * 4.0 * f32::EPSILON,
                    "corner {at}: {gpu} {cpu}"
                );
            }
        }
    }
    assert_eq!(seen, 3 * 36);
    // What nothing carries is exactly where it was authored.
    for (at, w) in words[3..39].iter().enumerate() {
        assert_eq!(w[..3], h.corners[3 + at].pos.map(f32::to_bits));
    }
}
