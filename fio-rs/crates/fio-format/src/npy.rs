//! NumPy's `.npy` format (version 1.0 written; 1.0, 2.0 and 3.0 read), for
//! the Debug Tables snapshot (`fio-debug-tables-v1`, `tools/debug_tables.py`
//! writes its columns with `np.save(..., allow_pickle=False)`).
//!
//! An [`Array`] is a dtype, a shape and the little-endian, C-ordered bytes
//! of its elements: exactly `ndarray.tobytes()`. Writing reproduces
//! `np.save`'s bytes (the header dict, padded with spaces to a multiple of
//! 64 bytes and ended by a newline). Reading accepts what `np.save` writes
//! for the plain numeric dtypes, turning big-endian and Fortran-ordered
//! arrays into this form and `float16` into `float32`; object, string,
//! structured, complex and `long double` arrays are refused.

use std::fmt;

/// The element types the tables use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dtype {
    Bool,
    I8,
    U8,
    I16,
    U16,
    I32,
    U32,
    I64,
    U64,
    F32,
    F64,
}

impl Dtype {
    /// Bytes per element.
    pub fn size(self) -> usize {
        match self {
            Dtype::Bool | Dtype::I8 | Dtype::U8 => 1,
            Dtype::I16 | Dtype::U16 => 2,
            Dtype::I32 | Dtype::U32 | Dtype::F32 => 4,
            Dtype::I64 | Dtype::U64 | Dtype::F64 => 8,
        }
    }

    /// The `descr` NumPy writes in a header (`dtype.str`).
    pub fn descr(self) -> &'static str {
        match self {
            Dtype::Bool => "|b1",
            Dtype::I8 => "|i1",
            Dtype::U8 => "|u1",
            Dtype::I16 => "<i2",
            Dtype::U16 => "<u2",
            Dtype::I32 => "<i4",
            Dtype::U32 => "<u4",
            Dtype::I64 => "<i8",
            Dtype::U64 => "<u8",
            Dtype::F32 => "<f4",
            Dtype::F64 => "<f8",
        }
    }

    /// `str(dtype)` as `memory.json` records it (`float64`, `bool`, ...).
    pub fn name(self) -> &'static str {
        match self {
            Dtype::Bool => "bool",
            Dtype::I8 => "int8",
            Dtype::U8 => "uint8",
            Dtype::I16 => "int16",
            Dtype::U16 => "uint16",
            Dtype::I32 => "int32",
            Dtype::U32 => "uint32",
            Dtype::I64 => "int64",
            Dtype::U64 => "uint64",
            Dtype::F32 => "float32",
            Dtype::F64 => "float64",
        }
    }

    pub fn is_float(self) -> bool {
        matches!(self, Dtype::F32 | Dtype::F64)
    }

    fn parse(descr: &str) -> Option<Dtype> {
        // `=`/`<` little-endian or native; `|` no byte order (1-byte types).
        let (order, code) = descr.split_at(1);
        if !matches!(order, "<" | "|" | "=") {
            return None;
        }
        Some(match code {
            "b1" => Dtype::Bool,
            "i1" => Dtype::I8,
            "u1" => Dtype::U8,
            "i2" => Dtype::I16,
            "u2" => Dtype::U16,
            "i4" => Dtype::I32,
            "u4" => Dtype::U32,
            "i8" => Dtype::I64,
            "u8" => Dtype::U64,
            "f4" => Dtype::F32,
            "f8" => Dtype::F64,
            _ => return None,
        })
    }
}

impl fmt::Display for Dtype {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// An element type an [`Array`] can be built from.
pub trait Elem: Copy {
    const DTYPE: Dtype;
    fn put(self, out: &mut Vec<u8>);
}

macro_rules! elem {
    ($t:ty, $d:expr) => {
        impl Elem for $t {
            const DTYPE: Dtype = $d;
            #[inline]
            fn put(self, out: &mut Vec<u8>) {
                out.extend_from_slice(&self.to_le_bytes());
            }
        }
    };
}
elem!(i8, Dtype::I8);
elem!(u8, Dtype::U8);
elem!(i16, Dtype::I16);
elem!(u16, Dtype::U16);
elem!(i32, Dtype::I32);
elem!(u32, Dtype::U32);
elem!(i64, Dtype::I64);
elem!(u64, Dtype::U64);
elem!(f32, Dtype::F32);
elem!(f64, Dtype::F64);

impl Elem for bool {
    const DTYPE: Dtype = Dtype::Bool;
    #[inline]
    fn put(self, out: &mut Vec<u8>) {
        out.push(self as u8);
    }
}

/// A dense n-dimensional array: dtype, shape, C-ordered little-endian bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Array {
    pub dtype: Dtype,
    pub shape: Vec<usize>,
    pub data: Vec<u8>,
}

