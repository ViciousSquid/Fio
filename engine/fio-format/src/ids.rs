//! Identifier sources: `str(uuid.uuid4())` behind a trait so loads that
//! mint ids (legacy maps, duplicated ids) are deterministic under test.

/// Something that hands out fresh UUID-4 strings (`str(uuid.uuid4())`).
pub trait UuidSource {
    fn uuid4(&mut self) -> String;
}

/// Whether `text` is a UUID in Fio's one official form (owner): 36 characters,
/// `8-4-4-4-12` lower-case hexadecimal digits with dashes.
pub fn is_official(text: &str) -> bool {
    text.len() == 36
        && text.bytes().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            _ => matches!(c, b'0'..=b'9' | b'a'..=b'f'),
        })
}

/// The UUID `text` writes, in the official form. Others read, as Python's
/// `uuid.UUID` does: no dashes (its `.hex`, which it gives terrains and their
/// stamps), capitals, braces, `urn:uuid:`. `None`: it is not a UUID.
pub fn official(text: &str) -> Option<String> {
    let t = text.trim();
    let t = t.strip_prefix("urn:uuid:").unwrap_or(t);
    let t = t.strip_prefix('{').and_then(|t| t.strip_suffix('}')).unwrap_or(t);
    let dashed = t.len() == 36 && [8, 13, 18, 23].iter().all(|&i| t.as_bytes()[i] == b'-');
    let h = if dashed { t.replace('-', "") } else { t.to_string() }.to_ascii_lowercase();
    (h.len() == 32 && h.bytes().all(|c| c.is_ascii_hexdigit()))
        .then(|| format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32]))
}

/// Format 16 random bytes as a version-4 UUID string.
pub fn format_uuid4(mut b: [u8; 16]) -> String {
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let h: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// Fill `buf` with the OS's cryptographic randomness, as Python's
/// `os.urandom` (behind `uuid.uuid4()`) does on every platform (`getrandom`:
/// Linux, macOS, Windows). Only if the OS refuses: a hash of the time and a
/// counter.
pub fn random_bytes(buf: &mut [u8]) {
    if getrandom::fill(buf).is_ok() {
        return;
    }
    use std::collections::hash_map::RandomState;
    use std::hash::{BuildHasher, Hasher};
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let state = RandomState::new();
    for chunk in buf.chunks_mut(8) {
        let mut h = state.build_hasher();
        h.write_u64(COUNTER.fetch_add(1, Ordering::Relaxed));
        if let Ok(t) = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
            h.write_u128(t.as_nanos());
        }
        let v = h.finish().to_le_bytes();
        chunk.copy_from_slice(&v[..chunk.len()]);
    }
}

/// Random UUIDs, as Python's `uuid.uuid4()`.
#[derive(Debug, Default, Clone, Copy)]
pub struct OsUuids;

impl UuidSource for OsUuids {
    fn uuid4(&mut self) -> String {
        let mut b = [0u8; 16];
        random_bytes(&mut b);
        format_uuid4(b)
    }
}

/// Deterministic UUIDs for tests: a counter in the low bytes.
#[derive(Debug, Default, Clone)]
pub struct SeqUuids {
    pub next: u64,
}

impl UuidSource for SeqUuids {
    fn uuid4(&mut self) -> String {
        self.next += 1;
        let mut b = [0u8; 16];
        b[8..16].copy_from_slice(&self.next.to_be_bytes());
        format_uuid4(b)
    }
}

/// `n` random bytes as lowercase hex (`secrets.token_hex(n)`).
pub fn token_hex(n: usize) -> String {
    let mut b = vec![0u8; n];
    random_bytes(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shapes() {
        let u = OsUuids.uuid4();
        assert!(is_official(&u));
        assert_eq!(official(&u).as_ref(), Some(&u));
        for other in [u.replace('-', ""), u.to_uppercase(), format!("{{{u}}}"), format!("urn:uuid:{u}")] {
            assert!(!is_official(&other));
            assert_eq!(official(&other).as_ref(), Some(&u), "{other}");
        }
        for not in ["", "box", &u[1..], &format!("{u}0"), "ééééééééééééééééee", &u.replace('-', "_")] {
            assert_eq!(official(not), None, "{not}");
        }
        assert_eq!(u.len(), 36);
        assert_eq!(&u[14..15], "4");
        assert!(matches!(&u[19..20], "8" | "9" | "a" | "b"));
        let mut s = SeqUuids::default();
        assert_eq!(s.uuid4(), "00000000-0000-4000-8000-000000000001");
        assert_ne!(s.uuid4(), s.uuid4());
        assert_eq!(token_hex(8).len(), 16);
    }
}
