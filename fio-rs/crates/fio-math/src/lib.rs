//! Fio maths.
//!
//! Two precisions, deliberately:
//!
//! * [`DVec3`] (`f64`) — authoring and simulation. Python Fio's maps, brush
//!   geometry and most runtime state are Python floats / float64 NumPy arrays,
//!   so parity with the reference implementation needs double precision.
//! * [`Vec3`] (`f32`) — GPU-facing data and the places the Python code uses
//!   PyGLM's single-precision `glm.vec3` (player movement, cameras). A
//!   subsystem that must match PyGLM bit-for-bit uses `Vec3` there.
//!
//! All types are `#[repr(C)]` plain data so tables of them can be uploaded or
//! hashed as bytes.

pub mod det;

use std::ops::{
    Add, AddAssign, Div, DivAssign, Index, IndexMut, Mul, MulAssign, Neg, Sub, SubAssign,
};

macro_rules! vec3_impl {
    ($name:ident, $t:ty) => {
        #[derive(Clone, Copy, Debug, Default, PartialEq)]
        #[repr(C)]
        pub struct $name {
            pub x: $t,
            pub y: $t,
            pub z: $t,
        }

        impl $name {
            pub const ZERO: Self = Self::new(0.0, 0.0, 0.0);
            pub const ONE: Self = Self::new(1.0, 1.0, 1.0);
            pub const X: Self = Self::new(1.0, 0.0, 0.0);
            pub const Y: Self = Self::new(0.0, 1.0, 0.0);
            pub const Z: Self = Self::new(0.0, 0.0, 1.0);

            #[inline]
            pub const fn new(x: $t, y: $t, z: $t) -> Self {
                Self { x, y, z }
            }
            #[inline]
            pub const fn splat(v: $t) -> Self {
                Self { x: v, y: v, z: v }
            }
            #[inline]
            pub const fn from_array(a: [$t; 3]) -> Self {
                Self {
                    x: a[0],
                    y: a[1],
                    z: a[2],
                }
            }
            #[inline]
            pub const fn to_array(self) -> [$t; 3] {
                [self.x, self.y, self.z]
            }
            #[inline]
            pub fn dot(self, o: Self) -> $t {
                self.x * o.x + self.y * o.y + self.z * o.z
            }
            #[inline]
            pub fn cross(self, o: Self) -> Self {
                Self::new(
                    self.y * o.z - self.z * o.y,
                    self.z * o.x - self.x * o.z,
                    self.x * o.y - self.y * o.x,
                )
            }
            #[inline]
            pub fn length_squared(self) -> $t {
                self.dot(self)
            }
            #[inline]
            pub fn length(self) -> $t {
                self.length_squared().sqrt()
            }
            /// Unit vector, or zero for a (near-)zero vector.
            #[inline]
            pub fn normalize_or_zero(self) -> Self {
                let l = self.length();
                if l > 0.0 {
                    self / l
                } else {
                    Self::ZERO
                }
            }
            #[inline]
            pub fn min(self, o: Self) -> Self {
                Self::new(self.x.min(o.x), self.y.min(o.y), self.z.min(o.z))
            }
            #[inline]
            pub fn max(self, o: Self) -> Self {
                Self::new(self.x.max(o.x), self.y.max(o.y), self.z.max(o.z))
            }
            #[inline]
            pub fn abs(self) -> Self {
                Self::new(self.x.abs(), self.y.abs(), self.z.abs())
            }
            #[inline]
            pub fn mul_elem(self, o: Self) -> Self {
                Self::new(self.x * o.x, self.y * o.y, self.z * o.z)
            }
            #[inline]
            pub fn lerp(self, o: Self, t: $t) -> Self {
                self + (o - self) * t
            }
            #[inline]
            pub fn distance(self, o: Self) -> $t {
                (self - o).length()
            }
            #[inline]
            pub fn distance_squared(self, o: Self) -> $t {
                (self - o).length_squared()
            }
            #[inline]
            pub fn is_finite(self) -> bool {
                self.x.is_finite() && self.y.is_finite() && self.z.is_finite()
            }
            #[inline]
            pub fn max_element(self) -> $t {
                self.x.max(self.y).max(self.z)
            }
            #[inline]
            pub fn min_element(self) -> $t {
                self.x.min(self.y).min(self.z)
            }
        }

        impl Add for $name {
            type Output = Self;
            #[inline]
            fn add(self, o: Self) -> Self {
                Self::new(self.x + o.x, self.y + o.y, self.z + o.z)
            }
        }
        impl Sub for $name {
            type Output = Self;
            #[inline]
            fn sub(self, o: Self) -> Self {
                Self::new(self.x - o.x, self.y - o.y, self.z - o.z)
            }
        }
        impl Mul<$t> for $name {
            type Output = Self;
            #[inline]
            fn mul(self, s: $t) -> Self {
                Self::new(self.x * s, self.y * s, self.z * s)
            }
        }
        impl Mul<$name> for $t {
            type Output = $name;
            #[inline]
            fn mul(self, v: $name) -> $name {
                v * self
            }
        }
        impl Div<$t> for $name {
            type Output = Self;
            #[inline]
            fn div(self, s: $t) -> Self {
                Self::new(self.x / s, self.y / s, self.z / s)
            }
        }
        impl Neg for $name {
            type Output = Self;
            #[inline]
            fn neg(self) -> Self {
                Self::new(-self.x, -self.y, -self.z)
            }
        }
        impl AddAssign for $name {
            #[inline]
            fn add_assign(&mut self, o: Self) {
                *self = *self + o;
            }
        }
        impl SubAssign for $name {
            #[inline]
            fn sub_assign(&mut self, o: Self) {
                *self = *self - o;
            }
        }
        impl MulAssign<$t> for $name {
            #[inline]
            fn mul_assign(&mut self, s: $t) {
                *self = *self * s;
            }
        }
        impl DivAssign<$t> for $name {
            #[inline]
            fn div_assign(&mut self, s: $t) {
                *self = *self / s;
            }
        }
        impl Index<usize> for $name {
            type Output = $t;
            #[inline]
            fn index(&self, i: usize) -> &$t {
                match i {
                    0 => &self.x,
                    1 => &self.y,
                    2 => &self.z,
                    _ => panic!("vec3 index {i} out of range"),
                }
            }
        }
        impl IndexMut<usize> for $name {
            #[inline]
            fn index_mut(&mut self, i: usize) -> &mut $t {
                match i {
                    0 => &mut self.x,
                    1 => &mut self.y,
                    2 => &mut self.z,
                    _ => panic!("vec3 index {i} out of range"),
                }
            }
        }
        impl From<[$t; 3]> for $name {
            #[inline]
            fn from(a: [$t; 3]) -> Self {
                Self::from_array(a)
            }
        }
        impl From<$name> for [$t; 3] {
            #[inline]
            fn from(v: $name) -> Self {
                v.to_array()
            }
        }
    };
}