impl Array {
    /// From raw bytes (`ndarray.tobytes()`); panics when the length does
    /// not match the shape.
    pub fn from_bytes(dtype: Dtype, shape: Vec<usize>, data: Vec<u8>) -> Array {
        let n: usize = shape.iter().product();
        assert_eq!(n * dtype.size(), data.len(), "npy: {} bytes for shape {shape:?} {dtype}", data.len());
        Array { dtype, shape, data }
    }

    /// A 1-D array of `values`.
    pub fn from_slice<T: Elem>(values: &[T]) -> Array {
        let mut data = Vec::with_capacity(values.len() * T::DTYPE.size());
        for &v in values {
            v.put(&mut data);
        }
        Array { dtype: T::DTYPE, shape: vec![values.len()], data }
    }

    /// One row per item of `rows`, each a flat `[T; N]`, reshaped to
    /// `(rows, *trailing)` (`trailing`'s product must be `N`).
    pub fn from_rows<T: Elem, const N: usize>(rows: &[[T; N]], trailing: &[usize]) -> Array {
        assert_eq!(trailing.iter().product::<usize>(), N, "npy: trailing shape");
        let mut data = Vec::with_capacity(rows.len() * N * T::DTYPE.size());
        for row in rows {
            for &v in row {
                v.put(&mut data);
            }
        }
        let mut shape = vec![rows.len()];
        shape.extend_from_slice(trailing);
        Array { dtype: T::DTYPE, shape, data }
    }

    /// `(n, *trailing)` of `dtype`, every element zero.
    pub fn zeros(dtype: Dtype, shape: Vec<usize>) -> Array {
        let n: usize = shape.iter().product();
        Array { dtype, shape, data: vec![0; n * dtype.size()] }
    }

    /// Rows (the first dimension; 1 for a 0-d array).
    pub fn rows(&self) -> usize {
        self.shape.first().copied().unwrap_or(1)
    }

    /// Elements per row (the product of the trailing shape).
    pub fn row_len(&self) -> usize {
        self.shape.iter().skip(1).product()
    }

