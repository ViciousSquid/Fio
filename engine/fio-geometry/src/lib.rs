//! Fio brush geometry.
//!
//! A brush is either a box (`pos`/`size` and per-tag face dicts) or a convex
//! polyhedron stored as the intersection of half-spaces `n . p <= d`
//! (`brush['geometry']['planes']`, in the brush's local frame since map
//! version 5, placed by `pos`). Everything else is derived from the planes:
//! corners, face rings, bounds, collision data, 2D outlines and UVs.
//!
//! Python reference: `engine/brush_geometry.py`, `engine/brush_faces.py`,
//! `engine/brush_placement.py` (pure geometry), `engine/brush_kinds.py`,
//! `engine/patch_geometry.py` (authored block, evaluation, derived planes),
//! `engine/tool_textures.py`.
//!
//! Layout:
//!
//! * [`kernel`] — the CSG core (`compute_windings`), operation-for-operation
//!   with the NumPy code.
//! * [`convex`] — [`ConvexGeometry`] and its flat [`ConvexMesh`].
//! * [`planes`] — plane records and plane-set operations.
//! * [`brush`] — record-level edits (clip, rotate, fit, hull rebuilds,
//!   offsets), the geometry epoch / signature, and the [`Solver`] /
//!   [`GeoCache`] shape cache.
//! * [`faces`] — face material records and the legacy migration.
//! * [`placement`] — bounds resolver, spin rotations, ray tests, frames,
//!   map-layout conversions.
//! * [`cable`] — how a cable between PathNodes hangs.
//! * [`kinds`], [`tool_textures`], [`load`].
//! * [`patch`] and `patch_*` — curves: the authored block, the drawn
//!   surface, where curves touch, the curve tools and corner texturing.
//!
//! Records are `fio_json::Map`s so unknown keys survive every operation.

pub mod brush;
pub mod cable;
pub mod convex;
pub mod faces;
pub mod gravity;
pub mod kernel;
pub mod kinds;
pub mod load;
pub mod patch;
pub mod patch_corner;
pub mod patch_mesh;
pub mod patch_seams;
pub mod patch_tools;
pub mod placement;
pub mod planes;
pub mod py;
pub mod tool_textures;

pub use brush::{
    box_face_planes, box_to_geometry, brush_has_geometry, brush_points, build_collision_mesh, clip_brush,
    commit_local_planes, commit_world_planes, drop_geometry, face_plane_index, face_uses_natural_scale,
    find_surface_face, fit_brush_to_bounds, geometry_signature, get_convex, get_shape, invalidate_geometry_cache,
    is_axis_aligned_box, local_convex, offset_brush_planes, plane_face_vertex_indices, rebuild_brush_from_points,
    rotate_brush, surface_faces, sync_brush_bounds, translate_brush, GeoCache, Signature, Solve, Solver,
    GEO_RUNTIME_KEYS, MAX_BRUSH_PLANES,
};
pub use convex::{
    convex_hull_2d, face_key, face_uv_projection, face_uv_projection_of, natural_repeats, ray_convex_face,
    CollisionShape, ConvexGeometry, ConvexMesh, Face, Triangulation, UvProjection,
};
pub use kernel::{compute_windings, BOGUS, EPS};
pub use planes::{
    box_planes, carry_plane_metadata, clip_by_points, clip_planes, convex_hull_planes, make_plane, plane_from_points,
    plane_to_json, plane_uv_axes, render_uv_axes, rotate_planes, rotate_point, scale_planes, translate_planes,
    FACE_TAGS, MAX_BRUSH_EXTENT, MAX_HULL_POINTS,
};
