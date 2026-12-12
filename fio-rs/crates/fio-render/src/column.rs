//! Typed, NumPy-compatible columns.
//!
//! Every per-row column of the published tables is a flat `Vec<T>` holding
//! `rows * width` elements in C order, where `width` is the product of the
//! column's trailing shape (`bounds` is `(n, 6)` → width 6, `uv_scale` is
//! `(n, 6, 2)` → width 12). The element type is the NumPy dtype of the Python
//! column exactly ([`Dtype`]), so [`Elem::put`] writes the bytes
//! `ndarray.tobytes()` writes on a little-endian machine — which is what
//! `tools/trace_play.py` hashes.

use std::fmt::Debug;

/// The NumPy dtypes the tables use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dtype {
    /// `bool` (`|b1`): one byte, 0 or 1.
    Bool,
    /// `np.uint8`.
    U8,
    /// `np.int8`.
    I8,
    /// `np.uint16`.
    U16,
    /// `np.int32`.
    I32,
    /// `np.int64`.
    I64,
    /// `np.float32`.
    F32,
    /// `np.float64`.
    F64,
}

impl Dtype {
    /// The array-interface type string (`ndarray.dtype.str`, little-endian).
    pub fn numpy(self) -> &'static str {
        match self {
            Dtype::Bool => "|b1",
            Dtype::U8 => "|u1",
            Dtype::I8 => "|i1",
            Dtype::U16 => "<u2",
            Dtype::I32 => "<i4",
            Dtype::I64 => "<i8",
            Dtype::F32 => "<f4",
            Dtype::F64 => "<f8",
        }
    }
    /// Bytes per element.
    pub fn size(self) -> usize {
        match self {
            Dtype::Bool | Dtype::U8 | Dtype::I8 => 1,
            Dtype::U16 => 2,
            Dtype::I32 | Dtype::F32 => 4,
            Dtype::I64 | Dtype::F64 => 8,
        }
    }
}

/// An element type with a NumPy dtype and its little-endian byte image.
pub trait Elem: Copy + PartialEq + Debug + 'static {
    const DTYPE: Dtype;
    fn put(self, out: &mut Vec<u8>);
}