    /// Elements in all.
    pub fn len(&self) -> usize {
        self.shape.iter().product()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// `nbytes`.
    pub fn nbytes(&self) -> usize {
        self.data.len()
    }

    /// The first `rows` rows (`value[:rows]`), as a new array.
    pub fn head(&self, rows: usize) -> Array {
        let rows = rows.min(self.rows());
        let mut shape = self.shape.clone();
        if let Some(first) = shape.first_mut() {
            *first = rows;
        }
        let bytes = rows * self.row_len() * self.dtype.size();
        Array { dtype: self.dtype, shape, data: self.data[..bytes].to_vec() }
    }

    fn raw(&self, i: usize) -> &[u8] {
        let s = self.dtype.size();
        &self.data[i * s..i * s + s]
    }

    /// Element `i` (flat index) as an `f64`: exact for every dtype but
    /// 64-bit integers past 2^53.
    pub fn get_f64(&self, i: usize) -> f64 {
        let b = self.raw(i);
        match self.dtype {
            Dtype::Bool => (b[0] != 0) as u8 as f64,
            Dtype::I8 => b[0] as i8 as f64,
            Dtype::U8 => b[0] as f64,
            Dtype::I16 => i16::from_le_bytes([b[0], b[1]]) as f64,
            Dtype::U16 => u16::from_le_bytes([b[0], b[1]]) as f64,
            Dtype::I32 => i32::from_le_bytes(b.try_into().unwrap()) as f64,
            Dtype::U32 => u32::from_le_bytes(b.try_into().unwrap()) as f64,
            Dtype::I64 => i64::from_le_bytes(b.try_into().unwrap()) as f64,
            Dtype::U64 => u64::from_le_bytes(b.try_into().unwrap()) as f64,
            Dtype::F32 => f32::from_le_bytes(b.try_into().unwrap()) as f64,
            Dtype::F64 => f64::from_le_bytes(b.try_into().unwrap()),
        }
    }

    /// Element `i` as an `i64` (floats truncated; `u64` wraps).
    pub fn get_i64(&self, i: usize) -> i64 {
        let b = self.raw(i);
        match self.dtype {
            Dtype::I64 => i64::from_le_bytes(b.try_into().unwrap()),
            Dtype::U64 => u64::from_le_bytes(b.try_into().unwrap()) as i64,
            _ => self.get_f64(i) as i64,
        }
    }

    /// The `.npy` file `np.save(f, array, allow_pickle=False)` writes.
    pub fn to_npy(&self) -> Vec<u8> {
        let shape = match self.shape.len() {
            0 => "()".to_string(),
            1 => format!("({},)", self.shape[0]),
            _ => format!(
                "({})",
                self.shape.iter().map(|d| d.to_string()).collect::<Vec<_>>().join(", ")
            ),
        };
        let mut header = format!(
            "{{'descr': '{}', 'fortran_order': False, 'shape': {}, }}",
            self.dtype.descr(),
            shape
        );
        // NumPy (1.23+) leaves room for the first axis to grow to 21
        // digits, then pads magic (6) + version (2) + length (2) + header +
        // '\n' to a multiple of 64.
        if let Some(first) = self.shape.first() {
            let digits = first.to_string().len();
            header.extend(std::iter::repeat_n(' ', 21usize.saturating_sub(digits)));
        }
        let used = 10 + header.len() + 1;
        // NumPy's `_wrap_header`: `ARRAY_ALIGN - (used % ARRAY_ALIGN)`, so a
        // header that would end on the boundary gets a full 64 more.
        let pad = 64 - used % 64;
        header.extend(std::iter::repeat_n(' ', pad));
        header.push('\n');
        let mut out = Vec::with_capacity(10 + header.len() + self.data.len());
        out.extend_from_slice(b"\x93NUMPY\x01\x00");
        out.extend_from_slice(&(header.len() as u16).to_le_bytes());
        out.extend_from_slice(header.as_bytes());
        out.extend_from_slice(&self.data);
        out
    }

    /// Parse a `.npy` file.
    pub fn from_npy(bytes: &[u8]) -> Result<Array, String> {
        if bytes.len() < 10 || &bytes[..6] != b"\x93NUMPY" {
            return Err("npy: not a .npy file".into());
        }
        let (len, start) = match bytes[6] {
            1 => (u16::from_le_bytes([bytes[8], bytes[9]]) as usize, 10),
            2 | 3 => {
                if bytes.len() < 12 {
                    return Err("npy: truncated header".into());
                }
                (u32::from_le_bytes(bytes[8..12].try_into().unwrap()) as usize, 12)
            }
            v => return Err(format!("npy: version {v} not supported")),
        };
        let header = bytes
            .get(start..start + len)
            .ok_or("npy: truncated header")?;
        let header = std::str::from_utf8(header).map_err(|_| "npy: header is not text")?;
        let field = |key: &str| -> Result<&str, String> {
            let at = header
                .find(&format!("'{key}':"))
                .ok_or_else(|| format!("npy: header has no {key}"))?;
            Ok(header[at + key.len() + 3..].trim_start())
        };
        let descr = field("descr")?;
        let descr = descr
            .strip_prefix('\'')
            .and_then(|d| d.split('\'').next())
            .ok_or("npy: bad descr")?;
        let (big, native) = match descr.strip_prefix('>') {
            Some(code) => (true, format!("<{code}")),
            None => (false, descr.to_string()),
        };
        let half = matches!(native.as_str(), "<f2" | "=f2");
        let dtype = if half { Some(Dtype::F32) } else { Dtype::parse(&native) };
        let dtype = dtype.ok_or_else(|| format!("npy: dtype {descr} not supported"))?;
        let size = if half { 2 } else { dtype.size() };
        let fortran = field("fortran_order")?.starts_with("True");
        let shape = field("shape")?;
        let shape = shape
            .strip_prefix('(')
            .and_then(|s| s.split(')').next())
            .ok_or("npy: bad shape")?;
        let shape: Vec<usize> = shape
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| s.trim_end_matches('L').parse().map_err(|_| format!("npy: bad dimension {s}")))
            .collect::<Result<_, _>>()?;
        let end = (shape.iter().try_fold(size, |n, d| n.checked_mul(*d)))
            .and_then(|n| n.checked_add(start + len));
        let mut data = end
            .and_then(|end| bytes.get(start + len..end))
            .ok_or("npy: truncated data")?
            .to_vec();
        if big {
            data.chunks_exact_mut(size).for_each(<[u8]>::reverse);
        }
        if fortran && shape.len() > 1 {
            data = from_fortran(&data, &shape, size);
        }
        if half {
            let wide = |b: &[u8]| f16_to_f32(u16::from_le_bytes([b[0], b[1]])).to_le_bytes();
            data = data.chunks_exact(2).flat_map(wide).collect();
        }
        Ok(Array { dtype, shape, data })
    }
}