vec3_impl!(DVec3, f64);
vec3_impl!(Vec3, f32);

impl DVec3 {
    #[inline]
    pub fn as_vec3(self) -> Vec3 {
        Vec3::new(self.x as f32, self.y as f32, self.z as f32)
    }
}
impl Vec3 {
    #[inline]
    pub fn as_dvec3(self) -> DVec3 {
        DVec3::new(self.x as f64, self.y as f64, self.z as f64)
    }
}

/// An axis-aligned box, `lo <= hi` per axis when non-empty.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Aabb {
    pub lo: DVec3,
    pub hi: DVec3,
}

impl Aabb {
    pub const EMPTY: Aabb = Aabb {
        lo: DVec3::splat(f64::INFINITY),
        hi: DVec3::splat(f64::NEG_INFINITY),
    };

    #[inline]
    pub fn new(lo: DVec3, hi: DVec3) -> Self {
        Self { lo, hi }
    }
    /// Fio's box brush encoding: centre `pos`, full extents `size`.
    #[inline]
    pub fn from_center_size(pos: DVec3, size: DVec3) -> Self {
        let h = size.abs() * 0.5;
        Self {
            lo: pos - h,
            hi: pos + h,
        }
    }
    #[inline]
    pub fn center(&self) -> DVec3 {
        (self.lo + self.hi) * 0.5
    }
    #[inline]
    pub fn size(&self) -> DVec3 {
        self.hi - self.lo
    }
    #[inline]
    pub fn is_empty(&self) -> bool {
        self.lo.x > self.hi.x || self.lo.y > self.hi.y || self.lo.z > self.hi.z
    }
    #[inline]
    pub fn union(&self, o: &Aabb) -> Aabb {
        Aabb {
            lo: self.lo.min(o.lo),
            hi: self.hi.max(o.hi),
        }
    }
    #[inline]
    pub fn grow_point(&mut self, p: DVec3) {
        self.lo = self.lo.min(p);
        self.hi = self.hi.max(p);
    }
    /// Closed-interval overlap test.
    #[inline]
    pub fn overlaps(&self, o: &Aabb) -> bool {
        self.lo.x <= o.hi.x
            && self.hi.x >= o.lo.x
            && self.lo.y <= o.hi.y
            && self.hi.y >= o.lo.y
            && self.lo.z <= o.hi.z
            && self.hi.z >= o.lo.z
    }
    #[inline]
    pub fn contains_point(&self, p: DVec3) -> bool {
        p.x >= self.lo.x
            && p.x <= self.hi.x
            && p.y >= self.lo.y
            && p.y <= self.hi.y
            && p.z >= self.lo.z
            && p.z <= self.hi.z
    }
    pub fn from_points(points: impl IntoIterator<Item = DVec3>) -> Aabb {
        let mut b = Aabb::EMPTY;
        for p in points {
            b.grow_point(p);
        }
        b
    }
}