macro_rules! elem_num {
    ($t:ty, $d:ident) => {
        impl Elem for $t {
            const DTYPE: Dtype = Dtype::$d;
            #[inline]
            fn put(self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
    };
}
elem_num!(u8, U8);
elem_num!(i8, I8);
elem_num!(u16, U16);
elem_num!(i32, I32);
elem_num!(i64, I64);
elem_num!(f32, F32);
elem_num!(f64, F64);

impl Elem for bool {
    const DTYPE: Dtype = Dtype::Bool;
    #[inline]
    fn put(self, out: &mut Vec<u8>) {
        out.push(self as u8);
    }
}

/// One column's declaration: `(name, trailing shape, dtype)`, the Python
/// `_COLUMNS` entry minus its fill (which lives in the generated code).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ColumnSpec {
    pub name: &'static str,
    pub shape: &'static [usize],
    pub dtype: Dtype,
}

impl ColumnSpec {
    /// Elements per row.
    pub fn width(&self) -> usize {
        self.shape.iter().product()
    }
}

/// The bytes `np.ascontiguousarray(column[rows]).tobytes()` gives.
pub fn bytes_of<T: Elem>(data: &[T], width: usize, rows: std::ops::Range<usize>) -> Vec<u8> {
    let slice = &data[rows.start * width..rows.end * width];
    let mut out = Vec::with_capacity(slice.len() * T::DTYPE.size());
    for &x in slice {
        x.put(&mut out);
    }
    out
}

/// Declares a struct of columns: one `pub Vec<T>` per column, the static
/// spec list, and the row operations every table needs (resize, copy a row,
/// reset a row to its fill, and raw bytes by name).
#[allow(unused_macros)]
macro_rules! define_columns {
    (
        $(#[$meta:meta])*
        pub struct $Name:ident {
            $(
                $(#[doc = $doc:literal])*
                $field:ident : $t:ty ; [$($dim:literal),*] = $fill:expr
            ),* $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Clone, Debug, Default, PartialEq)]
        pub struct $Name {
            $(
                $(#[doc = $doc])*
                pub $field: Vec<$t>,
            )*
        }

        #[allow(dead_code)]
        impl $Name {
            /// Every column, in the Python `_COLUMNS` order.
            pub const SPECS: &'static [$crate::column::ColumnSpec] = &[
                $( $crate::column::ColumnSpec {
                    name: stringify!($field),
                    shape: &[$($dim),*],
                    dtype: <$t as $crate::column::Elem>::DTYPE,
                }, )*
            ];

            /// Grow or shrink every column to `rows` rows; new rows hold
            /// the column's fill.
            pub fn resize(&mut self, rows: usize) {
                $( {
                    let w: usize = 1 $(* $dim)*;
                    let fill: $t = $fill;
                    self.$field.resize(rows * w, fill);
                } )*
            }

            /// Rows currently held.
            pub fn rows(&self) -> usize {
                let spec = &Self::SPECS[0];
                let len = Self::column_len(self, 0);
                len / spec.width().max(1)
            }

            fn column_len(&self, index: usize) -> usize {
                let lens = [$( self.$field.len(), )*];
                lens[index]
            }

            /// Copy row `src` of `from` over row `dst` of `self`, every column.
            pub fn copy_row_from(&mut self, from: &Self, src: usize, dst: usize) {
                $( {
                    let w: usize = 1 $(* $dim)*;
                    self.$field[dst * w..(dst + 1) * w].copy_from_slice(&from.$field[src * w..(src + 1) * w]);
                } )*
            }

            /// Put every column of row `row` back to its fill.
            pub fn reset_row(&mut self, row: usize) {
                $( {
                    let w: usize = 1 $(* $dim)*;
                    let fill: $t = $fill;
                    for x in &mut self.$field[row * w..(row + 1) * w] {
                        *x = fill;
                    }
                } )*
            }

            /// `np.ascontiguousarray(getattr(table, name)[rows]).tobytes()`.
            pub fn bytes(&self, name: &str, rows: std::ops::Range<usize>) -> Option<Vec<u8>> {
                match name {
                    $( stringify!($field) => {
                        let w: usize = 1 $(* $dim)*;
                        Some($crate::column::bytes_of(&self.$field, w, rows))
                    } )*
                    _ => None,
                }
            }

            /// Whether row `row` of every column equals the same row of `other`.
            pub fn row_eq(&self, other: &Self, row: usize) -> bool {
                self.row_eq_at(other, row, row, &[])
            }

            /// Whether row `a` of `self` equals row `b` of `other` in every
            /// column not named in `skip` (bitwise for floats would differ
            /// on NaN; `==` is NumPy's `array_equal`).
            pub fn row_eq_at(&self, other: &Self, a: usize, b: usize, skip: &[&str]) -> bool {
                $( {
                    let w: usize = 1 $(* $dim)*;
                    if !skip.contains(&stringify!($field))
                        && self.$field[a * w..(a + 1) * w] != other.$field[b * w..(b + 1) * w] {
                        return false;
                    }
                } )*
                true
            }

            /// The spec of column `name`.
            pub fn spec(name: &str) -> Option<&'static $crate::column::ColumnSpec> {
                Self::SPECS.iter().find(|s| s.name == name)
            }
        }
    };
}
#[allow(unused_imports)]
pub(crate) use define_columns;

#[cfg(test)]
mod tests {
    use super::*;

    define_columns! {
        /// A tiny table for the macro's own test.
        pub struct Demo {
            a: f64; [3] = 0.0,
            b: bool; [] = false,
            c: i32; [2, 2] = -1,
        }
    }

    #[test]
    fn specs_and_bytes_follow_numpy() {
        assert_eq!(Demo::SPECS.len(), 3);
        assert_eq!(Demo::SPECS[2].width(), 4);
        assert_eq!(Demo::SPECS[0].dtype.numpy(), "<f8");
        let mut d = Demo::default();
        d.resize(2);
        assert_eq!(d.rows(), 2);
        assert_eq!(d.c, vec![-1; 8]);
        d.a[3] = 1.5;
        d.b[1] = true;
        assert_eq!(d.bytes("b", 0..2).unwrap(), vec![0, 1]);
        assert_eq!(d.bytes("a", 1..2).unwrap()[..8], 1.5f64.to_le_bytes());
        assert_eq!(d.bytes("c", 0..1).unwrap(), (-1i32).to_le_bytes().repeat(4));
        assert!(d.bytes("nope", 0..1).is_none());
        let other = d.clone();
        d.reset_row(1);
        assert!(!d.row_eq(&other, 1));
        d.copy_row_from(&other, 1, 1);
        assert!(d.row_eq(&other, 1));
    }
}