/// Elements of `size` bytes whose first index runs fastest, in C order.
fn from_fortran(data: &[u8], shape: &[usize], size: usize) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut at = vec![0; shape.len()];
    for _ in 0..data.len() / size {
        let i = (at.iter().zip(shape).rev()).fold(0, |i, (a, d)| i * d + a);
        out.extend_from_slice(&data[i * size..(i + 1) * size]);
        for (a, d) in at.iter_mut().zip(shape).rev() {
            *a += 1;
            if *a < *d {
                break;
            }
            *a = 0;
        }
    }
    out
}

/// A `float16`'s value (every one is a `float32`).
fn f16_to_f32(v: u16) -> f32 {
    let sign = if v & 0x8000 != 0 { -1.0 } else { 1.0 };
    let (exp, frac) = ((v >> 10 & 31) as i32, (v & 0x3ff) as f32);
    match exp {
        0 => sign * frac / 16_777_216.0,
        31 if frac == 0.0 => sign * f32::INFINITY,
        31 => f32::NAN,
        _ => sign * (1.0 + frac / 1024.0) * f32::from_bits(((exp - 15 + 127) as u32) << 23),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `np.save` of `np.array([[1, 2, 3], [4, 5, -0.5]])` as `descr`.
    fn saved(descr: &str, fortran: bool, data: &[u8]) -> Array {
        let order = if fortran { "True" } else { "False" };
        let head = format!("{{'descr': '{descr}', 'fortran_order': {order}, 'shape': (2, 3), }}\n");
        let mut out = b"\x93NUMPY\x01\x00".to_vec();
        out.extend((head.len() as u16).to_le_bytes());
        out.extend(head.as_bytes());
        out.extend(data);
        Array::from_npy(&out).unwrap()
    }

    #[test]
    fn other_byte_orders_and_layouts_are_turned_to_ours() {
        let want = [1.0f32, 2.0, 3.0, 4.0, 5.0, -0.5];
        let turned = [1.0f32, 4.0, 2.0, 5.0, 3.0, -0.5];
        let mut ours = Array::from_slice(&want);
        ours.shape = vec![2, 3];
        let be: Vec<u8> = want.iter().flat_map(|v| v.to_be_bytes()).collect();
        assert_eq!(saved(">f4", false, &be), ours);
        let le: Vec<u8> = turned.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(saved("<f4", true, &le), ours);
        let half = [0x3c00u16, 0x4000, 0x4200, 0x4400, 0x4500, 0xb800];
        let half: Vec<u8> = half.iter().flat_map(|v| v.to_le_bytes()).collect();
        assert_eq!(saved("<f2", false, &half), ours);
        assert_eq!(f16_to_f32(1), 5.960_464_5e-8);
        assert_eq!(f16_to_f32(0x7bff), 65504.0);
    }

    #[test]
    fn header_is_numpy_s() {
        // `np.save` of `np.zeros((68, 6))` (NumPy 2.5): a 118-byte header.
        let a = Array::zeros(Dtype::F64, vec![68, 6]);
        let b = a.to_npy();
        let want = "{'descr': '<f8', 'fortran_order': False, 'shape': (68, 6), }";
        assert_eq!(&b[..8], b"\x93NUMPY\x01\x00");
        let len = u16::from_le_bytes([b[8], b[9]]) as usize;
        assert_eq!(len, 118);
        assert!(std::str::from_utf8(&b[10..10 + len]).unwrap().starts_with(want));
        assert_eq!(b[10 + len - 1], b'\n');
        assert_eq!(b.len(), 10 + len + 68 * 6 * 8);
    }

    #[test]
    fn round_trip_every_shape() {
        for a in [
            Array::from_slice(&[1.5f32, -2.0]),
            Array::from_rows(&[[1i32, 2, 3, 4, 5, 6], [7, 8, 9, 10, 11, 12]], &[3, 2]),
            Array::from_slice::<bool>(&[]),
            Array::zeros(Dtype::U16, vec![0, 3]),
            Array::from_bytes(Dtype::F64, vec![], 7.0f64.to_le_bytes().to_vec()),
        ] {
            let back = Array::from_npy(&a.to_npy()).unwrap();
            assert_eq!(back, a);
        }
        let a = Array::from_rows(&[[1i32, 2, 3, 4, 5, 6]], &[3, 2]);
        assert_eq!(a.shape, vec![1, 3, 2]);
        assert_eq!(a.row_len(), 6);
        assert_eq!(a.get_f64(5), 6.0);
        assert_eq!(a.head(0).shape, vec![0, 3, 2]);
    }
}