/// 3x3 matrix, row-major (`m[row][col]`), f64. Applied as `M * v` (column vectors),
/// which matches NumPy's `R @ v` in the Python code.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct DMat3 {
    pub m: [[f64; 3]; 3],
}

impl DMat3 {
    pub const IDENTITY: DMat3 = DMat3 {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
    };

    #[inline]
    pub fn from_rows(m: [[f64; 3]; 3]) -> Self {
        Self { m }
    }
    #[inline]
    pub fn mul_vec(&self, v: DVec3) -> DVec3 {
        let m = &self.m;
        DVec3::new(
            m[0][0] * v.x + m[0][1] * v.y + m[0][2] * v.z,
            m[1][0] * v.x + m[1][1] * v.y + m[1][2] * v.z,
            m[2][0] * v.x + m[2][1] * v.y + m[2][2] * v.z,
        )
    }
    pub fn mul_mat(&self, o: &DMat3) -> DMat3 {
        let mut r = [[0.0; 3]; 3];
        for (i, row) in r.iter_mut().enumerate() {
            for (j, cell) in row.iter_mut().enumerate() {
                *cell = (0..3).map(|k| self.m[i][k] * o.m[k][j]).sum();
            }
        }
        DMat3 { m: r }
    }
    pub fn transpose(&self) -> DMat3 {
        let m = &self.m;
        DMat3 {
            m: [
                [m[0][0], m[1][0], m[2][0]],
                [m[0][1], m[1][1], m[2][1]],
                [m[0][2], m[1][2], m[2][2]],
            ],
        }
    }
    /// Rotation by `theta` radians about a unit `axis` (Rodrigues).
    pub fn from_axis_angle(axis: DVec3, theta: f64) -> DMat3 {
        let a = axis.normalize_or_zero();
        let (s, c) = det::sin_cos(theta);
        let t = 1.0 - c;
        let (x, y, z) = (a.x, a.y, a.z);
        DMat3 {
            m: [
                [t * x * x + c, t * x * y - s * z, t * x * z + s * y],
                [t * x * y + s * z, t * y * y + c, t * y * z - s * x],
                [t * x * z - s * y, t * y * z + s * x, t * z * z + c],
            ],
        }
    }
}

/// 4x4 column-major f32 matrix (OpenGL / GLM layout): `cols[c][r]`.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Mat4 {
    pub cols: [[f32; 4]; 4],
}

impl Mat4 {
    pub const IDENTITY: Mat4 = Mat4 {
        cols: [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ],
    };

    pub fn mul(&self, o: &Mat4) -> Mat4 {
        let mut r = [[0.0f32; 4]; 4];
        for c in 0..4 {
            for row in 0..4 {
                r[c][row] = (0..4).map(|k| self.cols[k][row] * o.cols[c][k]).sum();
            }
        }
        Mat4 { cols: r }
    }
    pub fn translation(t: Vec3) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.cols[3] = [t.x, t.y, t.z, 1.0];
        m
    }
    pub fn scale(s: Vec3) -> Mat4 {
        let mut m = Mat4::IDENTITY;
        m.cols[0][0] = s.x;
        m.cols[1][1] = s.y;
        m.cols[2][2] = s.z;
        m
    }
    /// `glm.perspective(fovy, aspect, near, far)` (right-handed, depth -1..1).
    pub fn perspective(fovy_rad: f32, aspect: f32, near: f32, far: f32) -> Mat4 {
        let f = 1.0 / (fovy_rad / 2.0).tan();
        let mut m = Mat4 {
            cols: [[0.0; 4]; 4],
        };
        m.cols[0][0] = f / aspect;
        m.cols[1][1] = f;
        m.cols[2][2] = (far + near) / (near - far);
        m.cols[2][3] = -1.0;
        m.cols[3][2] = (2.0 * far * near) / (near - far);
        m
    }
    /// `glm.lookAt(eye, center, up)` (right-handed).
    pub fn look_at(eye: Vec3, center: Vec3, up: Vec3) -> Mat4 {
        let f = (center - eye).normalize_or_zero();
        let s = f.cross(up).normalize_or_zero();
        let u = s.cross(f);
        Mat4 {
            cols: [
                [s.x, u.x, -f.x, 0.0],
                [s.y, u.y, -f.y, 0.0],
                [s.z, u.z, -f.z, 0.0],
                [-s.dot(eye), -u.dot(eye), f.dot(eye), 1.0],
            ],
        }
    }
    pub fn transform_point(&self, p: Vec3) -> Vec3 {
        let c = &self.cols;
        let x = c[0][0] * p.x + c[1][0] * p.y + c[2][0] * p.z + c[3][0];
        let y = c[0][1] * p.x + c[1][1] * p.y + c[2][1] * p.z + c[3][1];
        let z = c[0][2] * p.x + c[1][2] * p.y + c[2][2] * p.z + c[3][2];
        let w = c[0][3] * p.x + c[1][3] * p.y + c[2][3] * p.z + c[3][3];
        if w != 0.0 && w != 1.0 {
            Vec3::new(x / w, y / w, z / w)
        } else {
            Vec3::new(x, y, z)
        }
    }
    pub fn as_flat(&self) -> [f32; 16] {
        let mut out = [0.0; 16];
        for c in 0..4 {
            out[c * 4..c * 4 + 4].copy_from_slice(&self.cols[c]);
        }
        out
    }
}

/// A plane `n · p = d` (Fio's brush plane convention: `n` outward, `d` offset).
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C)]
pub struct Plane {
    pub n: DVec3,
    pub d: f64,
}

impl Plane {
    #[inline]
    pub fn new(n: DVec3, d: f64) -> Self {
        Self { n, d }
    }
    /// Signed distance (positive in front, i.e. outside a brush).
    #[inline]
    pub fn distance(&self, p: DVec3) -> f64 {
        self.n.dot(p) - self.d
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vec_ops() {
        let a = DVec3::new(1.0, 2.0, 3.0);
        let b = DVec3::new(4.0, 5.0, 6.0);
        assert_eq!(a + b, DVec3::new(5.0, 7.0, 9.0));
        assert_eq!(a.dot(b), 32.0);
        assert_eq!(DVec3::X.cross(DVec3::Y), DVec3::Z);
        assert_eq!(a[2], 3.0);
        assert_eq!(DVec3::ZERO.normalize_or_zero(), DVec3::ZERO);
    }

    #[test]
    fn aabb_center_size() {
        let b =
            Aabb::from_center_size(DVec3::new(0.0, 416.0, 16.0), DVec3::new(832.0, 64.0, 800.0));
        assert_eq!(b.lo, DVec3::new(-416.0, 384.0, -384.0));
        assert_eq!(b.size(), DVec3::new(832.0, 64.0, 800.0));
        assert!(b.contains_point(b.center()));
        assert!(Aabb::EMPTY.is_empty());
    }

    #[test]
    fn rotation_quarter_turn() {
        let r = DMat3::from_axis_angle(DVec3::Y, std::f64::consts::FRAC_PI_2);
        let v = r.mul_vec(DVec3::X);
        assert!((v - DVec3::new(0.0, 0.0, -1.0)).length() < 1e-12);
        let i = r.mul_mat(&r.transpose());
        for row in 0..3 {
            for col in 0..3 {
                let want = if row == col { 1.0 } else { 0.0 };
                assert!((i.m[row][col] - want).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn mat4_basics() {
        let t = Mat4::translation(Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(t.transform_point(Vec3::ZERO), Vec3::new(1.0, 2.0, 3.0));
        assert_eq!(t.mul(&Mat4::IDENTITY), t);
        let v = Mat4::look_at(Vec3::new(0.0, 0.0, 5.0), Vec3::ZERO, Vec3::Y);
        let p = v.transform_point(Vec3::ZERO);
        assert!((p - Vec3::new(0.0, 0.0, -5.0)).length() < 1e-6);
    }
}
